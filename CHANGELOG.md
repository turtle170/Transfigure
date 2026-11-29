# Changelog

All notable changes to Transfigure. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

### Faster

- Every archive and compression format uses all cores by default, and files stream straight into the compressor. Parallel gzip (pigz-style, one ordinary gzip stream), parallel bzip2 (pbzip2-style), multi-threaded xz, zstd and 7z, and parallel zip (each entry, and large entries in chunks). On a 216 MB folder: tar.gz 2.0 s → 0.44 s, zip → 0.55 s, tar.zst 0.23 s.
- Extracting zip, tar.* and 7z writes files in parallel (zip: 0.17 s for the same folder).
- `.7z` uses 7-Zip when it's installed (faster and smaller). If it isn't, tfg offers to install it; declining still writes the archive and prints the install command. `tfg doctor` lists 7-Zip as an optional speed-up.
- Faster deflate everywhere (zlib-rs backend).

### Added

- On macOS, HEIC photos, MOV ⇄ MP4 and audio convert with the system's own tools: no FFmpeg or ImageMagick needed.
- `tfg install` lists the free tools tfg can use; `tfg install <name>` installs one, `tfg install all` everything missing.

### Fixed

- Phone photos with a rotation tag come out upright (the tag used to be dropped along with the location data).
- Ogg and Opus output with ffmpeg builds that lack libvorbis or libopus (recent Homebrew): tfg falls back to ffmpeg's own encoders.

## 0.1.0

The first release. One command, `tfg` (or `transfigure`), converts files, compresses and extracts.

### Converting

- Point it at a file and name the output: `tfg photo.png photo.webp`. Formats come from extensions and are double-checked against the file's contents.
- Batch conversion: `tfg *.png --to webp -o web/`, in parallel.
- Conversions are routed through a graph of formats, so `tfg` chains steps when there's no direct one (`tar.gz → folder → zip`, `md → docx → pdf`) and picks the cheapest, least lossy path. `tfg route A B` shows it.
- Lossy steps are always flagged before they run.
- Never overwrites by default (`photo (1).webp`), writes atomically, and cleans up after Ctrl+C.

### Built in (no setup)

- **Images:** PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, QOI, TGA, PNM; AVIF output.
- **Data:** JSON, YAML, TOML, CSV, XML, RON, MessagePack, CBOR.
- **Archives:** ZIP, 7z, TAR, TAR.GZ, TAR.ZST, TAR.XZ, TAR.BZ2, TAR.LZ4, TAR.BR. Create with `tfg compress`, unpack with `tfg extract` (protected against zip-slip, and no `site/site/` nesting), or convert between them.
- **Compressed files:** gzip, Zstandard, xz, bzip2, LZ4, Brotli.

### With external tools

- **FFmpeg:** video (MP4, MKV, WebM, MOV, AVI), audio (MP3, WAV, FLAC, Ogg, Opus, AAC), audio from video, video → GIF.
- **Pandoc:** Markdown, HTML, DOCX, ODT, EPUB, RTF.
- **LibreOffice:** Word, Excel, PowerPoint and OpenDocument files between each other and to PDF; spreadsheets ↔ CSV.
- **ImageMagick:** HEIC, SVG and AVIF input.
- `tfg doctor` shows which tools are installed and what each unlocks.
- When a conversion needs a missing tool, `tfg` offers to install it with your package manager (`[y/N]`), or prints the command. `--yes` and `--no` answer ahead of time.

### Terminal UI

- Run `tfg` with no arguments for a full-screen, dark terminal UI: drop in a file, or fuzzy-search with `@`, pick a target, watch the queue.
- Command palette (`Ctrl+P`), slash commands, settings, and a key reference (`?`).

### Everything else

- `tfg info`, `tfg formats`, `tfg config`.
- `--json` output and stable exit codes (0 ok, 1 failed, 2 usage, 130 interrupted).
- Installers for macOS, Linux and Windows; prebuilt binaries for x86_64 and Apple Silicon/ARM64.
