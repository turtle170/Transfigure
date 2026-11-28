# Contributing to Transfigure

Thanks for helping!

## Setup

You need a recent stable Rust toolchain (see `rust-toolchain.toml`).

```sh
cargo build
cargo test
```

## Before you open a pull request

CI runs these on Windows, macOS and Linux; please run them locally first:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Layout

| Crate | Purpose |
|---|---|
| `crates/tfg-core` | Format registry, conversion graph, job runner |
| `crates/tfg-formats` | Conversion backends (each behind a feature flag) |
| `crates/tfg-cli` | Command-line interface (clap) |
| `crates/tfg-tui` | Terminal UI (ratatui) |
| `crates/tfg` | The `tfg` and `transfigure` binaries |

## Adding a converter

A converter is an edge in the conversion graph: it declares its source format, its target format and a cost, and the graph takes care of routing. (The details arrive in milestone M1.)

By contributing, you agree your work is licensed under the Apache License 2.0.
