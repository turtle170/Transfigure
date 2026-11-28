//! Parallel, safe extraction for zip and tar.
//!
//! Safety rules, the same for both formats:
//! - an entry name with `..`, a root or a drive prefix is refused (zip-slip / tar-slip);
//! - nothing is written through a symlink inside the destination, so an archive can't
//!   plant `a -> /etc` and then write `a/passwd`;
//! - links and special entries are handled one at a time, after every pending write.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;
use tfg_core::BoxError;

/// A relative path made only of normal components, or `None` if it could escape.
fn safe_relative(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(n) => out.push(n),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Fails if any existing directory between `out` and `out/rel` is a symlink.
fn no_symlink_on_the_way(out: &Path, rel: &Path) -> io::Result<()> {
    let mut at = out.to_path_buf();
    let parts: Vec<_> = rel.components().collect();
    for c in &parts[..parts.len().saturating_sub(1)] {
        at.push(c);
        match fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(io::Error::other(format!(
                    "refusing to write through the symlink {}",
                    at.display()
                )));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn write_file(path: &Path, data: &[u8], mode: Option<u32>, mtime: Option<u64>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut f = File::create(path)?;
    f.write_all(data)?;
    if let Some(t) = mtime {
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(t))?;
    }
    set_mode(path, mode)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: Option<u32>) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    match mode {
        Some(m) if m & 0o777 != 0 => {
            fs::set_permissions(path, fs::Permissions::from_mode(m & 0o777))
        }
        _ => Ok(()),
    }
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: Option<u32>) -> io::Result<()> {
    Ok(())
}

/// A buffered file handle that many threads can read at once: each clone keeps its own
/// position and buffer and reads with positioned I/O, so they never disturb each other.
#[derive(Clone)]
struct SharedFile {
    file: std::sync::Arc<File>,
    len: u64,
    /// File offset of `buf[0]`.
    start: u64,
    buf: Vec<u8>,
    /// Read position inside `buf`.
    at: usize,
}

const SHARED_BUF: usize = 64 << 10;

impl SharedFile {
    fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self {
            file: std::sync::Arc::new(file),
            len,
            start: 0,
            buf: Vec::new(),
            at: 0,
        })
    }

    fn pos(&self) -> u64 {
        self.start + self.at as u64
    }

    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        #[cfg(unix)]
        return std::os::unix::fs::FileExt::read_at(&*self.file, buf, offset);
        #[cfg(windows)]
        return std::os::windows::fs::FileExt::seek_read(&*self.file, buf, offset);
    }
}

impl Read for SharedFile {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.at == self.buf.len() {
            let pos = self.pos();
            // Big reads skip the buffer.
            if out.len() >= SHARED_BUF {
                let n = self.read_at(out, pos)?;
                self.start = pos + n as u64;
                self.buf.clear();
                self.at = 0;
                return Ok(n);
            }
            self.buf.resize(SHARED_BUF, 0);
            let mut buf = std::mem::take(&mut self.buf);
            let n = self.read_at(&mut buf, pos);
            self.buf = buf;
            let n = n?;
            self.buf.truncate(n);
            self.start = pos;
            self.at = 0;
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl io::Seek for SharedFile {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        let next = match to {
            io::SeekFrom::Start(n) => Some(n),
            io::SeekFrom::End(d) => self.len.checked_add_signed(d),
            io::SeekFrom::Current(d) => self.pos().checked_add_signed(d),
        }
        .ok_or_else(|| io::Error::other("seek before the start of the file"))?;
        // Stay in the buffer when the target is inside it.
        if next >= self.start && next <= self.start + self.buf.len() as u64 {
            self.at = (next - self.start) as usize;
        } else {
            self.start = next;
            self.buf.clear();
            self.at = 0;
        }
        Ok(next)
    }
}

/// Zip: entries are independent, so files are decompressed on every thread at once.
/// The archive index is read once; clones share it and the file handle.
pub fn zip(archive: &Path, out: &Path) -> Result<(), BoxError> {
    let mut a = zip::ZipArchive::new(SharedFile::open(archive)?)?;
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for i in 0..a.len() {
        let f = a.by_index_raw(i)?;
        if f.is_symlink() {
            // Rare in zips; the library's own extractor checks link targets carefully.
            drop(f);
            return Ok(a.extract(out)?);
        }
        let Some(rel) = f.enclosed_name().and_then(|p| safe_relative(&p)) else {
            return Err(format!(
                "{}: unsafe path in archive",
                String::from_utf8_lossy(f.name_raw())
            )
            .into());
        };
        if f.is_dir() {
            dirs.push(out.join(&rel));
        } else {
            if let Some(parent) = rel.parent() {
                dirs.push(out.join(parent));
            }
            files.push((i, rel, f.unix_mode()));
        }
    }
    // Every folder up front, once, so the writers below never race to create them.
    dirs.sort();
    dirs.dedup();
    for d in &dirs {
        fs::create_dir_all(d)?;
    }
    files
        .par_iter()
        .map_with(a, |a, (i, rel, mode)| -> Result<(), BoxError> {
            let mut entry = a.by_index(*i)?;
            let path = out.join(rel);
            let mut w = BufWriter::with_capacity(256 << 10, File::create(&path)?);
            io::copy(&mut entry, &mut w)?;
            w.flush()?;
            set_mode(&path, *mode)?;
            Ok(())
        })
        .collect::<Result<Vec<()>, BoxError>>()?;
    Ok(())
}

/// Most file bytes waiting to be written at once.
const TAR_IN_FLIGHT: usize = 256 << 20;
/// Files larger than this stream straight to disk instead of being buffered.
const TAR_BUFFER_MAX: u64 = 32 << 20;

/// Tar: one thread reads and decompresses (tar is a single stream), and writing the
/// files fans out across the rest. Directories, links and big files are handled inline.
pub fn tar(r: impl Read, out: &Path) -> Result<(), BoxError> {
    fs::create_dir_all(out)?;
    let in_flight = AtomicUsize::new(0);
    let failed: Mutex<Option<io::Error>> = Mutex::new(None);
    let mut written: HashSet<PathBuf> = HashSet::new();

    // Lets queued writes run (on this thread too, so a one-thread pool can't deadlock).
    let wait_until = |done: &dyn Fn() -> bool| {
        while !done() {
            if rayon::yield_now() != Some(rayon::Yield::Executed) {
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        }
    };

    rayon::in_place_scope(|scope| -> Result<(), BoxError> {
        let mut a = tar::Archive::new(r);
        a.set_preserve_permissions(false);
        for entry in a.entries()? {
            if failed.lock().unwrap().is_some() {
                break;
            }
            let mut entry = entry?;
            let Some(rel) = safe_relative(&entry.path()?) else {
                // Same as tar's own unpack: entries that would escape are skipped.
                continue;
            };
            no_symlink_on_the_way(out, &rel)?;
            let kind = entry.header().entry_type();
            let path = out.join(&rel);
            let mode = entry.header().mode().ok();
            let mtime = entry.header().mtime().ok();

            if kind.is_dir() {
                fs::create_dir_all(&path)?;
                continue;
            }
            let small_file = (kind.is_file() || kind == tar::EntryType::Continuous)
                && entry.size() <= TAR_BUFFER_MAX;
            // A path written twice (later entry wins) must not race with itself.
            if !written.insert(rel.clone()) || !small_file {
                wait_until(&|| in_flight.load(Ordering::Acquire) == 0);
            }
            if !small_file {
                // Links, devices and big files: tar's own careful, streaming unpack.
                entry.unpack_in(out)?;
                continue;
            }
            let mut data = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut data)?;
            wait_until(&|| in_flight.load(Ordering::Acquire) < TAR_IN_FLIGHT);
            in_flight.fetch_add(data.len(), Ordering::AcqRel);
            let (in_flight, failed) = (&in_flight, &failed);
            scope.spawn(move |_| {
                if let Err(e) = write_file(&path, &data, mode, mtime) {
                    failed.lock().unwrap().get_or_insert(e);
                }
                in_flight.fetch_sub(data.len(), Ordering::AcqRel);
            });
        }
        Ok(())
    })?;
    if let Some(e) = failed.into_inner().unwrap() {
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_paths_are_refused() {
        assert!(safe_relative(Path::new("../x")).is_none());
        assert!(safe_relative(Path::new("/etc/passwd")).is_none());
        assert!(safe_relative(Path::new("a/../../x")).is_none());
        assert_eq!(
            safe_relative(Path::new("./a/b")),
            Some(PathBuf::from("a/b"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn tar_cannot_write_through_its_own_symlink() {
        let work = tempfile::tempdir().unwrap();
        let outside = work.path().join("outside");
        fs::create_dir(&outside).unwrap();
        let arc = work.path().join("evil.tar");
        {
            let mut b = tar::Builder::new(File::create(&arc).unwrap());
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Symlink);
            h.set_size(0);
            h.set_mode(0o777);
            b.append_link(&mut h, "link", &outside).unwrap();
            let data = b"pwned";
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            b.append_data(&mut h, "link/escaped.txt", &data[..])
                .unwrap();
            b.finish().unwrap();
        }
        let out = work.path().join("dest");
        let _ = tar(File::open(&arc).unwrap(), &out);
        assert!(
            !outside.join("escaped.txt").exists(),
            "wrote through a symlink"
        );
    }

    #[test]
    fn tar_keeps_the_last_copy_of_a_duplicated_path() {
        let work = tempfile::tempdir().unwrap();
        let arc = work.path().join("dup.tar");
        {
            let mut b = tar::Builder::new(File::create(&arc).unwrap());
            for body in [&b"first"[..], &b"second"[..]] {
                let mut h = tar::Header::new_gnu();
                h.set_size(body.len() as u64);
                h.set_mode(0o644);
                b.append_data(&mut h, "same.txt", body).unwrap();
            }
            b.finish().unwrap();
        }
        let out = work.path().join("dest");
        tar(File::open(&arc).unwrap(), &out).unwrap();
        assert_eq!(fs::read_to_string(out.join("same.txt")).unwrap(), "second");
    }

    #[test]
    fn many_files_round_trip_through_parallel_zip_and_tar() {
        let work = tempfile::tempdir().unwrap();
        let src = work.path().join("src");
        for d in 0..6 {
            let dir = src.join(format!("d{d}"));
            fs::create_dir_all(&dir).unwrap();
            for f in 0..40 {
                let body = format!("dir {d} file {f} ").repeat(f * 50 + 1);
                fs::write(dir.join(format!("f{f}.txt")), body).unwrap();
            }
        }
        fs::create_dir_all(src.join("empty")).unwrap();
        // One file over the in-memory threshold takes the temp-file path in zip.
        fs::write(src.join("big.bin"), vec![7u8; (9 << 20) + 3]).unwrap();
        for c in ["zip", "tar.gz", "tar.bz2", "tar.xz", "tar.zst", "7z"] {
            let arc = work.path().join(format!("a.{c}"));
            super::super::pack(&src, c, &arc, tfg_core::Quality::Low).unwrap();
            let back = work.path().join(format!("back-{c}"));
            super::super::unpack(&arc, c, &back).unwrap();
            for e in walkdir::WalkDir::new(&src).min_depth(1) {
                let e = e.unwrap();
                let rel = e.path().strip_prefix(&src).unwrap();
                let other = back.join(rel);
                if e.file_type().is_dir() {
                    assert!(other.is_dir(), "{c}: missing dir {}", rel.display());
                } else {
                    assert_eq!(
                        fs::read(e.path()).unwrap(),
                        fs::read(&other).unwrap_or_default(),
                        "{c}: {}",
                        rel.display()
                    );
                }
            }
        }
    }
}
