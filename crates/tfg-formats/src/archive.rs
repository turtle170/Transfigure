//! Archives (zip, tar family, 7z) and single-stream compression (gz, zst, xz, bz2, lz4, br).

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use tfg_core::{BoxError, Converter, EdgeSpec, Format, Options, Quality};

/// Containers that hold many files.
pub const CONTAINERS: &[&str] = &[
    "zip", "tar", "tar.gz", "tar.zst", "tar.xz", "tar.bz2", "tar.lz4", "tar.br", "7z",
];
/// Single-stream compressors.
pub const STREAMS: &[&str] = &["gz", "zst", "xz", "bz2", "lz4", "br"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Gzip,
    Zstd,
    Xz,
    Bzip2,
    Lz4,
    Brotli,
}

impl Codec {
    /// The outer compression of a format: `tar.gz` and `gz` → gzip; `tar` → none.
    pub fn of(format_id: &str) -> Option<Codec> {
        Some(match format_id.trim_start_matches("tar.") {
            "gz" => Codec::Gzip,
            "zst" => Codec::Zstd,
            "xz" => Codec::Xz,
            "bz2" => Codec::Bzip2,
            "lz4" => Codec::Lz4,
            "br" => Codec::Brotli,
            _ => return None,
        })
    }

    /// The stream format id (`gz`, `zst` …).
    pub fn stream_id(self) -> &'static str {
        match self {
            Codec::Gzip => "gz",
            Codec::Zstd => "zst",
            Codec::Xz => "xz",
            Codec::Bzip2 => "bz2",
            Codec::Lz4 => "lz4",
            Codec::Brotli => "br",
        }
    }
}

/// Wrap a reader so it yields decompressed bytes.
pub fn decoder<'a>(codec: Option<Codec>, r: impl Read + 'a) -> io::Result<Box<dyn Read + 'a>> {
    let r = BufReader::new(r);
    Ok(match codec {
        None => Box::new(r),
        Some(Codec::Gzip) => Box::new(flate2::read::MultiGzDecoder::new(r)),
        Some(Codec::Zstd) => Box::new(zstd::stream::read::Decoder::with_buffer(r)?),
        Some(Codec::Xz) => Box::new(liblzma::read::XzDecoder::new_multi_decoder(r)),
        Some(Codec::Bzip2) => Box::new(bzip2::read::MultiBzDecoder::new(r)),
        Some(Codec::Lz4) => Box::new(lz4_flex::frame::FrameDecoder::new(r)),
        Some(Codec::Brotli) => Box::new(brotli::Decompressor::new(r, 64 * 1024)),
    })
}

/// Copy `r` into `w`, compressing with `codec` (or copying as-is for `None`).
pub fn encode_into(
    codec: Option<Codec>,
    quality: Quality,
    mut r: impl Read,
    w: impl Write,
) -> io::Result<()> {
    let mut w = BufWriter::new(w);
    match codec {
        None => {
            io::copy(&mut r, &mut w)?;
        }
        Some(Codec::Gzip) => {
            let level = flate2::Compression::new(quality.pick(1, 6, 9, 9));
            let mut e = flate2::write::GzEncoder::new(&mut w, level);
            io::copy(&mut r, &mut e)?;
            e.finish()?;
        }
        Some(Codec::Zstd) => {
            let mut e = zstd::stream::write::Encoder::new(&mut w, quality.pick(1, 6, 15, 19))?;
            e.multithread(num_threads())?;
            io::copy(&mut r, &mut e)?;
            e.finish()?;
        }
        Some(Codec::Xz) => {
            let mut e = liblzma::write::XzEncoder::new(&mut w, quality.pick(1, 6, 9, 9));
            io::copy(&mut r, &mut e)?;
            e.finish()?;
        }
        Some(Codec::Bzip2) => {
            let level = bzip2::Compression::new(quality.pick(1, 6, 9, 9));
            let mut e = bzip2::write::BzEncoder::new(&mut w, level);
            io::copy(&mut r, &mut e)?;
            e.finish()?;
        }
        Some(Codec::Lz4) => {
            let mut e = lz4_flex::frame::FrameEncoder::new(&mut w);
            io::copy(&mut r, &mut e)?;
            e.finish().map_err(io::Error::other)?;
        }
        Some(Codec::Brotli) => {
            let q = quality.pick(4, 9, 11, 11);
            let mut e = brotli::CompressorWriter::new(&mut w, 64 * 1024, q, 22);
            io::copy(&mut r, &mut e)?;
            e.flush()?;
            drop(e);
        }
    }
    w.flush()
}

fn num_threads() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1)
}

/// Compress a single file into a stream format (`notes.txt` → `notes.txt.gz`).
pub fn compress_file(input: &Path, output: &Path, codec: Codec, q: Quality) -> io::Result<()> {
    encode_into(Some(codec), q, File::open(input)?, File::create(output)?)
}

/// Decompress a single stream file (`notes.txt.gz` → `notes.txt`).
pub fn decompress_file(input: &Path, output: &Path, codec: Codec) -> io::Result<()> {
    let mut r = decoder(Some(codec), File::open(input)?)?;
    let mut w = BufWriter::new(File::create(output)?);
    io::copy(&mut r, &mut w)?;
    w.flush()
}

/// Relative entries under `root` (or just `root` itself if it's a file), sorted.
fn entries(root: &Path) -> io::Result<Vec<(PathBuf, String, bool)>> {
    if root.is_file() {
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        return Ok(vec![(root.to_path_buf(), name, false)]);
    }
    let mut out = Vec::new();
    for e in walkdir::WalkDir::new(root).min_depth(1).sort_by_file_name() {
        let e = e.map_err(io::Error::other)?;
        let rel = e
            .path()
            .strip_prefix(root)
            .expect("walkdir stays under root")
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        out.push((e.path().to_path_buf(), rel, e.file_type().is_dir()));
    }
    Ok(out)
}

/// Pack a folder's contents (or a single file) into a container.
pub fn pack(src: &Path, container: &str, output: &Path, q: Quality) -> Result<(), BoxError> {
    match container {
        "zip" => pack_zip(src, output, q),
        "7z" => {
            sevenz_rust2::compress_to_path(src, output)?;
            Ok(())
        }
        tar if tar == "tar" || tar.starts_with("tar.") => {
            let codec = Codec::of(tar);
            let file = File::create(output)?;
            // Build the tar into the compressor through a pipe-free in-process stream.
            let mut buf = Vec::new();
            {
                let mut b = tar::Builder::new(&mut buf);
                b.follow_symlinks(true);
                for (path, rel, is_dir) in entries(src)? {
                    if is_dir {
                        b.append_dir(&rel, &path)?;
                    } else {
                        b.append_path_with_name(&path, &rel)?;
                    }
                }
                b.finish()?;
            }
            encode_into(codec, q, &buf[..], file)?;
            Ok(())
        }
        other => Err(format!("can't create {other} archives").into()),
    }
}

fn pack_zip(src: &Path, output: &Path, q: Quality) -> Result<(), BoxError> {
    use zip::write::SimpleFileOptions;
    let mut z = zip::ZipWriter::new(BufWriter::new(File::create(output)?));
    let base = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(q.pick(1, 6, 9, 9)))
        .large_file(false);
    for (path, rel, is_dir) in entries(src)? {
        #[allow(unused_mut)]
        let mut opts = base;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            opts = opts.unix_permissions(fs::metadata(&path)?.permissions().mode() & 0o777);
        }
        if is_dir {
            z.add_directory(format!("{rel}/"), opts)?;
        } else {
            let size = fs::metadata(&path)?.len();
            z.start_file(&rel, opts.large_file(size >= u32::MAX as u64))?;
            io::copy(&mut File::open(&path)?, &mut z)?;
        }
    }
    z.finish()?.flush()?;
    Ok(())
}

/// Unpack a container into `out` (created). If the archive holds a single top-level
/// folder and nothing else, that folder's contents are hoisted, so `site.zip` holding
/// `site/…` extracts to `site/…`, not `site/site/…`.
pub fn unpack(archive: &Path, container: &str, out: &Path) -> Result<(), BoxError> {
    fs::create_dir_all(out)?;
    match container {
        // `extract` sanitises entry names (no `..`, no absolute paths).
        "zip" => zip::ZipArchive::new(File::open(archive)?)?.extract(out)?,
        // Rejects entries with `..` components.
        "7z" => sevenz_rust2::decompress_file(archive, out)?,
        tar if tar == "tar" || tar.starts_with("tar.") => {
            let r = decoder(Codec::of(tar), File::open(archive)?)?;
            let mut a = tar::Archive::new(r);
            a.set_preserve_permissions(false);
            // `unpack` refuses paths that escape `out`.
            a.unpack(out)?;
        }
        other => return Err(format!("can't extract {other} archives").into()),
    }
    hoist_single_root(out)?;
    Ok(())
}

fn hoist_single_root(out: &Path) -> io::Result<()> {
    let mut items = fs::read_dir(out)?.collect::<Result<Vec<_>, _>>()?;
    if items.len() != 1 || !items[0].file_type()?.is_dir() {
        return Ok(());
    }
    let inner = items.remove(0).path();
    let tmp = out.with_file_name(format!(
        ".{}.tfg-hoist",
        out.file_name().unwrap_or_default().to_string_lossy()
    ));
    fs::rename(&inner, &tmp)?;
    fs::remove_dir(out)?;
    fs::rename(&tmp, out)
}

pub struct Archives;

impl Converter for Archives {
    fn name(&self) -> &'static str {
        "archives"
    }

    fn edges(&self) -> Vec<EdgeSpec> {
        let mut v = Vec::new();
        for &c in CONTAINERS {
            v.push(EdgeSpec::new("directory", c, 10));
            v.push(EdgeSpec::new(c, "directory", 10));
        }
        // Re-wrapping a tar's outer compression is exact and avoids unpacking.
        let tars: Vec<&str> = CONTAINERS
            .iter()
            .copied()
            .filter(|c| c.starts_with("tar"))
            .collect();
        for &a in &tars {
            for &b in &tars {
                if a != b {
                    let cost = if a == "tar" || b == "tar" { 3 } else { 5 };
                    v.push(EdgeSpec::new(a, b, cost));
                }
            }
        }
        for &a in STREAMS {
            for &b in STREAMS {
                if a != b {
                    v.push(EdgeSpec::new(a, b, 5));
                }
            }
        }
        v
    }

    fn convert(
        &self,
        from: &Format,
        to: &Format,
        input: &Path,
        output: &Path,
        opts: &Options,
    ) -> Result<(), BoxError> {
        if to.is_directory() {
            return unpack(input, from.id, output);
        }
        if from.is_directory() {
            return pack(input, to.id, output, opts.quality);
        }
        // Same payload, different outer compression.
        let r = decoder(Codec::of(from.id), File::open(input)?)?;
        encode_into(Codec::of(to.id), opts.quality, r, File::create(output)?)?;
        Ok(())
    }
}

/// Entry count and uncompressed size, for `tfg info`.
pub fn inspect(format: &str, path: &Path) -> Option<Vec<(String, String)>> {
    let (count, size) = match format {
        "zip" => {
            let mut z = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
            let mut size = 0u64;
            for i in 0..z.len() {
                size += z.by_index(i).ok()?.size();
            }
            (z.len(), size)
        }
        f if f == "tar" || f.starts_with("tar.") => {
            let r = decoder(Codec::of(f), File::open(path).ok()?).ok()?;
            let mut a = tar::Archive::new(r);
            let mut count = 0;
            let mut size = 0;
            for e in a.entries().ok()? {
                let e = e.ok()?;
                count += 1;
                size += e.header().size().unwrap_or(0);
            }
            (count, size)
        }
        _ => return None,
    };
    Some(vec![
        ("entries".into(), count.to_string()),
        ("unpacked size".into(), crate::human_bytes(size)),
    ])
}

// ---- Shared by `tfg compress` / `tfg extract` and the TUI -------------------------------

fn step_err(to: &'static str, e: impl Into<BoxError>) -> tfg_core::Error {
    tfg_core::Error::Step {
        backend: "archives",
        from: "file",
        to,
        source: e.into(),
    }
}

/// The name of `p` as the user sees it, resolving `.` and `..`.
fn display_name(p: &Path) -> String {
    p.canonicalize()
        .ok()
        .as_deref()
        .unwrap_or(p)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archive".into())
}

/// The format to actually write when compressing `path` as `requested`.
///
/// A folder can't go in a single stream, so `gz` on a folder becomes `tar.gz` (the second
/// value is then `true`). Returns `None` if `requested` isn't an archive or stream format.
pub fn compress_format(
    requested: &'static Format,
    is_dir: bool,
) -> Option<(&'static Format, bool)> {
    use tfg_core::Category;
    match requested.category {
        Category::Archive => Some((requested, false)),
        Category::Compressed if is_dir => Some((
            Format::by_id(match requested.id {
                "gz" => "tar.gz",
                "zst" => "tar.zst",
                "xz" => "tar.xz",
                "bz2" => "tar.bz2",
                "lz4" => "tar.lz4",
                _ => "tar.br",
            }),
            true,
        )),
        Category::Compressed => Some((requested, false)),
        _ => None,
    }
}

/// Where compressing `path` into `fmt` writes. Streams wrap the whole name
/// (`notes.txt.gz`); archives of a file replace its extension (`notes.zip`).
pub fn compress_output(path: &Path, fmt: &Format, out_dir: Option<&Path>) -> PathBuf {
    let name = display_name(path);
    let parent = out_dir
        .map(Path::to_path_buf)
        .or_else(|| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let out_name = if fmt.category == tfg_core::Category::Compressed || path.is_dir() {
        format!("{name}.{}", fmt.primary_extension())
    } else {
        let stem = Format::from_extension(path)
            .map(|f| f.strip_extension(&name).to_string())
            .unwrap_or_else(|| match name.rfind('.') {
                Some(i) if i > 0 => name[..i].to_string(),
                _ => name.clone(),
            });
        format!("{stem}.{}", fmt.primary_extension())
    };
    parent.join(out_name)
}

/// Where extracting `path` (an archive or stream in `fmt`) writes: `site.tar.gz` → `site`,
/// `notes.txt.gz` → `notes.txt`.
pub fn extract_output(path: &Path, fmt: &Format, out_dir: Option<&Path>) -> PathBuf {
    let name = display_name(path);
    let parent = out_dir
        .map(Path::to_path_buf)
        .or_else(|| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = fmt.strip_extension(&name).to_string();
    parent.join(if stem == name {
        format!("{name}.out")
    } else {
        stem
    })
}

/// Whether `fmt` is something `extract` can open.
pub fn can_extract(fmt: &Format) -> bool {
    matches!(
        fmt.category,
        tfg_core::Category::Archive | tfg_core::Category::Compressed
    )
}

/// Compress `path` (a file or folder) into `fmt` at `staged`.
pub fn compress_into(
    path: &Path,
    fmt: &'static Format,
    staged: &Path,
    q: Quality,
) -> Result<(), tfg_core::Error> {
    match Codec::of(fmt.id) {
        Some(codec) if fmt.category == tfg_core::Category::Compressed => {
            compress_file(path, staged, codec, q).map_err(|e| step_err(fmt.id, e))
        }
        _ => pack(path, fmt.id, staged, q).map_err(|e| step_err(fmt.id, e)),
    }
}

/// Extract `path` (an archive or stream in `fmt`) to `staged`.
pub fn extract_into(path: &Path, fmt: &Format, staged: &Path) -> Result<(), tfg_core::Error> {
    if fmt.category == tfg_core::Category::Compressed {
        let codec = Codec::of(fmt.id).expect("stream format has a codec");
        decompress_file(path, staged, codec).map_err(|e| step_err("file", e))
    } else {
        unpack(path, fmt.id, staged).map_err(|e| step_err("directory", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "alpha ".repeat(500)).unwrap();
        fs::create_dir_all(d.path().join("sub/deeper")).unwrap();
        fs::write(
            d.path().join("sub/b.bin"),
            (0..=255u8).cycle().take(5000).collect::<Vec<_>>(),
        )
        .unwrap();
        fs::write(d.path().join("sub/deeper/c.md"), "# hi\n").unwrap();
        fs::create_dir(d.path().join("empty")).unwrap();
        d
    }

    fn assert_same_tree(a: &Path, b: &Path) {
        let list = |p: &Path| {
            entries(p)
                .unwrap()
                .into_iter()
                .map(|(path, rel, dir)| {
                    (
                        rel,
                        if dir {
                            None
                        } else {
                            Some(fs::read(path).unwrap())
                        },
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(list(a), list(b));
    }

    #[test]
    fn every_container_round_trips_a_tree() {
        let src = tree();
        let work = tempfile::tempdir().unwrap();
        for &c in CONTAINERS {
            let arc = work.path().join(format!("t.{c}"));
            pack(src.path(), c, &arc, Quality::Balanced)
                .unwrap_or_else(|e| panic!("pack {c}: {e}"));
            let out = work.path().join(format!("out-{c}"));
            unpack(&arc, c, &out).unwrap_or_else(|e| panic!("unpack {c}: {e}"));
            assert_same_tree(src.path(), &out);
        }
    }

    #[test]
    fn every_stream_round_trips_and_recompresses() {
        let work = tempfile::tempdir().unwrap();
        let input = work.path().join("in.txt");
        let data = "Transfigure! ".repeat(10_000);
        fs::write(&input, &data).unwrap();
        for &s in STREAMS {
            let codec = Codec::of(s).unwrap();
            let z = work.path().join(format!("in.txt.{s}"));
            compress_file(&input, &z, codec, Quality::Low).unwrap();
            assert!(
                fs::metadata(&z).unwrap().len() < data.len() as u64 / 4,
                "{s} didn't shrink"
            );
            let back = work.path().join(format!("back-{s}.txt"));
            decompress_file(&z, &back, codec).unwrap();
            assert_eq!(fs::read_to_string(&back).unwrap(), data, "{s}");
        }
        // gz → zst through the converter.
        let gz = work.path().join("in.txt.gz");
        let zst = work.path().join("re.zst");
        Archives
            .convert(
                Format::by_id("gz"),
                Format::by_id("zst"),
                &gz,
                &zst,
                &Options::default(),
            )
            .unwrap();
        let back = work.path().join("re.txt");
        decompress_file(&zst, &back, Codec::Zstd).unwrap();
        assert_eq!(fs::read_to_string(back).unwrap(), data);
    }

    #[test]
    fn single_root_folder_is_hoisted() {
        let src = tempfile::tempdir().unwrap();
        fs::create_dir(src.path().join("site")).unwrap();
        fs::write(src.path().join("site/index.html"), "<h1>").unwrap();
        let work = tempfile::tempdir().unwrap();
        let arc = work.path().join("site.zip");
        pack(src.path(), "zip", &arc, Quality::Balanced).unwrap();
        let out = work.path().join("site");
        unpack(&arc, "zip", &out).unwrap();
        assert!(out.join("index.html").is_file());
        assert!(!out.join("site").exists());
    }

    #[test]
    fn zip_slip_is_blocked() {
        let work = tempfile::tempdir().unwrap();
        let arc = work.path().join("evil.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&arc).unwrap());
            z.start_file("../escaped.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"pwned").unwrap();
            z.start_file("ok.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"fine").unwrap();
            z.finish().unwrap();
        }
        let out = work.path().join("dest");
        let _ = unpack(&arc, "zip", &out);
        assert!(
            !work.path().join("escaped.txt").exists(),
            "zip slip escaped"
        );
    }

    #[test]
    fn tar_slip_is_blocked() {
        let work = tempfile::tempdir().unwrap();
        let arc = work.path().join("evil.tar");
        {
            let mut b = tar::Builder::new(File::create(&arc).unwrap());
            let mut h = tar::Header::new_gnu();
            let data = b"pwned";
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            // Write the raw name to bypass the builder's own path checks.
            h.as_old_mut().name[..16].copy_from_slice(b"../escaped.txt\0\0");
            h.set_cksum();
            b.append(&h, &data[..]).unwrap();
            b.finish().unwrap();
        }
        let out = work.path().join("dest");
        let _ = unpack(&arc, "tar", &out);
        assert!(
            !work.path().join("escaped.txt").exists(),
            "tar slip escaped"
        );
    }

    #[test]
    fn single_file_packs() {
        let work = tempfile::tempdir().unwrap();
        let f = work.path().join("one.txt");
        fs::write(&f, "solo").unwrap();
        for c in ["zip", "tar.gz", "7z"] {
            let arc = work.path().join(format!("one.{c}"));
            pack(&f, c, &arc, Quality::Balanced).unwrap();
            let out = work.path().join(format!("one-{c}"));
            unpack(&arc, c, &out).unwrap();
            assert_eq!(
                fs::read_to_string(out.join("one.txt")).unwrap(),
                "solo",
                "{c}"
            );
        }
    }
}
