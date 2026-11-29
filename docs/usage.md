# Using Transfigure

`tfg` and `transfigure` are the same program. This guide uses `tfg`.

- [Converting](#converting)
- [Compressing and extracting](#compressing-and-extracting)
- [Finding out about files](#finding-out-about-files)
- [External tools](#external-tools)
- [The terminal UI](#the-terminal-ui)
- [Settings](#settings)
- [Scripting](#scripting)

## Converting

Name the input and the output. The formats come from the file extensions:

```bash
tfg photo.heic photo.png
tfg notes.md notes.pdf
tfg data.yaml data.json
```

To convert several files, give a target format with `--to`. Each output goes next to its input, or into a folder given with `-o`:

```bash
tfg *.png --to webp
tfg shots/*.png --to jpeg -o web/
```

### How tfg finds a route

Every format is a node in a graph, and every converter is an edge. When there's no direct converter, `tfg` chains steps and picks the cheapest, least lossy path:

```console
$ tfg route backup.tar.gz backup.zip
tar.gz → directory → zip  2 steps, cost 20, lossless
  1. tar.gz → directory  [archives] lossless
  2. directory → zip  [archives] lossless
```

With Pandoc and LibreOffice installed, `tfg route notes.md notes.pdf` gives `md → docx → pdf`.

`tfg route` takes file names or bare format names (`tfg route heic webp`).

### Quality

`--quality low|balanced|high|lossless` (default `balanced`, or `quality` in the config) controls what lossy formats keep:

| | JPEG / WebP / AVIF quality | MP3 / AAC | x264 video | gzip / zstd level |
|---|---|---|---|---|
| low | 60 | 96k | CRF 30 | 1 / 1 (fastest) |
| balanced | 82 | 192k | CRF 23 | 6 / 6 |
| high | 92 | 256k | CRF 18 | 9 / 15 |
| lossless | 100, or the format's lossless mode | 320k | `-qp 0` | 9 / 19 (smallest) |

A conversion to a lossy format is flagged before it runs, whatever the preset. `--quality lossless` can't make a lossy format lossless, and `tfg` says so.

### Safety

- **Never overwrites.** If `photo.webp` exists, you get `photo (1).webp`. Pass `--overwrite` (or set `output.overwrite`) to replace it.
- **Atomic.** Output is written to a hidden `.tfg-partial-*` file and renamed only when complete. A crash, a failure or Ctrl+C leaves no half-written files.
- **Checks contents, not just names.** A `.jpg` that's really a PNG is read as a PNG, and `tfg info` tells you.
- `--dry-run` (`-n`) shows what would happen without writing anything.

## Compressing and extracting

```bash
tfg compress site/                  # site.zip (or output.compress_format)
tfg compress site/ --as tar.zst     # zip, 7z, tar, tar.gz, tar.zst, tar.xz, tar.bz2, tar.lz4, tar.br
tfg compress big.log --as zst       # a single file: gz, zst, xz, bz2, lz4, br
tfg extract backup.tar.gz           # → backup/
tfg extract notes.txt.gz            # → notes.txt
tfg old.tar.gz new.zip              # convert between archive formats
```

Extracting:

- Avoids `site/site/` nesting: if an archive holds a single top-level folder, that folder is the output.
- Refuses entries that would escape the output folder (zip-slip and tar-slip), and absolute paths.
- `gz` on a folder means `tar.gz`.

Speed: files stream straight from disk into the compressor, and every format uses all your cores by default. gzip and zip are deflated in parallel chunks (like pigz, and the output is still one ordinary stream), bzip2 works like pbzip2, xz, zstd and 7z use their encoders' own threads. Extracting zip, tar and 7z writes files in parallel. (Decompressing a single `.bz2` or `.xz` stream stays on one core.) `jobs` in the settings caps the threads.

For `.7z`, tfg uses [7-Zip](https://www.7-zip.org) when it's installed: it's faster and packs tighter than the built-in writer. If it isn't, `tfg compress --as 7z` asks once whether to install it; **n** still makes the archive with the built-in writer and prints the install command at the end.

## Finding out about files

```bash
tfg info mystery.bin      # format, how it was detected, size, image size, archive entries …
tfg formats               # every format, with what can read and write it
tfg doctor                # which external tools are installed
```

## External tools

Images, data files, archives and compression are built in. Video, audio, documents, office files, PDF output, HEIC and SVG use free tools you may already have:

| Tool | What it adds |
|---|---|
| [FFmpeg](https://ffmpeg.org) | MP4 · MKV · WebM · MOV · AVI · MP3 · WAV · FLAC · Ogg · Opus · AAC; audio from video; video → GIF |
| [Pandoc](https://pandoc.org) | Markdown · HTML · DOCX · ODT · EPUB · RTF |
| [LibreOffice](https://www.libreoffice.org) | Word, Excel, PowerPoint and OpenDocument between each other and → PDF; spreadsheets ↔ CSV |
| [ImageMagick](https://imagemagick.org) | HEIC · SVG · AVIF input |
| [7-Zip](https://www.7-zip.org) | Optional: faster, smaller `.7z` (tfg writes .7z without it) |

On a Mac, iPhone photos (HEIC), MOV ⇄ MP4 and audio (WAV, FLAC, AAC/M4A, including the sound from a video) work out of the box: tfg uses the tools macOS ships (`sips`, `avconvert`, `afconvert`) when FFmpeg or ImageMagick isn't there. Photo location data is still removed, and photos come out the right way up.

Install them yourself whenever you like:

```bash
tfg install              # what can be installed, and what's there already
tfg install libreoffice  # one (or several: tfg install ffmpeg pandoc)
tfg install all          # everything that's missing
tfg install all -n       # just show the commands
```

`tfg install` uses whichever package manager you have, and doesn't ask first: asking for it is the answer. Names are forgiving (`FFmpeg`, `7-zip`, `office`, `magick`).

When a conversion needs a tool you don't have, `tfg` asks:

```
! Converting MP4 to MP3 needs FFmpeg, which isn't installed.
  Install it now with `brew install ffmpeg`? [y/N]
```

- **y** runs that command (Homebrew, apt, dnf, pacman, zypper, apk, winget, Scoop or Chocolatey: whichever you have), then carries on with the conversion. Commands that use `sudo` are flagged first.
- **n** (or Enter) prints the command for you to run yourself, and installs nothing.
- `--yes` and `--no` answer ahead of time. In a script, CI job or pipe, with `--json`, or with `--dry-run`, the answer is always **no**.

To point `tfg` at a particular copy of a tool, set `TFG_FFMPEG`, `TFG_PANDOC`, `TFG_LIBREOFFICE`, `TFG_IMAGEMAGICK` or `TFG_7ZIP` to its path. To make `tfg` ignore external tools entirely, run `tfg config set tools.auto_detect false`.

## The terminal UI

Run `tfg` with no arguments.

1. Type or paste a path, drop a file onto the window, or type `@` and part of a name to fuzzy-search the current folder.
2. Pick what it should become. Type to filter the list; lossy targets are marked, and targets that need a missing tool are listed under **Needs a tool** with the install command.
3. The job runs in the queue at the bottom. Press Tab to move into the queue, then Enter on a finished job to open its output.

| Key | What it does |
|---|---|
| `↵` | Open the typed path, or convert to the selected format |
| `@name` | Fuzzy file search (Tab goes into folders) |
| `photo.png webp` | Convert straight away, no menu |
| `/` | Slash commands: `/open /find /compress /extract /quality /cd /settings /formats /clear /help /quit` |
| `Ctrl+P` | Command palette |
| `?` | Every key |
| `Tab` / `Shift+Tab` | Switch between prompt and queue / cycle quality |
| Queue `r` `d` `c` | Retry / remove / clear finished |
| `Esc` | Back |
| `Ctrl+C` | Clear, close, or quit (asks first while jobs are running) |

The UI is dark-only and uses 24-bit colour, falling back to the nearest 256 colours in terminals that don't support it (such as macOS Terminal.app).

## Settings

Settings live in `config.toml`:

| System | Location |
|---|---|
| macOS, Linux | `~/.config/transfigure/config.toml` (or `$XDG_CONFIG_HOME/transfigure`) |
| Windows | `%APPDATA%\Transfigure\config.toml` |

`TFG_CONFIG_DIR` overrides the folder.

```bash
tfg config                              # show everything
tfg config get quality
tfg config set output.compress_format 7z
tfg config edit                         # open in $EDITOR
tfg config path
tfg config reset
```

| Key | Default | Meaning |
|---|---|---|
| `quality` | `balanced` | Default `--quality` |
| `jobs` | `0` | Parallel jobs; 0 means one per CPU |
| `output.dir` | `""` | Folder for outputs; empty means next to the input |
| `output.overwrite` | `false` | Replace existing files instead of adding ` (1)` |
| `output.compress_format` | `zip` | Default for `tfg compress` |
| `metadata.keep` | `true` | Reserved; not used yet (see below) |
| `metadata.strip_gps` | `true` | Reserved; not used yet (see below) |
| `tools.auto_detect` | `true` | Use FFmpeg, Pandoc, LibreOffice and ImageMagick when found |

Command-line flags always win over the config file.

> **Metadata in v0.1:** image conversions, built in or through ImageMagick, don't copy metadata, so EXIF data, including GPS location, never reaches the output. FFmpeg conversions keep tags such as title and artist but always clear location tags. Choosing what to keep (the `metadata.*` settings) is planned for a later release.

## Scripting

- `--json` prints machine-readable results for every command (`tfg doctor --json`, `tfg info x --json`, `tfg a.png b.webp --json`).
- `--quiet` prints only errors.
- `tfg` never prompts when stdin or stderr isn't a terminal.
- `NO_COLOR` turns colour off.

| Exit code | Meaning |
|---|---|
| 0 | Success |
| 1 | A conversion failed, or there's no way to do it |
| 2 | Bad command line (also: bare `tfg` without a terminal) |
| 130 | Interrupted with Ctrl+C |
