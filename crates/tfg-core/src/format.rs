//! The format registry: every format Transfigure knows about, and detection.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

/// Broad family a format belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Image,
    Data,
    Archive,
    Compressed,
    Directory,
    Audio,
    Video,
    Document,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Image => "Images",
            Category::Data => "Data",
            Category::Archive => "Archives",
            Category::Compressed => "Compressed streams",
            Category::Directory => "Folders",
            Category::Audio => "Audio",
            Category::Video => "Video",
            Category::Document => "Documents",
        }
    }
}

/// A file format. All formats live in the static [`FORMATS`] table.
#[derive(Debug, Serialize)]
pub struct Format {
    /// Stable identifier, e.g. `"jpeg"`, `"tar.gz"`.
    pub id: &'static str,
    /// Human name, e.g. `"JPEG"`.
    pub name: &'static str,
    /// File extensions without the dot; the first is used when naming outputs.
    pub extensions: &'static [&'static str],
    pub mime: &'static str,
    pub category: Category,
    /// Whether encoding to this format can lose information.
    pub lossy: bool,
    /// A more general format this one is a specialisation of (`tar.gz` refines `gz`,
    /// `docx` refines `zip`). Used to reconcile magic bytes with the extension.
    #[serde(skip)]
    pub refines: Option<&'static str>,
}

impl PartialEq for Format {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for Format {}

impl Format {
    /// The extension used when naming output files.
    pub fn primary_extension(&self) -> &'static str {
        self.extensions.first().copied().unwrap_or(self.id)
    }

    pub fn is_directory(&self) -> bool {
        self.category == Category::Directory
    }

    /// Look a format up by id, extension or alias (`"jpg"`, `".JPG"`, `"tgz"`, `"folder"`).
    pub fn lookup(name: &str) -> Option<&'static Format> {
        let n = name.trim().trim_start_matches('.').to_ascii_lowercase();
        if n.is_empty() {
            return None;
        }
        let alias = match n.as_str() {
            "dir" | "folder" => "directory",
            "yml" => "yaml",
            "jpg" | "jpe" => "jpeg",
            "tif" => "tiff",
            "mpk" | "mp" => "msgpack",
            "zstd" => "zst",
            "gzip" => "gz",
            "bzip2" => "bz2",
            "brotli" => "br",
            "7zip" => "7z",
            other => other,
        };
        FORMATS
            .iter()
            .find(|f| f.id == alias)
            .or_else(|| FORMATS.iter().find(|f| f.extensions.contains(&alias)))
    }

    /// Guess a format from a path's extension alone (longest match wins, so `.tar.gz`
    /// beats `.gz`).
    pub fn from_extension(path: &Path) -> Option<&'static Format> {
        let file = path.file_name()?.to_str()?.to_ascii_lowercase();
        FORMATS
            .iter()
            .flat_map(|f| f.extensions.iter().map(move |e| (f, *e)))
            .filter(|(_, ext)| {
                file.len() > ext.len() + 1
                    && file.ends_with(ext)
                    && file.as_bytes()[file.len() - ext.len() - 1] == b'.'
            })
            .max_by_key(|(_, ext)| ext.len())
            .map(|(f, _)| f)
    }

    pub fn by_id(id: &str) -> &'static Format {
        FORMATS
            .iter()
            .find(|f| f.id == id)
            .unwrap_or_else(|| panic!("unknown format id `{id}`"))
    }

    /// Strip this format's extension from a file name, e.g. `photo.tar.gz` → `photo`.
    pub fn strip_extension<'a>(&self, file_name: &'a str) -> &'a str {
        let lower = file_name.to_ascii_lowercase();
        for ext in self.extensions {
            let suffix = format!(".{ext}");
            if lower.ends_with(&suffix) && lower.len() > suffix.len() {
                return &file_name[..file_name.len() - suffix.len()];
            }
        }
        file_name
    }
}

/// How a format was determined.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DetectedBy {
    /// File contents (magic bytes) and extension agree.
    Both,
    /// File contents only (the extension was missing, unknown or wrong).
    Contents,
    /// Extension only (text formats have no magic bytes).
    Extension,
    /// The path is a folder.
    Directory,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Detection {
    pub format: &'static Format,
    pub by: DetectedBy,
    /// Set when the extension disagreed with the contents.
    pub extension_said: Option<&'static str>,
}

/// Detect the format of a file or folder from its contents and extension.
pub fn detect(path: &Path) -> std::io::Result<Option<Detection>> {
    let meta = std::fs::metadata(path)?;
    if meta.is_dir() {
        return Ok(Some(Detection {
            format: Format::by_id("directory"),
            by: DetectedBy::Directory,
            extension_said: None,
        }));
    }
    let mut buf = [0u8; 8192];
    let mut file = File::open(path)?;
    let mut n = 0;
    while n < buf.len() {
        let read = file.read(&mut buf[n..])?;
        if read == 0 {
            break;
        }
        n += read;
    }
    Ok(detect_bytes(&buf[..n], Format::from_extension(path)))
}

/// Pure detection logic, separated from I/O for testing.
pub fn detect_bytes(head: &[u8], by_ext: Option<&'static Format>) -> Option<Detection> {
    let by_magic = magic_format(head);
    match (by_magic, by_ext) {
        (Some(m), Some(e)) if m == e => Some(Detection {
            format: e,
            by: DetectedBy::Both,
            extension_said: None,
        }),
        // The extension names a specialisation of what the bytes show (docx is a zip,
        // tar.gz is a gzip stream): trust the extension.
        (Some(m), Some(e)) if refines(e, m) => Some(Detection {
            format: e,
            by: DetectedBy::Both,
            extension_said: None,
        }),
        (Some(m), Some(e)) => Some(Detection {
            format: m,
            by: DetectedBy::Contents,
            extension_said: Some(e.id),
        }),
        (Some(m), None) => Some(Detection {
            format: m,
            by: DetectedBy::Contents,
            extension_said: None,
        }),
        (None, Some(e)) => Some(Detection {
            format: e,
            by: DetectedBy::Extension,
            extension_said: None,
        }),
        (None, None) => None,
    }
}

fn refines(specific: &Format, general: &Format) -> bool {
    let mut cur = specific.refines;
    while let Some(id) = cur {
        if id == general.id {
            return true;
        }
        cur = Format::by_id(id).refines;
    }
    false
}

fn magic_format(head: &[u8]) -> Option<&'static Format> {
    // Formats `infer` doesn't know, or reports under a different name.
    if head.starts_with(b"qoif") {
        return Some(Format::by_id("qoi"));
    }
    if head.len() >= 4 && head[..4] == [0x04, 0x22, 0x4d, 0x18] {
        return Some(Format::by_id("lz4"));
    }
    let kind = infer::get(head)?;
    let id = match kind.mime_type() {
        "image/png" => "png",
        "image/jpeg" => "jpeg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "image/vnd.microsoft.icon" | "image/x-icon" => "ico",
        "image/avif" => "avif",
        "image/heif" | "image/heic" => "heic",
        "application/zip" => "zip",
        "application/x-tar" => "tar",
        "application/gzip" => "gz",
        "application/zstd" => "zst",
        "application/x-xz" => "xz",
        "application/x-bzip2" => "bz2",
        "application/x-7z-compressed" => "7z",
        "application/pdf" => "pdf",
        "application/epub+zip" => "epub",
        "video/mp4" => "mp4",
        "video/x-matroska" => "mkv",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "audio/mpeg" => "mp3",
        "audio/x-wav" | "audio/wav" => "wav",
        "audio/x-flac" | "audio/flac" => "flac",
        "audio/ogg" => "ogg",
        "video/x-msvideo" => "avi",
        "text/rtf" | "application/rtf" => "rtf",
        _ => return None,
    };
    Some(Format::by_id(id))
}

macro_rules! fmt {
    ($id:expr, $name:expr, [$($ext:expr),*], $mime:expr, $cat:ident, $lossy:expr) => {
        fmt!($id, $name, [$($ext),*], $mime, $cat, $lossy, None)
    };
    ($id:expr, $name:expr, [$($ext:expr),*], $mime:expr, $cat:ident, $lossy:expr, $refines:expr) => {
        Format {
            id: $id,
            name: $name,
            extensions: &[$($ext),*],
            mime: $mime,
            category: Category::$cat,
            lossy: $lossy,
            refines: $refines,
        }
    };
}

/// Every format Transfigure knows. Knowing a format doesn't mean it can be converted:
/// that depends on which backends registered edges for it.
pub static FORMATS: &[Format] = &[
    // Images
    fmt!("png", "PNG", ["png"], "image/png", Image, false),
    fmt!(
        "jpeg",
        "JPEG",
        ["jpg", "jpeg", "jpe"],
        "image/jpeg",
        Image,
        true
    ),
    fmt!("webp", "WebP", ["webp"], "image/webp", Image, false),
    fmt!("gif", "GIF", ["gif"], "image/gif", Image, true),
    fmt!("bmp", "BMP", ["bmp"], "image/bmp", Image, false),
    fmt!("tiff", "TIFF", ["tiff", "tif"], "image/tiff", Image, false),
    fmt!(
        "ico",
        "ICO",
        ["ico"],
        "image/vnd.microsoft.icon",
        Image,
        false
    ),
    fmt!("avif", "AVIF", ["avif"], "image/avif", Image, true),
    fmt!("qoi", "QOI", ["qoi"], "image/qoi", Image, false),
    fmt!("tga", "TGA", ["tga"], "image/x-tga", Image, false),
    fmt!(
        "pnm",
        "PNM (PPM/PGM/PBM)",
        ["ppm", "pgm", "pbm", "pnm", "pam"],
        "image/x-portable-anymap",
        Image,
        false
    ),
    fmt!("heic", "HEIC", ["heic", "heif"], "image/heic", Image, true),
    fmt!("svg", "SVG", ["svg"], "image/svg+xml", Image, false),
    // Data
    fmt!("json", "JSON", ["json"], "application/json", Data, false),
    fmt!(
        "yaml",
        "YAML",
        ["yaml", "yml"],
        "application/yaml",
        Data,
        false
    ),
    fmt!("toml", "TOML", ["toml"], "application/toml", Data, false),
    fmt!("csv", "CSV", ["csv"], "text/csv", Data, false),
    fmt!("xml", "XML", ["xml"], "application/xml", Data, false),
    fmt!("ron", "RON", ["ron"], "application/ron", Data, false),
    fmt!(
        "msgpack",
        "MessagePack",
        ["msgpack", "mpk"],
        "application/msgpack",
        Data,
        false
    ),
    fmt!("cbor", "CBOR", ["cbor"], "application/cbor", Data, false),
    // Archives (containers of many files)
    fmt!("zip", "ZIP", ["zip"], "application/zip", Archive, false),
    fmt!("tar", "TAR", ["tar"], "application/x-tar", Archive, false),
    fmt!(
        "tar.gz",
        "TAR + gzip",
        ["tar.gz", "tgz"],
        "application/gzip",
        Archive,
        false,
        Some("gz")
    ),
    fmt!(
        "tar.zst",
        "TAR + Zstandard",
        ["tar.zst", "tzst"],
        "application/zstd",
        Archive,
        false,
        Some("zst")
    ),
    fmt!(
        "tar.xz",
        "TAR + xz",
        ["tar.xz", "txz"],
        "application/x-xz",
        Archive,
        false,
        Some("xz")
    ),
    fmt!(
        "tar.bz2",
        "TAR + bzip2",
        ["tar.bz2", "tbz2", "tbz"],
        "application/x-bzip2",
        Archive,
        false,
        Some("bz2")
    ),
    fmt!(
        "tar.lz4",
        "TAR + LZ4",
        ["tar.lz4"],
        "application/x-lz4",
        Archive,
        false,
        Some("lz4")
    ),
    fmt!(
        "tar.br",
        "TAR + Brotli",
        ["tar.br"],
        "application/x-brotli",
        Archive,
        false
    ),
    fmt!(
        "7z",
        "7-Zip",
        ["7z"],
        "application/x-7z-compressed",
        Archive,
        false
    ),
    // Single-stream compression
    fmt!("gz", "gzip", ["gz"], "application/gzip", Compressed, false),
    fmt!(
        "zst",
        "Zstandard",
        ["zst"],
        "application/zstd",
        Compressed,
        false
    ),
    fmt!("xz", "xz", ["xz"], "application/x-xz", Compressed, false),
    fmt!(
        "bz2",
        "bzip2",
        ["bz2"],
        "application/x-bzip2",
        Compressed,
        false
    ),
    fmt!(
        "lz4",
        "LZ4",
        ["lz4"],
        "application/x-lz4",
        Compressed,
        false
    ),
    fmt!(
        "br",
        "Brotli",
        ["br"],
        "application/x-brotli",
        Compressed,
        false
    ),
    // Pseudo-format: a folder on disk
    fmt!(
        "directory",
        "Folder",
        [],
        "inode/directory",
        Directory,
        false
    ),
    // Converted by external tools (ffmpeg, pandoc, LibreOffice, ImageMagick)
    fmt!("mp4", "MP4", ["mp4", "m4v"], "video/mp4", Video, true),
    fmt!("mkv", "Matroska", ["mkv"], "video/x-matroska", Video, true),
    fmt!("webm", "WebM", ["webm"], "video/webm", Video, true),
    fmt!("mov", "QuickTime", ["mov"], "video/quicktime", Video, true),
    fmt!("avi", "AVI", ["avi"], "video/x-msvideo", Video, true),
    fmt!("mp3", "MP3", ["mp3"], "audio/mpeg", Audio, true),
    fmt!("wav", "WAV", ["wav"], "audio/wav", Audio, false),
    fmt!("flac", "FLAC", ["flac"], "audio/flac", Audio, false),
    fmt!("ogg", "Ogg Vorbis", ["ogg"], "audio/ogg", Audio, true),
    fmt!("opus", "Opus", ["opus"], "audio/opus", Audio, true),
    fmt!("aac", "AAC", ["aac", "m4a"], "audio/aac", Audio, true),
    fmt!(
        "md",
        "Markdown",
        ["md", "markdown"],
        "text/markdown",
        Document,
        false
    ),
    fmt!(
        "html",
        "HTML",
        ["html", "htm"],
        "text/html",
        Document,
        false
    ),
    fmt!("pdf", "PDF", ["pdf"], "application/pdf", Document, false),
    fmt!(
        "docx",
        "Word",
        ["docx"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Document,
        false,
        Some("zip")
    ),
    fmt!(
        "xlsx",
        "Excel",
        ["xlsx"],
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Document,
        false,
        Some("zip")
    ),
    fmt!(
        "pptx",
        "PowerPoint",
        ["pptx"],
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Document,
        false,
        Some("zip")
    ),
    fmt!(
        "odt",
        "OpenDocument Text",
        ["odt"],
        "application/vnd.oasis.opendocument.text",
        Document,
        false,
        Some("zip")
    ),
    fmt!(
        "epub",
        "EPUB",
        ["epub"],
        "application/epub+zip",
        Document,
        false,
        Some("zip")
    ),
    fmt!(
        "rtf",
        "Rich Text",
        ["rtf"],
        "application/rtf",
        Document,
        false
    ),
    fmt!(
        "ods",
        "OpenDocument Spreadsheet",
        ["ods"],
        "application/vnd.oasis.opendocument.spreadsheet",
        Document,
        false,
        Some("zip")
    ),
    fmt!(
        "odp",
        "OpenDocument Presentation",
        ["odp"],
        "application/vnd.oasis.opendocument.presentation",
        Document,
        false,
        Some("zip")
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0\0\x10JFIF\0";
    const GZIP: &[u8] = b"\x1f\x8b\x08\0\0\0\0\0";
    const ZIP: &[u8] = b"PK\x03\x04\x14\0\0\0";

    fn ext(name: &str) -> Option<&'static Format> {
        Format::from_extension(Path::new(name))
    }

    #[test]
    fn ids_and_extensions_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for f in FORMATS {
            assert!(seen.insert(f.id), "duplicate id {}", f.id);
        }
        let mut exts = std::collections::HashSet::new();
        for f in FORMATS {
            for e in f.extensions {
                assert!(exts.insert(*e), "duplicate extension {e}");
            }
        }
    }

    #[test]
    fn refines_points_at_real_formats() {
        for f in FORMATS {
            if let Some(r) = f.refines {
                Format::by_id(r);
            }
        }
    }

    #[test]
    fn lookup_handles_aliases_and_case() {
        assert_eq!(Format::lookup("JPG").unwrap().id, "jpeg");
        assert_eq!(Format::lookup(".yml").unwrap().id, "yaml");
        assert_eq!(Format::lookup("tgz").unwrap().id, "tar.gz");
        assert_eq!(Format::lookup("folder").unwrap().id, "directory");
        assert_eq!(Format::lookup("zstd").unwrap().id, "zst");
        assert!(Format::lookup("nope").is_none());
        assert!(Format::lookup("").is_none());
    }

    #[test]
    fn compound_extensions_win() {
        assert_eq!(ext("a.tar.gz").unwrap().id, "tar.gz");
        assert_eq!(ext("A.TAR.ZST").unwrap().id, "tar.zst");
        assert_eq!(ext("notes.gz").unwrap().id, "gz");
        assert_eq!(ext("photo.JPG").unwrap().id, "jpeg");
        assert!(ext("gz").is_none(), "a bare name is not an extension");
        assert!(ext("README").is_none());
    }

    #[test]
    fn strip_extension_handles_compound() {
        let f = Format::by_id("tar.gz");
        assert_eq!(f.strip_extension("backup.TAR.GZ"), "backup");
        assert_eq!(Format::by_id("jpeg").strip_extension("a.b.jpeg"), "a.b");
        assert_eq!(Format::by_id("png").strip_extension("noext"), "noext");
    }

    #[test]
    fn magic_and_extension_agree() {
        let d = detect_bytes(PNG, ext("a.png")).unwrap();
        assert_eq!((d.format.id, d.by), ("png", DetectedBy::Both));
    }

    #[test]
    fn wrong_extension_trusts_contents() {
        let d = detect_bytes(JPEG, ext("actually-a-jpeg.png")).unwrap();
        assert_eq!(d.format.id, "jpeg");
        assert_eq!(d.by, DetectedBy::Contents);
        assert_eq!(d.extension_said, Some("png"));
    }

    #[test]
    fn compound_extension_refines_magic() {
        let d = detect_bytes(GZIP, ext("x.tar.gz")).unwrap();
        assert_eq!(d.format.id, "tar.gz");
        let d = detect_bytes(GZIP, ext("x.gz")).unwrap();
        assert_eq!(d.format.id, "gz");
        let d = detect_bytes(ZIP, ext("report.docx")).unwrap();
        assert_eq!(d.format.id, "docx");
    }

    #[test]
    fn text_formats_fall_back_to_extension() {
        let d = detect_bytes(b"{\"a\": 1}", ext("a.json")).unwrap();
        assert_eq!((d.format.id, d.by), ("json", DetectedBy::Extension));
    }

    #[test]
    fn no_extension_uses_contents() {
        let d = detect_bytes(PNG, None).unwrap();
        assert_eq!((d.format.id, d.by), ("png", DetectedBy::Contents));
        assert!(detect_bytes(b"hello", None).is_none());
    }

    #[test]
    fn detects_directories() {
        let dir = tempfile::tempdir().unwrap();
        let d = detect(dir.path()).unwrap().unwrap();
        assert_eq!((d.format.id, d.by), ("directory", DetectedBy::Directory));
    }
}
