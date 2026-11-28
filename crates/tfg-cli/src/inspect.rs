//! `tfg info`, `tfg formats`, `tfg route` and `tfg config`.

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context as _, anyhow, bail};
use serde_json::json;
use tfg_core::config::{Config, config_path};
use tfg_core::format::{self, Category, DetectedBy, FORMATS, Format};

use crate::Context;
use crate::convert::lookup;
use crate::ui::{Ui, show};

pub fn info(ctx: &Context, path: &Path) -> anyhow::Result<ExitCode> {
    if !path.exists() {
        bail!("{}: no such file or folder", show(path));
    }
    let d = format::detect(path)
        .with_context(|| format!("couldn't read {}", show(path)))?
        .ok_or_else(|| anyhow!("can't tell what kind of file {} is", show(path)))?;
    let f = d.format;
    let size = tfg_core::job::size_on_disk(path);
    let g = ctx.engine.graph();
    let details = tfg_formats::inspect(f, path);
    if ctx.ui.json {
        let extra: serde_json::Map<_, _> =
            details.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "path": path, "format": f.id, "name": f.name, "category": f.category,
                "mime": f.mime, "detected_by": d.by, "extension_said": d.extension_said,
                "bytes": size, "can_read": g.can_read(f.id), "can_write": g.can_write(f.id),
                "details": extra,
            }))?
        );
        return Ok(ExitCode::SUCCESS);
    }
    let ui = ctx.ui;
    let by = match d.by {
        DetectedBy::Both => "contents and extension",
        DetectedBy::Contents => "contents",
        DetectedBy::Extension => "extension only",
        DetectedBy::Directory => "folder",
    };
    println!("{}", ui.bold(&show(path)));
    let row = |k: &str, v: &str| println!("  {:<15} {v}", ui.dim(k));
    row("format", &format!("{} ({})", f.name, f.id));
    row("kind", f.category.label());
    row("detected by", by);
    row("size", &tfg_formats::human_bytes(size));
    for (k, v) in &details {
        row(k, v);
    }
    let conv = match (g.can_read(f.id), g.can_write(f.id)) {
        (true, true) => "read and write".to_string(),
        (true, false) => "read only".to_string(),
        (false, true) => "write only".to_string(),
        (false, false) => "no (needs an external tool; see `tfg doctor`)".to_string(),
    };
    row("conversion", &conv);
    if let Some(ext) = d.extension_said {
        ui.warn(&format!(
            "the extension says {ext}, but the contents are {}",
            f.name
        ));
    }
    Ok(ExitCode::SUCCESS)
}

pub fn formats(ctx: &Context) -> anyhow::Result<ExitCode> {
    let g = ctx.engine.graph();
    if ctx.ui.json {
        let list: Vec<_> = FORMATS
            .iter()
            .map(|f| {
                json!({
                    "id": f.id, "name": f.name, "extensions": f.extensions,
                    "category": f.category, "read": g.can_read(f.id), "write": g.can_write(f.id),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&list)?);
        return Ok(ExitCode::SUCCESS);
    }
    let ui = ctx.ui;
    let mut cats: Vec<Category> = FORMATS.iter().map(|f| f.category).collect();
    cats.sort();
    cats.dedup();
    for cat in cats {
        if cat == Category::Directory {
            continue;
        }
        println!("{}", ui.accent(&ui.bold(cat.label())));
        for f in FORMATS.iter().filter(|f| f.category == cat) {
            let (r, w) = (g.can_read(f.id), g.can_write(f.id));
            let status = match (r, w) {
                (true, true) => ui.green("read/write"),
                (true, false) => ui.green("read"),
                (false, true) => ui.green("write"),
                (false, false) => ui.dim("needs a tool (tfg doctor)"),
            };
            let exts = f
                .extensions
                .iter()
                .map(|e| format!(".{e}"))
                .collect::<Vec<_>>()
                .join(" ");
            println!(
                "  {:<10} {:<20} {:<28} {status}",
                f.id,
                f.name,
                ui.dim(&exts)
            );
        }
    }
    let n = g.edges().len();
    ui.info(&ui.dim(&format!(
        "\n{n} direct conversions; tfg chains them for anything else (see `tfg route`)."
    )));
    Ok(ExitCode::SUCCESS)
}

fn resolve(arg: &str) -> anyhow::Result<&'static Format> {
    let p = Path::new(arg);
    if p.exists() {
        return crate::convert::detect(p);
    }
    if let Some(f) = Format::from_extension(p) {
        return Ok(f);
    }
    lookup(arg)
}

pub fn route(ctx: &Context, from: &str, to: &str) -> anyhow::Result<ExitCode> {
    let (a, b) = (resolve(from)?, resolve(to)?);
    if a.id == b.id {
        bail!("both are {}; nothing to convert", a.name);
    }
    let r = ctx.engine.route(a, b)?;
    if ctx.ui.json {
        println!("{}", serde_json::to_string_pretty(&r)?);
        return Ok(ExitCode::SUCCESS);
    }
    let ui = ctx.ui;
    let lossy = r.lossy_steps().count();
    println!(
        "{}  {}",
        ui.bold(&r.describe()),
        ui.dim(&format!(
            "{} step{}, cost {}{}",
            r.steps.len(),
            if r.steps.len() == 1 { "" } else { "s" },
            r.cost,
            if lossy > 0 { ", lossy" } else { ", lossless" }
        ))
    );
    for (i, e) in r.steps.iter().enumerate() {
        let tag = if e.lossy {
            ui.yellow("lossy")
        } else {
            ui.green("lossless")
        };
        let note = e
            .note
            .map(|n| ui.dim(&format!("  {n}")))
            .unwrap_or_default();
        println!(
            "  {}. {} → {}  {} {tag}{note}",
            i + 1,
            e.from,
            e.to,
            ui.dim(&format!("[{}]", e.backend))
        );
    }
    Ok(ExitCode::SUCCESS)
}

pub fn config(
    ui: Ui,
    action: Option<&str>,
    key: Option<&str>,
    value: Option<&str>,
) -> anyhow::Result<ExitCode> {
    let path = config_path();
    let (mut cfg, created) = Config::load_or_init(&path)?;
    if created {
        ui.info(&format!("Created {} with default settings.", show(&path)));
    }
    match (action, key, value) {
        (None, _, _) | (Some("list"), _, _) => {
            if ui.json {
                let map: serde_json::Map<_, _> = cfg
                    .entries()
                    .into_iter()
                    .map(|(k, v)| (k, json!(v)))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&map)?);
            } else {
                println!("{}", ui.dim(&format!("# {}", show(&path))));
                for (k, v) in cfg.entries() {
                    println!("{k} = {}", if v.is_empty() { ui.dim("\"\"") } else { v });
                }
            }
        }
        (Some("path"), _, _) => println!("{}", path.display()),
        (Some("get"), Some(k), _) => println!("{}", cfg.get(k)?),
        (Some("set"), Some(k), Some(v)) => {
            cfg.set(k, v)?;
            cfg.save(&path)?;
            ui.done(&format!("{k} = {}", cfg.get(k)?));
        }
        (Some("reset"), _, _) => {
            Config::default().save(&path)?;
            ui.done("settings reset to defaults");
        }
        (Some("edit"), _, _) => {
            let editor = std::env::var("VISUAL")
                .or_else(|_| std::env::var("EDITOR"))
                .ok()
                .filter(|e| !e.trim().is_empty());
            match editor {
                Some(ed) => {
                    let mut parts = ed.split_whitespace();
                    let prog = parts.next().expect("non-empty");
                    let status = std::process::Command::new(prog)
                        .args(parts)
                        .arg(&path)
                        .status()
                        .with_context(|| format!("couldn't start editor `{ed}`"))?;
                    // Validate what the user saved.
                    Config::load_or_init(&path)?;
                    if !status.success() {
                        bail!("editor exited with {status}");
                    }
                }
                None => {
                    println!("{}", path.display());
                    ui.info("Set $EDITOR to edit it from here, or open that file in any editor.");
                }
            }
        }
        (Some("get"), None, _) => bail!("usage: tfg config get <key>"),
        (Some("set"), _, _) => bail!("usage: tfg config set <key> <value>"),
        (Some(other), _, _) => {
            bail!("unknown config action `{other}` (use get, set, edit, path or reset)")
        }
    }
    Ok(ExitCode::SUCCESS)
}
