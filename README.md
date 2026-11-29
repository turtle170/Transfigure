<div align="center">

<img src="docs/assets/icon/icon-128.png" width="96" height="96" alt="Transfigure icon: a square becoming a circle">

# Transfigure

**Point it at a file, say what you want, get it.**

One fast, local, open-source tool that converts anything to anything, and compresses and decompresses whatever's left.

[![CI](https://github.com/turtle170/Transfigure/actions/workflows/ci.yml/badge.svg)](https://github.com/turtle170/Transfigure/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/transfigure.svg?logo=rust)](https://crates.io/crates/transfigure)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
<br>
![macOS](https://img.shields.io/badge/macOS-000000?logo=apple&logoColor=white)
![Linux](https://img.shields.io/badge/Linux-FCC624?logo=linux&logoColor=black)
![Windows](https://img.shields.io/badge/Windows-0078D6?logo=windows&logoColor=white)

<img src="docs/assets/demo.gif" alt="tfg converting files in the CLI and the terminal UI" width="760">

</div>

```console
$ tfg vacation.png vacation.webp
✓ vacation.png → vacation.webp  1.8 MiB

$ tfg compress my-project/ --as tar.zst
✓ my-project → my-project.tar.zst  4.2 MiB, 71% smaller
```

## 🖱️ The app

Not a terminal person? Get the app: drop files on it, pick what they should become.

**[Download for Mac](https://transfigure.twgtsw.workers.dev/install-mac)** · **[Download for Windows](https://transfigure.twgtsw.workers.dev/install-windows)** · [Linux AppImage](https://transfigure.twgtsw.workers.dev/get/linux)

Each download page walks you through the one-time "unverified app" prompt, with pictures.

## 🚀 Quick start

**macOS**: Homebrew or the install script

```bash
brew install turtle170/tap/transfigure
```

```bash
curl -fsSL https://github.com/turtle170/Transfigure/releases/latest/download/transfigure-installer.sh | sh
```

**Linux**: Homebrew or the install script

```bash
brew install turtle170/tap/transfigure
```

```bash
curl -fsSL https://github.com/turtle170/Transfigure/releases/latest/download/transfigure-installer.sh | sh
```

**Windows**: Scoop or PowerShell

```powershell
scoop bucket add turtle170 https://github.com/turtle170/scoop-bucket; scoop install transfigure
```

```powershell
irm https://github.com/turtle170/Transfigure/releases/latest/download/transfigure-installer.ps1 | iex
```

You get two commands, `tfg` and `transfigure`, which do the same thing. The install scripts check the download's SHA-256, need no admin rights, and put the binaries in `~/.local/bin` (Windows: `%LOCALAPPDATA%\Programs\Transfigure\bin`). Prebuilt binaries cover macOS (Apple Silicon and Intel), Linux (x86_64 and ARM64, any distribution) and Windows (x86_64).

Then run `tfg doctor` to see which optional tools you already have.

## 🪄 Everyday commands

```bash
tfg photo.jpg photo.png               # formats come from the extensions
tfg *.png --to webp -o web/           # batch convert into a folder
tfg config.yaml config.json           # data formats too
tfg export.json rows.csv              # JSON records → spreadsheet rows
tfg compress site/ --as 7z            # pack a folder (default: zip)
tfg extract backup.tar.gz             # unpack, without the site/site/ nesting
tfg info mystery-file                 # what is this, really?
tfg route old.tar.gz new.zip          # show how tfg would get there
tfg talk.mov talk.mp4                 # video, audio and documents use ffmpeg, pandoc …
tfg doctor                            # … see which of those tools you have
tfg                                   # open the terminal UI
```

Handy flags: `--quality low|balanced|high|lossless`, `--dry-run`, `--json`, `--overwrite`, `-j 8`.

### 🖥️ The terminal UI

Run `tfg` on its own to open the terminal UI:

- Drop a file onto the terminal, type a path, or type `@` to fuzzy-search your folder.
- Pick what the file should become from the list of formats it can turn into. Lossy targets are marked before you choose.
- Jobs run in the background queue. Press Enter on a finished job to convert its output again.
- `photo.png webp` in the prompt converts straight away.
- `/` opens slash commands (`/compress`, `/extract`, `/settings` …), `Ctrl+P` opens the command palette, and `?` lists every key.

## 💡 Why Transfigure?

- **One tool, one syntax.** No more remembering whether it's `convert`, `ffmpeg -i`, `tar -czvf` or `7z a`. It's `tfg in out`.
- **It finds the route for you.** Formats are nodes in a graph and converters are edges, so `tfg` chains steps (`tar.gz → folder → zip`) and picks the cheapest, least lossy path.
- **Honest about quality.** Every lossy step is flagged before it runs, never silently.
- **Safe by default.** It never overwrites (`photo (1).jpg`), writes atomically so a crash or Ctrl+C leaves no half-finished files, and blocks zip-slip/tar-slip on extract.
- **Batteries included, heavy stuff optional.** Images, data and archives are built in with zero setup. Video, documents and office files use ffmpeg, pandoc or LibreOffice when you have them, and `tfg` offers to install them when you don't.
- **Local, private, fast.** Pure Rust, parallel by default, no cloud, no telemetry.
- **Scriptable.** `--json` output and stable exit codes for CI and scripts.

## 📦 Supported formats

| Kind | Formats | Status |
|---|---|---|
| 🖼️ **Images** | PNG · JPEG · WebP · GIF · BMP · TIFF · ICO · QOI · TGA · PNM | ✅ read & write |
| | AVIF | ✅ write |
| | HEIC · SVG | ✅ read via ImageMagick |
| 🧾 **Data** | JSON · YAML · TOML · CSV · XML · RON · MessagePack · CBOR | ✅ read & write |
| 🗜️ **Archives** | ZIP · 7z · TAR · TAR.GZ · TAR.ZST · TAR.XZ · TAR.BZ2 · TAR.LZ4 · TAR.BR | ✅ create, extract & convert |
| 📄 **Compressed files** | gzip · Zstandard · xz · bzip2 · LZ4 · Brotli | ✅ compress, decompress & convert |
| 🎬 **Video** | MP4 · MKV · WebM · MOV · AVI, and video → GIF | ✅ via ffmpeg |
| 🎵 **Audio** | MP3 · WAV · FLAC · Ogg · Opus · AAC, and audio from video | ✅ via ffmpeg |
| 📚 **Documents** | Markdown · HTML · DOCX · ODT · EPUB · RTF | ✅ via pandoc |
| 🏢 **Office & PDF** | DOCX · XLSX · PPTX · ODT · ODS · ODP · RTF · CSV → PDF and each other | ✅ via LibreOffice |

Formats marked "via" need that tool installed. If a conversion needs one you don't have, `tfg` names it and offers to install it with your package manager (Homebrew, apt, dnf, pacman, winget, Scoop …). Answer `y` and it installs it then carries on; answer `n` and it prints the command instead. Use `--yes` or `--no` to answer ahead of time; without a terminal the answer is always no.

Within each kind, every format converts to every other. Run `tfg formats` for the live list and `tfg route A B` to see how any conversion happens.

## ⚡ Speed

<img src="docs/assets/bench.gif" alt="tfg against macOS sips and tar on the same files" width="760">

On an Apple Silicon Mac, against the tools that ship with macOS: 40 photos to JPEG in 0.04 s (`sips`: 0.55 s), and a 216 MB folder to tar.gz in 0.52 s (`tar -czf`: 3.9 s), with a slightly smaller archive. Both archives extract to identical files. Re-record with `vhs docs/tapes/bench.tape`.

## Build from source

You need a recent stable Rust toolchain.

```bash
git clone https://github.com/turtle170/Transfigure && cd Transfigure && cargo install --locked --path crates/tfg
```

## Documentation

- [Website](https://transfigure.twgtsw.workers.dev): overview, downloads and a feedback form
- [Using Transfigure](docs/usage.md): every command, flag, setting and key
- [Changelog](CHANGELOG.md)
- [Releasing](docs/releasing.md), for maintainers

## Contributing

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence

[Apache License 2.0](LICENSE)
