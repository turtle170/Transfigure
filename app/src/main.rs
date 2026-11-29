//! The Transfigure window: drop files, pick what they should become, done.
//!
//! The planning and conversion are the same code the terminal UI uses, so the app can
//! do exactly what `tfg` can.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::Command;

use rayon::prelude::*;
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tfg_core::Options;
use tfg_formats::external::tools::TOOLS;
use tfg_tui::plan::{self, Kind, Spec, Target};

#[derive(Serialize)]
struct TargetInfo {
    id: &'static str,
    label: String,
    ext: &'static str,
    group: &'static str,
    lossy: bool,
    /// "needs FFmpeg" for targets that need a tool first.
    needs: Option<String>,
    needs_ids: Vec<&'static str>,
    notes: Vec<String>,
}

#[derive(Serialize)]
struct FileInfo {
    path: String,
    name: String,
    size: u64,
    is_dir: bool,
    format: Option<&'static str>,
    format_id: Option<&'static str>,
    targets: Vec<TargetInfo>,
    error: Option<String>,
}

fn target_info(t: &Target) -> TargetInfo {
    TargetInfo {
        id: t.format.id,
        label: t.label(),
        ext: t.format.extensions.first().copied().unwrap_or(t.format.id),
        group: t.group(),
        lossy: t.is_lossy() || (t.format.lossy && matches!(t.kind, Kind::Needs(_))),
        needs: t.needs_text(),
        needs_ids: t.needs().iter().map(|x| x.id).collect(),
        notes: t.notes(),
    }
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// What each file is, and what it can become.
#[tauri::command]
async fn inspect(paths: Vec<String>) -> Vec<FileInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let engine = tfg_formats::engine();
        paths
            .par_iter()
            .map(|p| {
                let path = PathBuf::from(p);
                let meta = std::fs::metadata(&path);
                let (size, is_dir) = meta
                    .as_ref()
                    .map(|m| (m.len(), m.is_dir()))
                    .unwrap_or((0, false));
                match plan::plan(&engine, &path) {
                    Ok(pl) => FileInfo {
                        path: p.clone(),
                        name: name_of(&path),
                        size,
                        is_dir,
                        format: pl.from.map(|f| f.name),
                        format_id: pl.from.map(|f| f.id),
                        targets: pl.targets.iter().map(target_info).collect(),
                        error: None,
                    },
                    Err(e) => FileInfo {
                        path: p.clone(),
                        name: name_of(&path),
                        size,
                        is_dir,
                        format: None,
                        format_id: None,
                        targets: Vec::new(),
                        error: Some(e.to_string()),
                    },
                }
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[derive(Serialize, Clone)]
struct Progress {
    index: usize,
    state: &'static str,
    output: Option<String>,
    error: Option<String>,
}

/// Convert every file to `target`, next to the original. Progress arrives as
/// `progress` events; the results are returned too.
#[tauri::command]
async fn convert(
    app: AppHandle,
    paths: Vec<String>,
    target: String,
    quality: String,
) -> Vec<Progress> {
    tauri::async_runtime::spawn_blocking(move || {
        let engine = tfg_formats::engine();
        let opts = Options {
            quality: quality.parse().unwrap_or_default(),
        };
        paths
            .par_iter()
            .enumerate()
            .map(|(index, p)| {
                let _ = app.emit(
                    "progress",
                    Progress {
                        index,
                        state: "running",
                        output: None,
                        error: None,
                    },
                );
                let result = convert_one(&engine, Path::new(p), &target, opts.clone());
                let done = match result {
                    Ok(out) => Progress {
                        index,
                        state: "done",
                        output: Some(out.display().to_string()),
                        error: None,
                    },
                    Err(e) => Progress {
                        index,
                        state: "failed",
                        output: None,
                        error: Some(e),
                    },
                };
                let _ = app.emit("progress", done.clone());
                done
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

fn convert_one(
    engine: &tfg_core::Engine,
    input: &Path,
    target: &str,
    opts: Options,
) -> Result<PathBuf, String> {
    let pl = plan::plan(engine, input).map_err(|e| e.to_string())?;
    let t = pl
        .targets
        .iter()
        .find(|t| t.format.id == target && !matches!(t.kind, Kind::Needs(_)))
        .ok_or_else(|| "this file can't become that format".to_string())?;
    let spec = Spec {
        input: input.to_path_buf(),
        from: pl.from,
        target: t.clone(),
        output: plan::output_for(&pl, t, None),
        opts,
        overwrite: false,
    };
    plan::run(engine, &spec, &|_, _| {}).map_err(|e| e.to_string())
}

/// Show a file in Finder / Explorer / the file manager.
#[tauri::command]
fn reveal(path: String) {
    let p = PathBuf::from(&path);
    let _ = if cfg!(target_os = "macos") {
        Command::new("open").arg("-R").arg(&p).spawn()
    } else if cfg!(windows) {
        Command::new("explorer")
            .arg(format!("/select,{}", p.display()))
            .spawn()
    } else {
        Command::new("xdg-open")
            .arg(p.parent().unwrap_or(Path::new(".")))
            .spawn()
    };
}

fn open_url(url: &str) {
    let _ = if cfg!(target_os = "macos") {
        Command::new("open").arg(url).spawn()
    } else if cfg!(windows) {
        Command::new("explorer").arg(url).spawn()
    } else {
        Command::new("xdg-open").arg(url).spawn()
    };
}

/// Get a tool (FFmpeg, LibreOffice …): with the package manager when there is one that
/// doesn't need a password, otherwise by opening its download page.
#[tauri::command]
async fn get_tool(id: String) -> &'static str {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(tool) = TOOLS.iter().find(|t| t.id == id) else {
            return "unknown";
        };
        if tool.find().is_some() {
            return "installed";
        }
        match tool.install_command() {
            Some(cmd) if !cmd.needs_sudo() => match cmd.run() {
                Ok(true) if tool.find().is_some() => "installed",
                _ => {
                    open_url(tool.homepage);
                    "opened"
                }
            },
            _ => {
                open_url(tool.homepage);
                "opened"
            }
        }
    })
    .await
    .unwrap_or("failed")
}

#[tauri::command]
fn platform() -> &'static str {
    std::env::consts::OS
}

#[tauri::command]
fn open_link(url: String) {
    if url.starts_with("https://") {
        open_url(&url);
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            inspect, convert, reveal, get_tool, platform, open_link
        ])
        .run(tauri::generate_context!())
        .expect("error while running Transfigure");
}
