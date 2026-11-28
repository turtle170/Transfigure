//! `tfg compress` and `tfg extract`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::bail;
use serde_json::json;
use tfg_core::format::{Category, Format};
use tfg_core::job;
use tfg_formats::archive::{self, Codec};

use crate::Context;
use crate::convert::{detect, lookup};
use crate::ui::show;

fn step_err(to: &'static str, e: impl Into<tfg_core::BoxError>) -> tfg_core::Error {
    tfg_core::Error::Step {
        backend: "archives",
        from: "file",
        to,
        source: e.into(),
    }
}

fn file_name(p: &Path) -> String {
    p.canonicalize()
        .ok()
        .as_deref()
        .unwrap_or(p)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "archive".into())
}

pub fn compress(
    ctx: &Context,
    path: &Path,
    format: Option<&str>,
    out_dir: Option<&Path>,
) -> anyhow::Result<ExitCode> {
    if !path.exists() {
        bail!("{}: no such file or folder", show(path));
    }
    let requested = lookup(format.unwrap_or(&ctx.config.output.compress_format))?;
    let is_dir = path.is_dir();
    let fmt: &'static Format = match requested.category {
        Category::Archive => requested,
        // A folder can't go in a single stream: put it in a tar first.
        Category::Compressed if is_dir => {
            let tar = Format::by_id(match requested.id {
                "gz" => "tar.gz",
                "zst" => "tar.zst",
                "xz" => "tar.xz",
                "bz2" => "tar.bz2",
                "lz4" => "tar.lz4",
                _ => "tar.br",
            });
            ctx.ui.note(&format!(
                "folders are packed into a tar first: using {}",
                tar.id
            ));
            tar
        }
        Category::Compressed => requested,
        _ => bail!(
            "{} isn't an archive or compression format (try zip, 7z, tar.gz, zst …)",
            requested.name
        ),
    };

    let name = file_name(path);
    let parent = out_dir
        .map(Path::to_path_buf)
        .or_else(|| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    // Streams wrap the whole name (notes.txt.gz); archives of a file replace its extension.
    let out_name = if fmt.category == Category::Compressed || is_dir {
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
    let output = parent.join(out_name);

    if ctx.dry_run {
        println!(
            "{} {} → {}",
            ctx.ui.dim("would compress"),
            show(path),
            show(&output)
        );
        return Ok(ExitCode::SUCCESS);
    }
    let q = ctx.opts.quality;
    let written = job::write_atomically(&output, ctx.overwrite, |staged| {
        if fmt.category == Category::Compressed {
            let codec = Codec::of(fmt.id).expect("stream format has a codec");
            archive::compress_file(path, staged, codec, q).map_err(|e| step_err(fmt.id, e))
        } else {
            archive::pack(path, fmt.id, staged, q).map_err(|e| step_err(fmt.id, e))
        }
    })?;
    finish(ctx, path, &written, "compressed")
}

pub fn extract(
    ctx: &Context,
    archive_path: &Path,
    out_dir: Option<&Path>,
) -> anyhow::Result<ExitCode> {
    let fmt = detect(archive_path)?;
    let name = file_name(archive_path);
    let parent = out_dir
        .map(Path::to_path_buf)
        .or_else(|| archive_path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = fmt.strip_extension(&name).to_string();
    let stem = if stem == name {
        format!("{name}.out")
    } else {
        stem
    };
    let output = parent.join(stem);

    let kind = match fmt.category {
        Category::Archive => "archive",
        Category::Compressed => "stream",
        _ if fmt.refines == Some("zip") => bail!(
            "{} is a {} file; it's zip-based, but extracting it isn't supported (rename it to .zip if you really want its insides)",
            show(archive_path),
            fmt.name
        ),
        _ => bail!(
            "{} isn't an archive (it's {})",
            show(archive_path),
            fmt.name
        ),
    };
    if ctx.dry_run {
        println!(
            "{} {} → {}",
            ctx.ui.dim("would extract"),
            show(archive_path),
            show(&output)
        );
        return Ok(ExitCode::SUCCESS);
    }
    let written = job::write_atomically(&output, ctx.overwrite, |staged| {
        if kind == "stream" {
            let codec = Codec::of(fmt.id).expect("stream format has a codec");
            archive::decompress_file(archive_path, staged, codec).map_err(|e| step_err("file", e))
        } else {
            archive::unpack(archive_path, fmt.id, staged).map_err(|e| step_err("directory", e))
        }
    })?;
    finish(ctx, archive_path, &written, "extracted")
}

fn finish(ctx: &Context, input: &Path, output: &Path, verb: &str) -> anyhow::Result<ExitCode> {
    let bytes = job::size_on_disk(output);
    if ctx.ui.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "input": input, "output": output, "ok": true, "bytes": bytes, "action": verb,
            }))?
        );
    } else {
        let before = job::size_on_disk(input);
        // Tiny inputs can grow (archive headers); only brag when it actually shrank.
        let ratio = if verb == "compressed" && before > 0 && bytes < before {
            format!(
                ", {:.0}% smaller",
                100.0 - bytes as f64 * 100.0 / before as f64
            )
        } else {
            String::new()
        };
        ctx.ui.done(&format!(
            "{} → {}  {}",
            show(input),
            show(output),
            ctx.ui
                .dim(&format!("{}{ratio}", tfg_formats::human_bytes(bytes)))
        ));
    }
    Ok(ExitCode::SUCCESS)
}
