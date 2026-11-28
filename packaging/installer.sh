#!/bin/sh
# Transfigure installer for macOS and Linux.
#
#   curl -fsSL https://github.com/turtle170/Transfigure/releases/latest/download/transfigure-installer.sh | sh
#
# Downloads the right prebuilt `tfg` for this machine, checks its SHA-256, and puts `tfg` and
# `transfigure` in ~/.local/bin (or $TFG_INSTALL_DIR). It doesn't use sudo and doesn't change
# shell profiles; it tells you if the folder isn't on your PATH.
#
# Environment:
#   TFG_INSTALL_DIR   where to put the binaries (default: ~/.local/bin)
#   TFG_VERSION       a release tag such as v0.1.0 (default: the latest release)
#   TFG_DOWNLOAD_URL  base URL to download from (for mirrors and testing)
set -eu

repo="turtle170/Transfigure"
dir="${TFG_INSTALL_DIR:-$HOME/.local/bin}"

say() { printf '%s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }

case "$(uname -s)" in
  Darwin) os="apple-darwin" ;;
  Linux) os="unknown-linux-musl" ;;
  *) die "unsupported system $(uname -s); on Windows use transfigure-installer.ps1" ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch="x86_64" ;;
  arm64 | aarch64) arch="aarch64" ;;
  *) die "unsupported CPU $(uname -m); build from source with: cargo install transfigure" ;;
esac
# An x86_64 shell under Rosetta on an Apple Silicon Mac should still get the native build.
if [ "$os" = "apple-darwin" ] && [ "$arch" = "x86_64" ] &&
  [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = "1" ]; then
  arch="aarch64"
fi
target="$arch-$os"
asset="transfigure-$target.tar.gz"

proto="=https"
if [ -n "${TFG_DOWNLOAD_URL:-}" ]; then
  base="$TFG_DOWNLOAD_URL"
  proto="=https,http,file"
elif [ -n "${TFG_VERSION:-}" ]; then
  base="https://github.com/$repo/releases/download/$TFG_VERSION"
else
  base="https://github.com/$repo/releases/latest/download"
fi

fetch() { # fetch URL FILE
  if command -v curl >/dev/null 2>&1; then
    curl --proto "$proto" --tlsv1.2 -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then
    wget -q "$1" -O "$2"
  else
    die "need curl or wget to download"
  fi
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

tmp="$(mktemp -d)"
# Keep the real exit status: a failed install must not look like a success.
trap 'code=$?; rm -rf "$tmp"; exit $code' EXIT
trap 'exit 130' INT TERM

say "Downloading Transfigure for ${target}..."
fetch "$base/$asset" "$tmp/$asset" || die "couldn't download $base/$asset"
fetch "$base/$asset.sha256" "$tmp/$asset.sha256" || die "couldn't download the checksum for $asset"
want="$(cut -d' ' -f1 <"$tmp/$asset.sha256")"
got="$(sha256 "$tmp/$asset")"
[ "$want" = "$got" ] || die "checksum mismatch for $asset (expected $want, got $got)"

tar -xzf "$tmp/$asset" -C "$tmp"
mkdir -p "$dir"
for bin in tfg transfigure; do
  src="$(find "$tmp" -type f -name "$bin" | head -n 1)"
  [ -n "$src" ] || die "$bin missing from $asset"
  # Copy to a temp name, then rename: an already running tfg keeps working.
  cp "$src" "$dir/.$bin.new"
  chmod 755 "$dir/.$bin.new"
  mv -f "$dir/.$bin.new" "$dir/$bin"
done

version="$("$dir/tfg" --version 2>/dev/null || echo tfg)"
say "✓ Installed $version to $dir"
case ":$PATH:" in
  *":$dir:"*) say "Run \`tfg --help\` to get started, or just \`tfg\` for the terminal UI." ;;
  *)
    say ""
    say "$dir isn't on your PATH yet. Add this line to your shell profile (~/.zshrc, ~/.bashrc ...):"
    say ""
    say "    export PATH=\"$dir:\$PATH\""
    ;;
esac
