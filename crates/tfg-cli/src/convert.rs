//! `tfg <in> <out>` and `tfg <inputs…> --to <format>`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use indicatif::{ProgressBar, ProgressStyle};
use serde_json::json;
use tfg_core::format::{self, Format};
use tfg_core::job::{self, Event, Job};

use crate::Context;
use crate::ui::show;

/// Detect a file's format, with friendly errors.
pub fn detect(path: &Path) -> anyhow::Result<&'static Format> {
    if !path.exists() {
        bail!("{}: no such file or folder", show(path));
    }
    let d = format::detect(path)
        .with_context(|| format!("couldn't read {}", show(path)))?
        .ok_or_else(|| {
            anyhow!(
                "can't tell what kind of file {} is (no known extension or signature)",
                show(path)
            )
        })?;
    Ok(d.format)
}

pub fn lookup(name: &str) -> anyhow::Result<&'static Format> {
    Format::lookup(name).ok_or_else(|| {
        anyhow!("unknown format `{name}` (run `tfg formats` to see what's supported)")
    })
}

pub fn run(
    ctx: &mut Context,
    files: &[PathBuf],
    to: Option<&str>,
    out_dir: Option<&Path>,
) -> anyhow::Result<ExitCode> {
    let (inputs, target, explicit_output): (&[PathBuf], &'static Format, Option<&Path>) =
        match (to, files) {
            (Some(t), inputs) => (inputs, lookup(t)?, None),
            (None, [input, output]) => {
                if output.is_dir() {
                    bail!(
                        "{} is a folder; to convert into it use `tfg {} --to FORMAT -o {}`",
                        show(output),
                        show(input),
                        show(output)
                    );
                }
                let target = Format::from_extension(output).ok_or_else(|| {
                anyhow!(
                    "can't tell what format {} should be; give it an extension or add --to FORMAT",
                    show(output)
                )
            })?;
                (std::slice::from_ref(input), target, Some(output.as_path()))
            }
            (None, [input]) => {
                let example = suggest_target(input);
                bail!(
                    "what should {} become? e.g. `tfg {0} --to {example}`, or name the output file",
                    show(input)
                )
            }
            (None, _) => bail!("to convert several files, add --to FORMAT (and optionally -o DIR)"),
        };

    offer_missing_tools(ctx, inputs, target)?;

    let mut jobs = Vec::new();
    let mut problems = Vec::new();
    for input in inputs {
        match plan(ctx, input, target, explicit_output, out_dir) {
            Ok(j) => jobs.push(j),
            Err(e) => problems.push((input.clone(), e)),
        }
    }
    if jobs.is_empty() {
        let mut msg = String::new();
        for (i, (_, e)) in problems.iter().enumerate() {
            if i > 0 {
                msg.push('\n');
            }
            msg.push_str(&format!("{e:#}"));
        }
        bail!(msg);
    }
    for (input, e) in &problems {
        ctx.ui.failed(&format!("{}: {e:#}", show(input)));
    }

    report_caveats(ctx, &jobs);

    if ctx.dry_run {
        return dry_run(ctx, &jobs, problems.len());
    }
    let speedup = if target.id == "7z" {
        crate::tools_cmd::offer_speedup(
            ctx,
            &tfg_formats::external::tools::SEVENZIP,
            "Creating .7z archives",
        )
    } else {
        None
    };
    let code = execute(ctx, &jobs, problems.len())?;
    if let Some(line) = speedup {
        ctx.ui.note(&line);
    }
    Ok(code)
}

/// If some inputs need a tool that isn't installed, offer to install it, then rebuild the
/// engine so the new routes exist.
fn offer_missing_tools(
    ctx: &mut Context,
    inputs: &[PathBuf],
    target: &'static Format,
) -> anyhow::Result<()> {
    if !ctx.config.tools.auto_detect {
        let helps = inputs.iter().filter_map(|i| detect(i).ok()).any(|from| {
            from.id != target.id && tfg_formats::missing_tools(&ctx.engine, from, target).is_some()
        });
        if helps {
            ctx.ui.note(
                "tools.auto_detect is off, so tfg isn't using ffmpeg, pandoc, LibreOffice or ImageMagick \
                 (turn it on with `tfg config set tools.auto_detect true`)",
            );
        }
        return Ok(());
    }
    let mut needed: Vec<&'static tfg_formats::external::tools::Tool> = Vec::new();
    let mut why = None;
    for input in inputs {
        let Ok(from) = detect(input) else { continue };
        if from.id == target.id {
            continue;
        }
        if let Some(missing) = tfg_formats::missing_tools(&ctx.engine, from, target) {
            why.get_or_insert_with(|| format!("Converting {} to {}", from.name, target.name));
            for t in missing {
                if !needed.iter().any(|n| n.id == t.id) {
                    needed.push(t);
                }
            }
        }
    }
    let Some(why) = why else { return Ok(()) };
    if crate::tools_cmd::offer_install(ctx.ui, &needed, &why, ctx.answer)? {
        ctx.engine = tfg_formats::engine();
    }
    Ok(())
}

/// A sensible example target for an input, for hints.
fn suggest_target(input: &Path) -> &'static str {
    let from = format::detect(input).ok().flatten().map(|d| d.format.id);
    match from {
        Some("png") => "webp",
        Some("directory") => "zip",
        Some(id) if Format::by_id(id).category == tfg_core::Category::Image => "png",
        Some("json") => "yaml",
        Some(id) if Format::by_id(id).category == tfg_core::Category::Data => "json",
        Some(id) if Format::by_id(id).category == tfg_core::Category::Archive => "zip",
        _ => "png",
    }
}

fn plan(
    ctx: &Context,
    input: &Path,
    target: &'static Format,
    explicit_output: Option<&Path>,
    out_dir: Option<&Path>,
) -> anyhow::Result<Job> {
    let from = detect(input)?;
    if from.id == target.id {
        bail!("{} is already {}", show(input), target.name);
    }
    let route = ctx.engine.route(from, target)?;
    let output = match explicit_output {
        Some(o) => o.to_path_buf(),
        None => job::default_output(input, from, target, out_dir),
    };
    Ok(Job {
        input: input.to_path_buf(),
        output,
        from,
        to: target,
        route,
    })
}

/// Warn once per distinct lossy step; mention other caveats as notes.
fn report_caveats(ctx: &Context, jobs: &[Job]) {
    let mut seen = BTreeSet::new();
    for j in jobs {
        for e in &j.route.steps {
            if !seen.insert((e.from, e.to)) {
                continue;
            }
            let caveat = e.note.map(|n| format!(": {n}")).unwrap_or_default();
            if e.lossy {
                ctx.ui
                    .warn(&format!("{} → {} is lossy{caveat}", e.from, e.to));
            } else if let Some(n) = e.note {
                ctx.ui.note(&format!("{} → {}: {n}", e.from, e.to));
            }
        }
    }
    if ctx.opts.quality == tfg_core::Quality::Lossless && jobs.iter().any(|j| j.route.is_lossy()) {
        ctx.ui
            .warn("--quality lossless can't make a lossy format lossless");
    }
}

fn dry_run(ctx: &Context, jobs: &[Job], failed: usize) -> anyhow::Result<ExitCode> {
    if ctx.ui.json {
        let plan: Vec<_> = jobs
            .iter()
            .map(|j| {
                json!({
                    "input": j.input, "output": j.output, "from": j.from.id, "to": j.to.id,
                    "route": j.route,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&plan)?);
    } else {
        for j in jobs {
            println!(
                "{} {} → {}  {}",
                ctx.ui.dim("would convert"),
                show(&j.input),
                show(&j.output),
                ctx.ui.dim(&format!("({})", j.route.describe()))
            );
        }
    }
    Ok(exit_for(failed))
}

fn exit_for(failed: usize) -> ExitCode {
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn execute(ctx: &Context, jobs: &[Job], already_failed: usize) -> anyhow::Result<ExitCode> {
    let bar = if ctx.ui.tty && !ctx.ui.quiet && !ctx.ui.json {
        let pb = if jobs.len() == 1 {
            ProgressBar::new_spinner()
        } else {
            ProgressBar::new(jobs.len() as u64)
        };
        pb.set_style(
            ProgressStyle::with_template(if jobs.len() == 1 {
                "{spinner:.magenta} {msg}"
            } else {
                "{spinner:.magenta} [{bar:30.magenta/238}] {pos}/{len} {msg}"
            })
            .expect("valid template")
            .progress_chars("━╸ "),
        );
        pb.enable_steady_tick(Duration::from_millis(80));
        Some(pb)
    } else {
        None
    };

    let ui = ctx.ui;
    let lines = Mutex::new(Vec::new());
    let on_event = |ev: Event| match ev {
        Event::Step {
            job,
            step,
            total,
            from,
            to,
        } => {
            if let Some(pb) = &bar {
                let name = jobs[job]
                    .input
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let of = if total > 1 {
                    format!(" ({}/{total})", step + 1)
                } else {
                    String::new()
                };
                pb.set_message(format!("{name}: {from} → {to}{of}"));
            }
        }
        Event::Finished { job, output, bytes } => {
            let line = format!(
                "{} → {}  {}",
                show(&jobs[job].input),
                show(&output),
                ui.dim(&tfg_formats::human_bytes(bytes))
            );
            match &bar {
                Some(pb) => {
                    pb.inc(1);
                    if !ui.quiet {
                        pb.println(format!("{} {line}", ui.green("✓")));
                    }
                }
                None => lines.lock().unwrap().push(line),
            }
        }
        Event::Failed { job, error } => {
            let line = format!("{}: {error}", show(&jobs[job].input));
            match &bar {
                Some(pb) => {
                    pb.inc(1);
                    pb.println(format!("{} {line}", ui.red("✗")));
                }
                None => ui.failed(&line),
            }
        }
        Event::Started { .. } => {}
    };

    let results = job::run_jobs(
        &ctx.engine,
        jobs,
        &ctx.opts,
        ctx.overwrite,
        ctx.jobs,
        &on_event,
    );
    if let Some(pb) = bar {
        pb.finish_and_clear();
    }
    for l in lines.into_inner().unwrap() {
        ui.done(&l);
    }

    let failed = results.iter().filter(|r| r.is_err()).count() + already_failed;
    if ui.json {
        let out: Vec<_> = jobs
            .iter()
            .zip(&results)
            .map(|(j, r)| match r {
                Ok(p) => json!({
                    "input": j.input, "output": p, "from": j.from.id, "to": j.to.id,
                    "route": j.route.describe(), "ok": true,
                    "bytes": job::size_on_disk(p),
                }),
                Err(e) => json!({
                    "input": j.input, "from": j.from.id, "to": j.to.id, "ok": false,
                    "error": e.to_string(),
                }),
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else if jobs.len() > 1 && !ui.quiet {
        let ok = results.len() - (failed - already_failed);
        ui.info(&format!(
            "{} converted{}",
            ok,
            if failed > 0 {
                format!(", {} failed", ui.red(&failed.to_string()))
            } else {
                String::new()
            }
        ));
    }
    Ok(exit_for(failed))
}
