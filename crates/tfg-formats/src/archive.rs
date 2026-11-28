//! Archives (zip, tar family, 7z) and single-stream compression (gz, zst, xz, bz2, lz4, br).

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use tfg_core::{BoxError, Converter, EdgeSpec, Format, Options, Quality};

mod parallel;
mod unpack;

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

/// Threads available to this job: the rayon pool it runs in (all cores for a single job).
fn threads() -> u32 {
    rayon::current_num_threads().max(1) as u32
}

/// A compressing writer for any codec, multi-threaded where the format allows it.
/// Call [`Encoder::finish`] to write the trailer and get the inner writer back.
pub enum Encoder<W: Write> {
    Plain(W),
    Gzip(parallel::ParGz<W>),
    Zstd(zstd::stream::write::Encoder<'static, W>),
    Xz(liblzma::write::XzEncoder<W>),
    Bzip2(parallel::ParBz2<W>),
    Lz4(lz4_flex::frame::FrameEncoder<W>),
    Brotli(Box<brotli::CompressorWriter<W>>),
}

impl<W: Write> Encoder<W> {
    pub fn new(codec: Option<Codec>, quality: Quality, w: W) -> io::Result<Self> {
        let level = quality.pick(1, 6, 9, 9);
        Ok(match codec {
            None => Encoder::Plain(w),
            Some(Codec::Gzip) => Encoder::Gzip(parallel::ParGz::new(w, level)?),
            Some(Codec::Zstd) => {
                let mut e = zstd::stream::write::Encoder::new(w, quality.pick(1, 6, 15, 19))?;
                if threads() > 1 {
                    e.multithread(threads())?;
                }
                Encoder::Zstd(e)
            }
            Some(Codec::Xz) => {
                // liblzma's own threaded encoder: independent blocks in one standard .xz.
                // It drops threads by itself if they'd need more than 1 GiB between them.
                let stream = liblzma::stream::MtStreamBuilder::new()
                    .threads(threads())
                    .preset(level)
                    .check(liblzma::stream::Check::Crc64)
                    .memlimit_threading(1 << 30)
                    .encoder()
                    .map_err(io::Error::other)?;
                Encoder::Xz(liblzma::write::XzEncoder::new_stream(w, stream))
            }
            Some(Codec::Bzip2) => Encoder::Bzip2(parallel::ParBz2::new(w, level)),
            Some(Codec::Lz4) => Encoder::Lz4(lz4_flex::frame::FrameEncoder::new(w)),
            Some(Codec::Brotli) => Encoder::Brotli(Box::new(brotli::CompressorWriter::new(
                w,
                64 * 1024,
                quality.pick(4, 9, 11, 11),
                22,
            ))),
        })
    }

    pub fn finish(self) -> io::Result<W> {
        match self {
            Encoder::Plain(mut w) => {
                w.flush()?;
                Ok(w)
            }
            Encoder::Gzip(e) => e.finish(),
            Encoder::Zstd(e) => e.finish(),
            Encoder::Xz(e) => e.finish(),
            Encoder::Bzip2(e) => e.finish(),
            Encoder::Lz4(e) => e.finish().map_err(io::Error::other),
            Encoder::Brotli(e) => {
                let mut w = e.into_inner();
                w.flush()?;
                Ok(w)
            }
        }
    }
}

impl<W: Write> Write for Encoder<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Encoder::Plain(w) => w.write(buf),
            Encoder::Gzip(e) => e.write(buf),
            Encoder::Zstd(e) => e.write(buf),
            Encoder::Xz(e) => e.write(buf),
            Encoder::Bzip2(e) => e.write(buf),
            Encoder::Lz4(e) => e.write(buf),
            Encoder::Brotli(e) => e.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Encoder::Plain(w) => w.flush(),
            Encoder::Gzip(e) => e.flush(),
            Encoder::Zstd(e) => e.flush(),
            Encoder::Xz(e) => e.flush(),
            Encoder::Bzip2(e) => e.flush(),
            Encoder::Lz4(e) => e.flush(),
            Encoder::Brotli(e) => e.flush(),
        }
    }
}

/// Copy `r` into `w`, compressing with `codec` (or copying as-is for `None`).
pub fn encode_into(
    codec: Option<Codec>,
    quality: Quality,
    mut r: impl Read,
    w: impl Write,
) -> io::Result<()> {
    let mut e = Encoder::new(codec, quality, BufWriter::with_capacity(1 << 20, w))?;
    io::copy(&mut r, &mut e)?;
    e.finish()?.flush()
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
        "7z" => pack_7z(src, output, q),
        tar if tar == "tar" || tar.starts_with("tar.") => {
            // Files stream through tar straight into the compressor: nothing is held in
            // memory, and reading overlaps with (multi-threaded) compression.
            let file = BufWriter::with_capacity(1 << 20, File::create(output)?);
            let mut b = tar::Builder::new(Encoder::new(Codec::of(tar), q, file)?);
            b.follow_symlinks(true);
            for (path, rel, is_dir) in entries(src)? {
                if is_dir {
                    b.append_dir(&rel, &path)?;
                } else {
                    b.append_path_with_name(&path, &rel)?;
                }
            }
            b.into_inner()?.finish()?.flush()?;
            Ok(())
        }
        other => Err(format!("can't create {other} archives").into()),
    }
}

/// LZMA2 dictionary size for a preset, as liblzma and 7-Zip define them.
fn lzma_dict(level: u32) -> u64 {
    const MIB: u64 = 1 << 20;
    match level {
        0 => MIB / 4,
        1 => MIB,
        2 => 2 * MIB,
        3 | 4 => 4 * MIB,
        5 | 6 => 8 * MIB,
        7 => 16 * MIB,
        8 => 32 * MIB,
        _ => 64 * MIB,
    }
}

static SEVENZIP: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Use this 7-Zip executable to write .7z archives (`None`: the built-in writer).
/// Set by the engine builder when 7-Zip is detected.
pub fn set_sevenzip(exe: Option<PathBuf>) {
    *SEVENZIP.write().unwrap_or_else(|e| e.into_inner()) = exe;
}

/// The 7-Zip executable in use, if any.
pub fn sevenzip() -> Option<PathBuf> {
    SEVENZIP.read().unwrap_or_else(|e| e.into_inner()).clone()
}

fn pack_7z(src: &Path, output: &Path, q: Quality) -> Result<(), BoxError> {
    if let Some(exe) = sevenzip() {
        match pack_7z_with(&exe, src, output, q) {
            Ok(()) => return Ok(()),
            // 7-Zip is only a speed-up: if it fails, the built-in writer still can.
            Err(_) => {
                let _ = fs::remove_file(output);
            }
        }
    }
    pack_7z_builtin(src, output, q)
}

/// 7-Zip's own encoder: multi-threaded, and faster and tighter than the built-in one.
fn pack_7z_with(exe: &Path, src: &Path, output: &Path, q: Quality) -> Result<(), BoxError> {
    let output = std::path::absolute(output)?;
    // Never let 7-Zip "update" something that happens to sit at the output path.
    if output.exists() {
        fs::remove_file(&output)?;
    }
    let (dir, item) = if src.is_dir() {
        // `*` is 7-Zip's own wildcard (no shell): it matches dotfiles too.
        (src.to_path_buf(), std::ffi::OsString::from("*"))
    } else {
        let name = src.file_name().ok_or("no file name")?.to_os_string();
        (src.parent().unwrap_or(Path::new(".")).to_path_buf(), name)
    };
    let level = format!("-mx{}", q.pick(1, 5, 9, 9));
    let out = std::process::Command::new(exe)
        .current_dir(if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &dir
        })
        .args(["a", "-t7z", &level, "-mmt=on", "-bso0", "-bsp0", "-y", "--"])
        .arg(&output)
        .arg(item)
        .stdin(std::process::Stdio::null())
        .output()?;
    if !out.status.success() || !output.is_file() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("7-Zip failed: {}", err.trim()).into());
    }
    Ok(())
}

fn pack_7z_builtin(src: &Path, output: &Path, q: Quality) -> Result<(), BoxError> {
    use sevenz_rust2::encoder_options::Lzma2Options;
    let level = q.pick(1, 6, 9, 9);
    // Independent chunks of 4× the dictionary, like 7-Zip's own default, so every
    // thread has work and the ratio stays close to single-threaded.
    let lzma2 = Lzma2Options::from_level_mt(level, threads(), 4 * lzma_dict(level));
    let mut w = sevenz_rust2::ArchiveWriter::create(output)?;
    w.set_content_methods(vec![lzma2.into()]);
    w.push_source_path(src, |_| true)?;
    // The library only records folders that hold files; keep empty ones too.
    if src.is_dir() {
        for (path, rel, is_dir) in entries(src)? {
            if is_dir && fs::read_dir(&path)?.next().is_none() {
                w.push_archive_entry::<&[u8]>(
                    sevenz_rust2::ArchiveEntry::new_directory(&rel),
                    None,
                )?;
            }
        }
    }
    w.finish()?;
    Ok(())
}

/// Files up to this size are compressed in memory; larger ones go through a temp file.
const ZIP_IN_MEMORY: u64 = 8 << 20;
/// Most bytes held in memory by one round of parallel zip compression.
const ZIP_ROUND_BYTES: u64 = 256 << 20;

/// Entries this big (or bigger) need zip64 fields, which [`deflate_entry`] doesn't write.
const ZIP64_FROM: u64 = 0xFFFF_0000;

#[cfg(unix)]
fn file_mode(path: &Path) -> io::Result<Option<u32>> {
    use std::os::unix::fs::PermissionsExt;
    Ok(Some(fs::metadata(path)?.permissions().mode() & 0o777))
}

#[cfg(not(unix))]
fn file_mode(_: &Path) -> io::Result<Option<u32>> {
    Ok(None)
}

/// Write a one-entry zip holding `input`, deflated in parallel. The sizes and CRC are
/// only known afterwards, so the local header is patched once the data is written.
fn deflate_entry(
    input: &mut impl Read,
    name: &str,
    level: u32,
    mode: Option<u32>,
    file: File,
) -> io::Result<()> {
    use io::{Seek, SeekFrom};
    let name = name.as_bytes();
    let now = zip::DateTime::default_for_write();
    let (time, date) = (now.timepart(), now.datepart());
    let name_len = u16::try_from(name.len()).map_err(|_| io::Error::other("name too long"))?;
    // UTF-8 names (bit 11), deflate (8), version 2.0.
    const FLAGS: u16 = 1 << 11;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    let mut local = Vec::with_capacity(30 + name.len());
    local.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    for v in [20u16, FLAGS, 8, time, date] {
        local.extend_from_slice(&v.to_le_bytes());
    }
    local.extend_from_slice(&[0; 12]); // CRC and sizes, patched below
    local.extend_from_slice(&name_len.to_le_bytes());
    local.extend_from_slice(&0u16.to_le_bytes());
    local.extend_from_slice(name);
    w.write_all(&local)?;

    let mut d = parallel::ParDeflate::new(w, level);
    io::copy(input, &mut d)?;
    let parallel::Deflated {
        out: mut w,
        crc,
        len,
        written,
    } = d.finish()?;
    let (len, written) = match (u32::try_from(len), u32::try_from(written)) {
        (Ok(l), Ok(c)) if l != u32::MAX && c != u32::MAX => (l, c),
        _ => return Err(io::Error::other("entry grew past 4 GiB")),
    };

    let (made_by, external) = match mode {
        // Unix "made by" so readers restore the permissions; regular file type bits.
        Some(m) => ((3u16 << 8) | 20, (0o100000 | m) << 16),
        None => (20u16, 0),
    };
    let mut central = Vec::with_capacity(46 + name.len());
    central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    for v in [made_by, 20, FLAGS, 8, time, date] {
        central.extend_from_slice(&v.to_le_bytes());
    }
    for v in [crc, written, len] {
        central.extend_from_slice(&v.to_le_bytes());
    }
    for v in [name_len, 0, 0, 0, 0] {
        central.extend_from_slice(&v.to_le_bytes());
    }
    central.extend_from_slice(&external.to_le_bytes());
    central.extend_from_slice(&0u32.to_le_bytes()); // local header at offset 0
    central.extend_from_slice(name);
    w.write_all(&central)?;

    let cd_offset = local.len() as u32 + written;
    let mut end = Vec::with_capacity(22);
    end.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    for v in [0u16, 0, 1, 1] {
        end.extend_from_slice(&v.to_le_bytes());
    }
    end.extend_from_slice(&(central.len() as u32).to_le_bytes());
    end.extend_from_slice(&cd_offset.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    w.write_all(&end)?;

    let mut f = w.into_inner().map_err(|e| e.into_error())?;
    f.seek(SeekFrom::Start(14))?;
    for v in [crc, written, len] {
        f.write_all(&v.to_le_bytes())?;
    }
    f.flush()
}

/// Zip entries are independent, so each file is deflated on its own thread into a
/// one-entry zip, then copied into the real archive without recompressing.
fn pack_zip(src: &Path, output: &Path, q: Quality) -> Result<(), BoxError> {
    use rayon::prelude::*;
    use zip::write::SimpleFileOptions;

    let level = q.pick(1, 6, 9, 9);
    let base = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(level.into()))
        .large_file(false);
    let options_for = |path: &Path| -> io::Result<SimpleFileOptions> {
        #[allow(unused_mut)]
        let mut opts = base;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            opts = opts.unix_permissions(fs::metadata(path)?.permissions().mode() & 0o777);
        }
        Ok(opts)
    };
    let scratch_dir = output.parent().unwrap_or(Path::new("."));

    enum Part {
        Dir,
        Memory(Vec<u8>),
        Disk(tempfile::NamedTempFile),
    }
    let compress_one = |path: &Path, rel: &str, is_dir: bool| -> Result<Part, BoxError> {
        if is_dir {
            return Ok(Part::Dir);
        }
        let size = fs::metadata(path)?.len();
        let opts = options_for(path)?.large_file(size >= u32::MAX as u64);
        let mut input = File::open(path)?;
        if size <= ZIP_IN_MEMORY {
            let mut z = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            z.start_file(rel, opts)?;
            io::copy(&mut input, &mut z)?;
            Ok(Part::Memory(z.finish()?.into_inner()))
        } else {
            let tmp = tempfile::Builder::new()
                .prefix(".tfg-zip-")
                .tempfile_in(scratch_dir)?;
            if size < ZIP64_FROM {
                // Big file: deflated on every thread, like gzip.
                deflate_entry(&mut input, rel, level, file_mode(path)?, tmp.reopen()?)?;
            } else {
                // Zip64 territory: let the library write it (one thread).
                let mut z = zip::ZipWriter::new(BufWriter::new(tmp.reopen()?));
                z.start_file(rel, opts)?;
                io::copy(&mut input, &mut z)?;
                z.finish()?.flush()?;
            }
            Ok(Part::Disk(tmp))
        }
    };

    let all = entries(src)?;
    let mut z = zip::ZipWriter::new(BufWriter::with_capacity(1 << 20, File::create(output)?));
    let max_round = threads() as usize * 8;
    let mut i = 0;
    while i < all.len() {
        // A round: enough files to keep every thread busy, within the memory budget.
        let mut j = i;
        let mut bytes = 0u64;
        while j < all.len() && j - i < max_round && (j == i || bytes < ZIP_ROUND_BYTES) {
            if !all[j].2 {
                let size = fs::metadata(&all[j].0)?.len();
                if size <= ZIP_IN_MEMORY {
                    bytes += size;
                }
            }
            j += 1;
        }
        let parts: Vec<Result<Part, BoxError>> = all[i..j]
            .par_iter()
            .map(|(path, rel, is_dir)| compress_one(path, rel, *is_dir))
            .collect();
        for ((path, rel, _), part) in all[i..j].iter().zip(parts) {
            match part? {
                Part::Dir => z.add_directory(format!("{rel}/"), options_for(path)?)?,
                Part::Memory(bytes) => {
                    let mut one = zip::ZipArchive::new(io::Cursor::new(bytes))?;
                    z.raw_copy_file(one.by_index_raw(0)?)?;
                }
                Part::Disk(tmp) => {
                    let mut one = zip::ZipArchive::new(io::BufReader::new(tmp.reopen()?))?;
                    z.raw_copy_file(one.by_index_raw(0)?)?;
                }
            }
        }
        i = j;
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
        "zip" => unpack::zip(archive, out)?,
        // Rejects entries with `..` components. Decodes multi-threaded LZMA2 in parallel.
        "7z" => sevenz_rust2::decompress_file(archive, out)?,
        tar if tar == "tar" || tar.starts_with("tar.") => {
            unpack::tar(decoder(Codec::of(tar), File::open(archive)?)?, out)?;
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
