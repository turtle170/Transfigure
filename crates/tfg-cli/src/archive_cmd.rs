//! `tfg compress` and `tfg extract`.

use std::path::Path;
use std::process::ExitCode;

use anyhow::bail;
use serde_json::json;
use tfg_core::job;
use tfg_formats::archive;
use tfg_formats::external::tools::SEVENZIP;

use crate::Context;
use crate::convert::{detect, lookup};
use crate::ui::show;

pub fn compress(
    ctx: &mut Context,
    path: &Path,
    format: Option<&str>,
    out_dir: Option<&Path>,
) -> anyhow::Result<ExitCode> {
    if !path.exists() {
        bail!("{}: no such file or folder", show(path));
    }
    let requested = lookup(format.unwrap_or(&ctx.config.output.compress_format))?;
    let Some((fmt, via_tar)) = archive::compress_format(requested, path.is_dir()) else {
        bail!(
            "{} isn't an archive or compression format (try zip, 7z, tar.gz, zst …)",
            requested.name
        )
    };
    if via_tar {
        ctx.ui.note(&format!(
            "folders are packed into a tar first: using {}",
            fmt.id
        ));
    }
    let output = archive::compress_output(path, fmt, out_dir);
    if ctx.dry_run {
        println!(
            "{} {} → {}",
            ctx.ui.dim("would compress"),
            show(path),
            show(&output)
        );
        return Ok(ExitCode::SUCCESS);
    }
    let speedup = (fmt.id == "7z")
        .then(|| crate::tools_cmd::offer_speedup(ctx, &SEVENZIP, "Creating .7z archives"));
    let q = ctx.opts.quality;
    let written = job::write_atomically(&output, ctx.overwrite, |staged| {
        archive::compress_into(path, fmt, staged, q)
    })?;
    let code = finish(ctx, path, &written, "compressed")?;
    if let Some(Some(line)) = speedup {
        ctx.ui.note(&line);
    }
    Ok(code)
}

pub fn extract(
    ctx: &Context,
    archive_path: &Path,
    out_dir: Option<&Path>,
) -> anyhow::Result<ExitCode> {
    let fmt = detect(archive_path)?;
    if !archive::can_extract(fmt) {
        if fmt.refines == Some("zip") {
            bail!(
                "{} is a {} file; it's zip-based, but extracting it isn't supported (rename it to .zip if you really want its insides)",
                show(archive_path),
                fmt.name
            );
        }
        bail!(
            "{} isn't an archive (it's {})",
            show(archive_path),
            fmt.name
        );
    }
    let output = archive::extract_output(archive_path, fmt, out_dir);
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
        archive::extract_into(archive_path, fmt, staged)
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
