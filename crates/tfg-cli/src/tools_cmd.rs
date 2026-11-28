//! `tfg doctor`, and offering to install a missing tool.

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use serde_json::json;
use tfg_core::config::config_path;
use tfg_formats::external::tools::{TOOLS, Tool};

use crate::Context;
use crate::ui::{Ui, show};

/// How to answer "install it?" prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Ask on the terminal (or treat as "no" when there is none).
    Ask,
    Yes,
    No,
}

pub fn doctor(ctx: &Context) -> anyhow::Result<ExitCode> {
    let ui = ctx.ui;
    let rows: Vec<_> = TOOLS
        .iter()
        .map(|t| {
            let found = t.find();
            let version = found.as_ref().and_then(|f| t.version(f));
            (t, found, version)
        })
        .collect();
    let interactive = std::io::stdout().is_terminal();
    let truecolor =
        std::env::var("COLORTERM").is_ok_and(|v| v.contains("truecolor") || v.contains("24bit"));
    if ui.json {
        let tools: Vec<_> = rows
            .iter()
            .map(|(t, f, v)| {
                json!({
                    "id": t.id, "name": t.name, "found": f.is_some(),
                    "path": f.as_ref().map(|f| &f.path), "version": v,
                    "unlocks": t.unlocks, "speedup": t.is_speedup(),
                    "install": t.install_command().map(|c| c.to_string()),
                    "homepage": t.homepage,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "version": tfg_core::VERSION, "target": tfg_core::target(),
                "builtin": ["images", "data", "archives"],
                "tools": tools,
                "auto_detect": ctx.config.tools.auto_detect,
                "package_manager": TOOLS.iter().find_map(|t| t.install_command()).map(|c| c.manager),
                "terminal": {"interactive": interactive, "truecolor": truecolor},
                "config": config_path(),
            }))?
        );
        return Ok(ExitCode::SUCCESS);
    }
    println!("{}", ui.bold(&tfg_core::long_version()));
    println!();
    println!("{}", ui.bold("Built in"));
    println!(
        "  {} images, data files, archives and compression (no setup needed)",
        ui.green("✓")
    );
    println!();
    println!("{}", ui.bold("External tools"));
    let width = TOOLS.iter().map(|t| t.name.len()).max().unwrap_or(0);
    let mut missing = 0;
    for (t, found, version) in &rows {
        match found {
            Some(f) => println!(
                "  {} {:<width$}  {}  {}",
                ui.green("✓"),
                t.name,
                version.as_deref().unwrap_or("?"),
                ui.dim(&show(&f.path)),
            ),
            None if t.is_speedup() => println!(
                "  {} {:<width$}  {}",
                ui.dim("·"),
                t.name,
                ui.dim("not found (optional speed-up)")
            ),
            None => {
                missing += 1;
                println!(
                    "  {} {:<width$}  {}",
                    ui.red("✗"),
                    t.name,
                    ui.dim("not found")
                );
            }
        }
        println!("    {}", ui.dim(t.unlocks));
        if found.is_none() {
            match t.install_command() {
                Some(c) => println!("    install: {}", ui.accent(&c.to_string())),
                None => println!("    install: {}", t.homepage),
            }
        }
    }
    if !ctx.config.tools.auto_detect {
        println!();
        ui.warn("tools.auto_detect is off, so tfg won't use these (turn it on with `tfg config set tools.auto_detect true`)");
    }
    println!();
    println!("{}", ui.bold("Terminal"));
    println!(
        "  {}  {}",
        if interactive {
            "interactive"
        } else {
            "not a terminal (the UI needs one)"
        },
        if truecolor {
            "24-bit colour"
        } else {
            "256 colours"
        }
    );
    println!();
    let manager = TOOLS
        .iter()
        .find_map(|t| t.install_command())
        .map(|c| c.manager);
    println!(
        "{} {}",
        ui.bold("Package manager"),
        manager.unwrap_or("none found (tools can be installed from their websites)")
    );
    println!("{} {}", ui.bold("Config"), show(&config_path()));
    if missing > 0 {
        println!();
        println!(
            "{}",
            ui.dim(
                "Missing tools are optional. tfg offers to install one when a conversion needs it."
            )
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// A conversion needs `tools`, which aren't installed. Offer to install them; returns
/// whether all of them are present afterwards.
pub fn offer_install(
    ui: Ui,
    tools: &[&'static Tool],
    why: &str,
    answer: Answer,
) -> anyhow::Result<bool> {
    for tool in tools {
        if !offer_one(ui, tool, why, answer)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn offer_one(ui: Ui, tool: &'static Tool, why: &str, answer: Answer) -> anyhow::Result<bool> {
    let cmd = tool.install_command();
    eprintln!(
        "{} {why} needs {}, which isn't installed.",
        ui.yellow("!"),
        ui.bold(tool.name)
    );
    let Some(cmd) = cmd else {
        eprintln!("  Install it from {} and run this again.", tool.homepage);
        return Ok(false);
    };
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let yes = match answer {
        Answer::Yes => true,
        Answer::No => false,
        Answer::Ask if !interactive || ui.json => false,
        Answer::Ask => {
            if cmd.needs_sudo() {
                eprintln!("  This uses sudo, so it may ask for your password.");
            }
            ask(&format!(
                "  Install it now with `{}`? [y/N] ",
                ui.accent(&cmd.to_string())
            ))?
        }
    };
    if !yes {
        eprintln!(
            "  To install it yourself, run:\n\n    {}\n",
            ui.accent(&cmd.to_string())
        );
        return Ok(false);
    }
    eprintln!("{} running {}", ui.dim("→"), cmd);
    let ok = cmd
        .run()
        .map_err(|e| anyhow::anyhow!("couldn't run `{cmd}`: {e}"))?;
    if !ok {
        anyhow::bail!(
            "`{cmd}` failed; install {} yourself and try again",
            tool.name
        );
    }
    if tool.find().is_none() {
        anyhow::bail!(
            "{} was installed but tfg can't find it yet; open a new terminal (so PATH updates) and try again",
            tool.name
        );
    }
    eprintln!("{} {} installed", ui.green("✓"), tool.name);
    Ok(true)
}

/// A speed-up (like 7-Zip for .7z) would help but isn't installed. Offer to install it;
/// tfg works without it, so declining (or failing to install) never stops the work.
/// Returns a line to print once the work is done when the speed-up wasn't installed.
pub fn offer_speedup(ctx: &mut Context, tool: &'static Tool, what: &str) -> Option<String> {
    if !ctx.config.tools.auto_detect || tool.find().is_some() {
        return None;
    }
    let ui = ctx.ui;
    let cmd = tool.install_command();
    let later = match &cmd {
        Some(c) => format!("{what} is faster with {}: install it with `{c}`", tool.name),
        None => format!("{what} is faster with {}: {}", tool.name, tool.homepage),
    };
    let cmd = cmd?;
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let yes = match ctx.answer {
        Answer::Yes => true,
        Answer::No => false,
        Answer::Ask if !interactive || ui.json => false,
        Answer::Ask => {
            eprintln!(
                "{} {what} is faster with {}, which isn't installed (tfg can do it without).",
                ui.yellow("!"),
                ui.bold(tool.name)
            );
            if cmd.needs_sudo() {
                eprintln!("  This uses sudo, so it may ask for your password.");
            }
            ask(&format!(
                "  Install it now with `{}`? [y/N] ",
                ui.accent(&cmd.to_string())
            ))
            .unwrap_or(false)
        }
    };
    if !yes {
        return Some(later);
    }
    eprintln!("{} running {}", ui.dim("→"), cmd);
    match cmd.run() {
        Ok(true) if tool.find().is_some() => {
            eprintln!("{} {} installed", ui.green("✓"), tool.name);
            ctx.engine = tfg_formats::engine();
            None
        }
        Ok(true) => {
            ui.warn(&format!(
                "{} was installed but tfg can't find it yet (open a new terminal); continuing without it",
                tool.name
            ));
            None
        }
        _ => {
            ui.warn(&format!("`{cmd}` failed; continuing without {}", tool.name));
            Some(later)
        }
    }
}

fn ask(prompt: &str) -> anyhow::Result<bool> {
    eprint!("{prompt}");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}
