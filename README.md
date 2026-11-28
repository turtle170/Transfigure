# Transfigure

**Point it at a file, say what you want, get it.**

Transfigure (`tfg`) is an open-source anything-to-anything converter, compressor and decompressor, written in Rust. It comes with a fast CLI and a dark terminal UI.

> **Status:** early development (milestone M0: project skeleton). Nothing converts yet.

## What it will do

```sh
tfg photo.heic photo.png          # infer formats from extensions
tfg *.png --to webp -o out/       # batch convert
tfg compress my-folder/ --as zst  # compress a file or folder
tfg extract archive.7z            # unpack
tfg route report.docx report.epub # show how tfg would get there
tfg                               # open the TUI
```

- **Conversion graph:** each format is a node and each converter is an edge. `tfg` finds the best route, even through intermediate formats, and warns you before any lossy step.
- **Hybrid engine:** images, data formats and archives are built in, with no setup. Audio/video, documents and office files use ffmpeg, pandoc, LibreOffice or ImageMagick if you have them. If a tool is missing, `tfg` asks whether to install it.
- **Local only:** no cloud, no telemetry.

## Install

Coming with v0.1.0: Homebrew (macOS/Linux), Scoop (Windows), and `curl | sh` / `irm | iex` install scripts.

To build from source now:

```sh
git clone https://github.com/turtle170/Transfigure
cd Transfigure
cargo build --release
./target/release/tfg --version
```

## Licence

[Apache License 2.0](LICENSE)
