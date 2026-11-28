//! Multi-threaded stream compressors that still write ordinary, single-tool-readable files.
//!
//! - [`ParGz`] works like pigz: the input is cut into chunks, each chunk is deflated on its
//!   own thread (primed with the previous chunk's last 32 KiB so the ratio barely changes)
//!   and the pieces are joined into one gzip member with one CRC. Any gzip reader opens it.
//! - [`ParBz2`] works like pbzip2: each chunk becomes a complete bzip2 stream and the
//!   streams are concatenated, which `bzip2 -d` and every multi-stream reader accept.
//!
//! Work runs on the current rayon pool, so a batch of conversions shares one set of
//! threads instead of each job starting its own.

use std::io::{self, Write};

use flate2::{Compress, Compression, FlushCompress, Status};
use rayon::prelude::*;

/// Deflate's window: a chunk can refer back this far into the previous one.
const WINDOW: usize = 32 * 1024;
/// pigz's default block size.
const GZ_CHUNK: usize = 128 * 1024;
/// pbzip2's default block size (and bzip2's largest block at level 9).
const BZ2_CHUNK: usize = 900 * 1000;

/// How many chunks to compress per round: enough to keep every thread busy.
fn batch() -> usize {
    rayon::current_num_threads().max(1) * 4
}

/// Parallel raw-deflate writer: the core of [`ParGz`] and of large zip entries.
/// [`ParDeflate::finish`] returns the writer, the CRC-32 and both sizes.
pub struct ParDeflate<W: Write> {
    out: W,
    level: u32,
    buf: Vec<u8>,
    chunks: Vec<Vec<u8>>,
    /// The tail of the last chunk written, used as the next chunk's dictionary.
    dict: Vec<u8>,
    crc: crc32fast::Hasher,
    len: u64,
    written: u64,
}

/// What a finished deflate stream looked like.
pub struct Deflated<W> {
    pub out: W,
    pub crc: u32,
    /// Uncompressed bytes.
    pub len: u64,
    /// Compressed bytes.
    pub written: u64,
}

impl<W: Write> ParDeflate<W> {
    pub fn new(out: W, level: u32) -> Self {
        Self {
            out,
            level,
            buf: Vec::with_capacity(GZ_CHUNK),
            chunks: Vec::new(),
            dict: Vec::new(),
            crc: crc32fast::Hasher::new(),
            len: 0,
            written: 0,
        }
    }

    fn compress_batch(&mut self, last: bool) -> io::Result<()> {
        let chunks = std::mem::take(&mut self.chunks);
        let n = chunks.len();
        let dicts: Vec<&[u8]> = (0..n)
            .map(|i| {
                if i == 0 {
                    &self.dict[..]
                } else {
                    tail(&chunks[i - 1])
                }
            })
            .collect();
        let level = self.level;
        let done: Vec<io::Result<(Vec<u8>, crc32fast::Hasher)>> = chunks
            .par_iter()
            .zip(dicts.par_iter())
            .enumerate()
            .map(|(i, (data, dict))| {
                let mut h = crc32fast::Hasher::new();
                h.update(data);
                Ok((deflate_chunk(level, dict, data, last && i + 1 == n)?, h))
            })
            .collect();
        for r in done {
            let (bytes, h) = r?;
            self.out.write_all(&bytes)?;
            self.written += bytes.len() as u64;
            self.crc.combine(&h);
        }
        if let Some(c) = chunks.last() {
            self.dict = tail(c).to_vec();
        }
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<Deflated<W>> {
        let rest = std::mem::take(&mut self.buf);
        // An empty input still needs one final (empty) deflate block.
        if !rest.is_empty() || self.chunks.is_empty() {
            self.chunks.push(rest);
        }
        self.compress_batch(true)?;
        Ok(Deflated {
            crc: self.crc.clone().finalize(),
            len: self.len,
            written: self.written,
            out: self.out,
        })
    }
}

impl<W: Write> Write for ParDeflate<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let take = data.len().min(GZ_CHUNK - self.buf.len());
        self.buf.extend_from_slice(&data[..take]);
        self.len += take as u64;
        if self.buf.len() == GZ_CHUNK {
            let full = std::mem::replace(&mut self.buf, Vec::with_capacity(GZ_CHUNK));
            self.chunks.push(full);
            if self.chunks.len() >= batch() {
                self.compress_batch(false)?;
            }
        }
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        // Chunks are only complete once full; flushing early would cost ratio for nothing.
        self.out.flush()
    }
}

/// Parallel gzip writer: one gzip member around a [`ParDeflate`] stream.
/// Call [`ParGz::finish`] to write the trailer.
pub struct ParGz<W: Write>(ParDeflate<W>);

impl<W: Write> ParGz<W> {
    pub fn new(mut out: W, level: u32) -> io::Result<Self> {
        let xfl = match level {
            9 => 2,
            1 => 4,
            _ => 0,
        };
        // Magic, deflate, no flags, no mtime, extra flags, OS "unknown" (as flate2 writes).
        out.write_all(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, xfl, 255])?;
        Ok(Self(ParDeflate::new(out, level)))
    }

    pub fn finish(self) -> io::Result<W> {
        let Deflated {
            mut out, crc, len, ..
        } = self.0.finish()?;
        out.write_all(&crc.to_le_bytes())?;
        out.write_all(&(len as u32).to_le_bytes())?;
        out.flush()?;
        Ok(out)
    }
}

impl<W: Write> Write for ParGz<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn tail(chunk: &[u8]) -> &[u8] {
    &chunk[chunk.len().saturating_sub(WINDOW)..]
}

/// Deflate one chunk as raw deflate. Non-final chunks end with a sync flush, so they end
/// on a byte boundary and the next chunk's blocks can follow directly.
fn deflate_chunk(level: u32, dict: &[u8], data: &[u8], last: bool) -> io::Result<Vec<u8>> {
    let mut c = Compress::new(Compression::new(level), false);
    if !dict.is_empty() {
        c.set_dictionary(dict).map_err(io::Error::other)?;
    }
    let flush = if last {
        FlushCompress::Finish
    } else {
        FlushCompress::Sync
    };
    let mut out = Vec::with_capacity(data.len() / 2 + 1024);
    loop {
        if out.len() == out.capacity() {
            out.reserve(out.capacity().max(4096));
        }
        let consumed = c.total_in() as usize;
        let status = c
            .compress_vec(&data[consumed..], &mut out, flush)
            .map_err(io::Error::other)?;
        let all_in = c.total_in() as usize == data.len();
        match status {
            Status::StreamEnd => break,
            // A sync flush is complete once all input is in and output space is left over.
            _ if !last && all_in && out.len() < out.capacity() => break,
            _ => {}
        }
    }
    Ok(out)
}

/// Parallel bzip2 writer: concatenated bzip2 streams. Call [`ParBz2::finish`].
pub struct ParBz2<W: Write> {
    out: W,
    level: u32,
    buf: Vec<u8>,
    chunks: Vec<Vec<u8>>,
    wrote_any: bool,
}

impl<W: Write> ParBz2<W> {
    pub fn new(out: W, level: u32) -> Self {
        Self {
            out,
            level,
            buf: Vec::with_capacity(BZ2_CHUNK),
            chunks: Vec::new(),
            wrote_any: false,
        }
    }

    fn compress_batch(&mut self) -> io::Result<()> {
        let level = self.level;
        let done: Vec<io::Result<Vec<u8>>> = std::mem::take(&mut self.chunks)
            .par_iter()
            .map(|data| {
                let mut e = bzip2::write::BzEncoder::new(
                    Vec::with_capacity(data.len() / 3),
                    bzip2::Compression::new(level),
                );
                e.write_all(data)?;
                e.finish()
            })
            .collect();
        for r in done {
            self.out.write_all(&r?)?;
            self.wrote_any = true;
        }
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        let rest = std::mem::take(&mut self.buf);
        if !rest.is_empty() || (!self.wrote_any && self.chunks.is_empty()) {
            self.chunks.push(rest);
        }
        self.compress_batch()?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for ParBz2<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let take = data.len().min(BZ2_CHUNK - self.buf.len());
        self.buf.extend_from_slice(&data[..take]);
        if self.buf.len() == BZ2_CHUNK {
            let full = std::mem::replace(&mut self.buf, Vec::with_capacity(BZ2_CHUNK));
            self.chunks.push(full);
            if self.chunks.len() >= batch() {
                self.compress_batch()?;
            }
        }
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// Compressible but not trivially so, and longer than several chunks.
    fn sample(len: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(len);
        let mut x: u32 = 12345;
        while v.len() < len {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let word = ["alpha ", "beta ", "gamma ", "delta\n", "tfg "][(x >> 16) as usize % 5];
            v.extend_from_slice(word.as_bytes());
            if x.is_multiple_of(7) {
                v.extend_from_slice(&x.to_le_bytes());
            }
        }
        v.truncate(len);
        v
    }

    fn gz(data: &[u8], level: u32) -> Vec<u8> {
        let mut e = ParGz::new(Vec::new(), level).unwrap();
        // Odd write sizes cross chunk boundaries at awkward places.
        for piece in data.chunks(77_777) {
            e.write_all(piece).unwrap();
        }
        e.finish().unwrap()
    }

    #[test]
    fn gzip_is_one_member_any_reader_can_open() {
        for len in [
            0,
            1,
            1000,
            GZ_CHUNK,
            GZ_CHUNK + 1,
            5 * GZ_CHUNK + 333,
            3_000_000,
        ] {
            let data = sample(len);
            for level in [1, 6, 9] {
                let out = gz(&data, level);
                // The single-member decoder must see everything: no concatenation needed.
                let mut back = Vec::new();
                flate2::read::GzDecoder::new(&out[..])
                    .read_to_end(&mut back)
                    .unwrap();
                assert_eq!(back, data, "len {len} level {level}");
            }
        }
    }

    #[test]
    fn gzip_ratio_is_close_to_single_threaded() {
        let data = sample(4_000_000);
        let ours = gz(&data, 6).len();
        let mut e = flate2::write::GzEncoder::new(Vec::new(), Compression::new(6));
        e.write_all(&data).unwrap();
        let theirs = e.finish().unwrap().len();
        assert!(
            (ours as f64) < theirs as f64 * 1.02,
            "parallel {ours} vs single {theirs}"
        );
    }

    #[test]
    fn bzip2_streams_concatenate() {
        for len in [0, 10, BZ2_CHUNK, 2 * BZ2_CHUNK + 5] {
            let data = sample(len);
            let mut e = ParBz2::new(Vec::new(), 6);
            for piece in data.chunks(65_536) {
                e.write_all(piece).unwrap();
            }
            let out = e.finish().unwrap();
            let mut back = Vec::new();
            bzip2::read::MultiBzDecoder::new(&out[..])
                .read_to_end(&mut back)
                .unwrap();
            assert_eq!(back, data, "len {len}");
        }
    }
}
