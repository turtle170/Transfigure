//! App state and the update function: `Msg` in, state changes and `Effect`s out.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tfg_core::config::Config;
use tfg_core::{Engine, Format, Options, Quality};

use crate::files::{self, Entry};
use crate::input::Input;
use crate::plan::{self, Kind, Plan, Spec};

/// Ticks per second (the event loop wakes this often to animate spinners).
pub const TICKS_PER_SEC: u64 = 10;
const STATUS_TICKS: u64 = 5 * TICKS_PER_SEC;
pub const POPUP_ROWS: usize = 8;

/// Everything the app reacts to.
#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    Paste(String),
    Tick,
    Job(JobEvent),
}

/// Progress reported by worker threads.
#[derive(Debug, Clone)]
pub enum JobEvent {
    Step {
        id: u64,
        step: usize,
        total: usize,
    },
    Done {
        id: u64,
        output: PathBuf,
        bytes: u64,
    },
    Failed {
        id: u64,
        error: String,
    },
}

/// Side effects the runtime performs for the app.
#[derive(Debug)]
pub enum Effect {
    Run(u64, Box<Spec>),
    SaveConfig,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct Status {
    pub text: String,
    pub level: Level,
    pub until: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Prompt,
    Queue,
}

/// The convert screen: an input and the list of targets to pick from.
#[derive(Debug, Clone)]
pub struct ConvertView {
    pub plan: Plan,
    pub filter: String,
    pub sel: usize,
    pub size: u64,
}

impl ConvertView {
    /// Indices into `plan.targets` that match the filter.
    pub fn visible(&self) -> Vec<usize> {
        let f = self.filter.to_ascii_lowercase();
        self.plan
            .targets
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                f.is_empty()
                    || t.format.id.contains(&f)
                    || t.format.name.to_ascii_lowercase().contains(&f)
                    || t.format.extensions.iter().any(|e| e.contains(&f))
                    || t.group().to_ascii_lowercase().starts_with(&f)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn selected(&self) -> Option<&plan::Target> {
        self.visible().get(self.sel).map(|&i| &self.plan.targets[i])
    }
}

#[derive(Debug, Clone)]
pub enum Screen {
    Home,
    Convert(Box<ConvertView>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Queued,
    Running { step: usize, total: usize },
    Done { output: PathBuf, bytes: u64 },
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct JobRow {
    pub id: u64,
    pub spec: Spec,
    pub in_bytes: u64,
    pub state: JobState,
    pub started: u64,
    pub elapsed: Option<Duration>,
}

impl JobRow {
    pub fn is_active(&self) -> bool {
        matches!(self.state, JobState::Queued | JobState::Running { .. })
    }
}

/// Settings editable in the settings modal, in display order.
pub const SETTINGS: &[(&str, &str)] = &[
    ("quality", "Quality preset"),
    ("jobs", "Parallel jobs (0 = one per CPU)"),
    ("output.overwrite", "Overwrite existing files"),
    ("output.dir", "Output folder (empty = next to input)"),
    ("output.compress_format", "Default compression format"),
    ("metadata.keep", "Keep metadata"),
    ("metadata.strip_gps", "Strip GPS location"),
    ("tools.auto_detect", "Detect external tools"),
];

const QUALITIES: &[&str] = &["low", "balanced", "high", "lossless"];
const COMPRESS_CHOICES: &[&str] = &["zip", "7z", "tar.gz", "tar.zst", "tar.xz"];

#[derive(Debug, Clone)]
pub enum Modal {
    Palette { input: Input, sel: usize },
    Settings { sel: usize, edit: Option<Input> },
    Help,
    Formats { scroll: usize },
}

/// A command reachable from the palette and as a `/slash` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    pub name: &'static str,
    pub args: &'static str,
    pub title: &'static str,
    pub id: Cmd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Open,
    Search,
    Compress,
    Extract,
    Quality,
    Cd,
    Settings,
    Formats,
    Clear,
    Help,
    Quit,
}

pub const COMMANDS: &[Command] = &[
    Command {
        name: "open",
        args: "<path>",
        title: "Open a file or folder to convert",
        id: Cmd::Open,
    },
    Command {
        name: "find",
        args: "",
        title: "Search for a file (@)",
        id: Cmd::Search,
    },
    Command {
        name: "compress",
        args: "<path> [format]",
        title: "Compress a file or folder",
        id: Cmd::Compress,
    },
    Command {
        name: "extract",
        args: "<path>",
        title: "Extract an archive",
        id: Cmd::Extract,
    },
    Command {
        name: "quality",
        args: "<low|balanced|high|lossless>",
        title: "Set quality for this session",
        id: Cmd::Quality,
    },
    Command {
        name: "cd",
        args: "<folder>",
        title: "Change the working folder",
        id: Cmd::Cd,
    },
    Command {
        name: "settings",
        args: "",
        title: "Settings",
        id: Cmd::Settings,
    },
    Command {
        name: "formats",
        args: "",
        title: "Supported formats",
        id: Cmd::Formats,
    },
    Command {
        name: "clear",
        args: "",
        title: "Clear finished jobs",
        id: Cmd::Clear,
    },
    Command {
        name: "help",
        args: "",
        title: "Keys and commands",
        id: Cmd::Help,
    },
    Command {
        name: "quit",
        args: "",
        title: "Quit",
        id: Cmd::Quit,
    },
];

/// Suggestions shown under the prompt.
#[derive(Debug, Clone, PartialEq)]
pub enum Popup {
    Commands(Vec<Command>),
    Files {
        start: usize,
        end: usize,
        hits: Vec<Entry>,
    },
}

impl Popup {
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        match self {
            Popup::Commands(c) => c.len(),
            Popup::Files { hits, .. } => hits.len(),
        }
    }
}

pub struct App {
    pub cwd: PathBuf,
    pub engine: Arc<Engine>,
    pub config: Config,
    pub config_path: PathBuf,
    pub quality: Quality,
    pub prompt: Input,
    pub popup_sel: usize,
    pub popup_closed: bool,
    pub screen: Screen,
    pub modal: Option<Modal>,
    pub jobs: Vec<JobRow>,
    pub queue_sel: usize,
    pub focus: Focus,
    pub status: Option<Status>,
    pub index: Option<Vec<Entry>>,
    pub tick: u64,
    pub quit_armed: bool,
    /// Draw with 24-bit colour; otherwise colours are mapped to the 256-colour palette.
    pub truecolor: bool,
    next_id: u64,
}

impl App {
    pub fn new(cwd: PathBuf, engine: Arc<Engine>, config: Config, config_path: PathBuf) -> Self {
        Self {
            cwd,
            engine,
            quality: config.quality,
            config,
            config_path,
            prompt: Input::default(),
            popup_sel: 0,
            popup_closed: false,
            screen: Screen::Home,
            modal: None,
            jobs: Vec::new(),
            queue_sel: 0,
            focus: Focus::Prompt,
            status: None,
            index: None,
            tick: 0,
            quit_armed: false,
            truecolor: true,
            next_id: 1,
        }
    }

    pub fn active_jobs(&self) -> usize {
        self.jobs.iter().filter(|j| j.is_active()).count()
    }

    pub fn say(&mut self, level: Level, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            level,
            until: self.tick + STATUS_TICKS,
        });
    }

    fn out_dir(&self) -> Option<PathBuf> {
        let d = &self.config.output.dir;
        (!d.is_empty()).then(|| files::resolve(d, &self.cwd))
    }

    /// The `@` file index, built on first use.
    fn entries(&mut self) -> &[Entry] {
        if self.index.is_none() {
            self.index = Some(files::index(&self.cwd));
        }
        self.index.as_deref().unwrap_or_default()
    }

    /// What to suggest under the prompt right now.
    pub fn popup(&mut self) -> Option<Popup> {
        if self.popup_closed || self.modal.is_some() || self.focus != Focus::Prompt {
            return None;
        }
        if !matches!(self.screen, Screen::Home) {
            return None;
        }
        let text = self.prompt.text().to_string();
        if let Some(rest) = text.strip_prefix('/')
            && !rest.contains(' ')
        {
            let hits: Vec<Command> = COMMANDS
                .iter()
                .filter(|c| c.name.starts_with(rest))
                .copied()
                .collect();
            return (!hits.is_empty()).then_some(Popup::Commands(hits));
        }
        let (start, end, token) = self.prompt.current_token();
        let query = token.strip_prefix('@')?.to_string();
        let hits: Vec<Entry> = files::search(self.entries(), &query, POPUP_ROWS * 4)
            .into_iter()
            .cloned()
            .collect();
        Some(Popup::Files { start, end, hits })
    }

    pub fn update(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Tick => {
                self.tick += 1;
                if self.status.as_ref().is_some_and(|s| self.tick >= s.until) {
                    self.status = None;
                }
                vec![]
            }
            Msg::Job(e) => {
                self.on_job(e);
                vec![]
            }
            Msg::Paste(s) => {
                self.on_paste(&s);
                vec![]
            }
            Msg::Key(k) if k.kind == KeyEventKind::Release => vec![],
            Msg::Key(k) => self.on_key(k),
        }
    }

    fn on_paste(&mut self, s: &str) {
        let s = s.trim_end_matches(['\n', '\r']);
        match &mut self.modal {
            Some(Modal::Palette { input, .. }) => input.insert_str(s),
            Some(Modal::Settings {
                edit: Some(input), ..
            }) => input.insert_str(s),
            Some(_) => {}
            None => match &mut self.screen {
                Screen::Convert(v) => {
                    v.filter.push_str(s);
                    v.sel = 0;
                }
                Screen::Home => {
                    self.focus = Focus::Prompt;
                    self.prompt.insert_str(s);
                    self.popup_closed = false;
                }
            },
        }
    }

    fn on_job(&mut self, e: JobEvent) {
        let tick = self.tick;
        let id = match &e {
            JobEvent::Step { id, .. } | JobEvent::Done { id, .. } | JobEvent::Failed { id, .. } => {
                *id
            }
        };
        let Some(row) = self.jobs.iter_mut().find(|j| j.id == id) else {
            return;
        };
        let elapsed = Duration::from_millis((tick - row.started) * 1000 / TICKS_PER_SEC);
        match e {
            JobEvent::Step { step, total, .. } => row.state = JobState::Running { step, total },
            JobEvent::Done { output, bytes, .. } => {
                row.state = JobState::Done { output, bytes };
                row.elapsed = Some(elapsed);
            }
            JobEvent::Failed { error, .. } => {
                row.state = JobState::Failed(error);
                row.elapsed = Some(elapsed);
            }
        }
        if self.active_jobs() == 0 {
            self.quit_armed = false;
            let failed = self
                .jobs
                .iter()
                .filter(|j| matches!(j.state, JobState::Failed(_)))
                .count();
            if failed > 0 {
                self.say(
                    Level::Error,
                    format!("{failed} job(s) failed; Tab to the queue for details"),
                );
            } else {
                self.say(Level::Success, "all done");
            }
        }
    }

    fn on_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        // Global keys.
        if ctrl && k.code == KeyCode::Char('c') {
            return self.on_ctrl_c();
        }
        if ctrl && k.code == KeyCode::Char('p') {
            self.modal = Some(Modal::Palette {
                input: Input::default(),
                sel: 0,
            });
            return vec![];
        }
        if ctrl && k.code == KeyCode::Char('d') && self.prompt.is_empty() {
            return self.quit();
        }
        if self.modal.is_some() {
            return self.on_modal_key(k);
        }
        if k.code == KeyCode::Tab
            && !self.jobs.is_empty()
            && self.popup().is_none()
            && (matches!(self.screen, Screen::Home) || self.focus == Focus::Queue)
        {
            self.focus = match self.focus {
                Focus::Prompt => Focus::Queue,
                Focus::Queue => Focus::Prompt,
            };
            self.queue_sel = self.queue_sel.min(self.jobs.len().saturating_sub(1));
            return vec![];
        }
        if self.focus == Focus::Queue {
            return self.on_queue_key(k);
        }
        match self.screen {
            Screen::Home => self.on_prompt_key(k),
            Screen::Convert(_) => self.on_convert_key(k),
        }
    }

    fn on_ctrl_c(&mut self) -> Vec<Effect> {
        if self.modal.take().is_some() {
            return vec![];
        }
        if !self.prompt.is_empty() && matches!(self.screen, Screen::Home) {
            self.prompt.clear();
            return vec![];
        }
        if self.active_jobs() > 0 && !self.quit_armed {
            self.quit_armed = true;
            self.say(
                Level::Warn,
                format!(
                    "{} job(s) still running; press Ctrl+C again to stop them and quit",
                    self.active_jobs()
                ),
            );
            return vec![];
        }
        self.quit()
    }

    fn quit(&mut self) -> Vec<Effect> {
        vec![Effect::Quit]
    }

    // ---- Home / prompt ------------------------------------------------------------------

    fn on_prompt_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let popup = self.popup();
        if let Some(p) = &popup {
            self.popup_sel = self.popup_sel.min(p.len().saturating_sub(1));
            match k.code {
                KeyCode::Up => {
                    self.popup_sel = self.popup_sel.checked_sub(1).unwrap_or(p.len() - 1);
                    return vec![];
                }
                KeyCode::Down => {
                    self.popup_sel = (self.popup_sel + 1) % p.len().max(1);
                    return vec![];
                }
                KeyCode::Esc => {
                    self.popup_closed = true;
                    return vec![];
                }
                KeyCode::Tab | KeyCode::Enter => {
                    let enter = k.code == KeyCode::Enter;
                    match p.clone() {
                        Popup::Commands(cmds) => {
                            let c = cmds[self.popup_sel];
                            if c.args.is_empty() && enter {
                                self.prompt.clear();
                                return self.run_command(c.id, "");
                            }
                            self.prompt.set(&format!("/{} ", c.name));
                            self.popup_sel = 0;
                            return vec![];
                        }
                        Popup::Files { start, end, hits } => {
                            if let Some(e) = hits.get(self.popup_sel) {
                                let mut rel = e.rel.clone();
                                if e.is_dir && !enter {
                                    rel.push('/');
                                }
                                // Keep `@` while browsing into a folder with Tab.
                                let with = if e.is_dir && !enter {
                                    format!("@{rel}")
                                } else {
                                    rel
                                };
                                self.prompt.replace_range(start, end, &with);
                                self.popup_sel = 0;
                                if !enter {
                                    return vec![];
                                }
                            } else if !enter {
                                return vec![];
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        match k.code {
            KeyCode::Enter => return self.submit(),
            KeyCode::Esc => {
                self.prompt.clear();
            }
            KeyCode::Char('w') if ctrl => self.prompt.delete_word(),
            KeyCode::Char('u') if ctrl => self.prompt.clear(),
            KeyCode::Char('a') if ctrl => self.prompt.home(),
            KeyCode::Char('e') if ctrl => self.prompt.end(),
            KeyCode::Char('?') if self.prompt.is_empty() => self.modal = Some(Modal::Help),
            KeyCode::Char(c) if !ctrl => self.prompt.insert(c),
            KeyCode::Backspace => self.prompt.backspace(),
            KeyCode::Delete => self.prompt.delete(),
            KeyCode::Left => self.prompt.left(),
            KeyCode::Right => self.prompt.right(),
            KeyCode::Home => self.prompt.home(),
            KeyCode::End => self.prompt.end(),
            _ => return vec![],
        }
        self.popup_closed = false;
        self.popup_sel = 0;
        vec![]
    }

    fn submit(&mut self) -> Vec<Effect> {
        let text = self.prompt.text().trim().to_string();
        if text.is_empty() {
            return vec![];
        }
        if let Some(rest) = text.strip_prefix('/') {
            let (name, args) = rest.split_once(' ').unwrap_or((rest, ""));
            let Some(c) = COMMANDS.iter().find(|c| c.name == name) else {
                self.say(
                    Level::Error,
                    format!("unknown command /{name}; type / to see them"),
                );
                return vec![];
            };
            self.prompt.clear();
            return self.run_command(c.id, args.trim());
        }
        self.prompt.clear();
        self.open_or_quick(&text)
    }

    /// `photo.png` opens the convert screen; `photo.png webp` (or `… to webp`) queues it.
    fn open_or_quick(&mut self, text: &str) -> Vec<Effect> {
        let whole = files::resolve(text, &self.cwd);
        if whole.exists() {
            self.open(&whole);
            return vec![];
        }
        if let Some((path, fmt)) = text.rsplit_once(char::is_whitespace) {
            let path = path.trim();
            let path = path
                .strip_suffix(" to")
                .or_else(|| path.strip_suffix(" →"))
                .or_else(|| path.strip_suffix(" ->"))
                .unwrap_or(path)
                .trim();
            let p = files::resolve(path, &self.cwd);
            if p.exists() {
                let Some(f) = Format::lookup(fmt) else {
                    self.say(
                        Level::Error,
                        format!("unknown format `{fmt}` (see /formats)"),
                    );
                    return vec![];
                };
                return self.quick(&p, f);
            }
        }
        self.say(Level::Error, format!("{text}: no such file or folder"));
        vec![]
    }

    /// Queue `path` → `to` without showing the convert screen.
    fn quick(&mut self, path: &Path, to: &'static Format) -> Vec<Effect> {
        match plan::plan(&self.engine, path) {
            Ok(p) => match p.targets.iter().position(|t| t.format.id == to.id) {
                Some(i) => {
                    let t = p.targets[i].clone();
                    self.enqueue(&p, &t)
                }
                None => {
                    let from = p.from.map(|f| f.name).unwrap_or("this file");
                    self.say(Level::Error, format!("can't turn {from} into {}", to.name));
                    vec![]
                }
            },
            Err(e) => {
                self.say(
                    Level::Error,
                    format!("{}: {e}", files::display(path, &self.cwd)),
                );
                vec![]
            }
        }
    }

    pub fn open(&mut self, path: &Path) {
        match plan::plan(&self.engine, path) {
            Ok(p) if p.targets.is_empty() => {
                let name = p.from.map(|f| f.name).unwrap_or("this file");
                self.say(Level::Warn, format!("nothing to convert {name} into yet"));
            }
            Ok(p) => {
                let size = tfg_core::job::size_on_disk(path);
                self.screen = Screen::Convert(Box::new(ConvertView {
                    plan: p,
                    filter: String::new(),
                    sel: 0,
                    size,
                }));
                self.focus = Focus::Prompt;
            }
            Err(e) => self.say(
                Level::Error,
                format!("{}: {e}", files::display(path, &self.cwd)),
            ),
        }
    }

    fn run_command(&mut self, id: Cmd, args: &str) -> Vec<Effect> {
        match id {
            Cmd::Open if args.is_empty() => {
                self.screen = Screen::Home;
                self.focus = Focus::Prompt;
            }
            Cmd::Open => return self.open_or_quick(args),
            Cmd::Search => {
                self.screen = Screen::Home;
                self.focus = Focus::Prompt;
                self.prompt.set("@");
                self.popup_closed = false;
            }
            Cmd::Compress | Cmd::Extract if args.is_empty() => {
                self.prompt.set(&format!(
                    "/{} ",
                    if id == Cmd::Compress {
                        "compress"
                    } else {
                        "extract"
                    }
                ));
                self.screen = Screen::Home;
                self.focus = Focus::Prompt;
            }
            Cmd::Compress => {
                let (path, fmt) = match args.rsplit_once(char::is_whitespace) {
                    Some((p, f))
                        if Format::lookup(f).is_some()
                            && !files::resolve(args, &self.cwd).exists() =>
                    {
                        (p.trim().to_string(), f.to_string())
                    }
                    _ => (args.to_string(), self.config.output.compress_format.clone()),
                };
                let p = files::resolve(&path, &self.cwd);
                let Some(requested) = Format::lookup(&fmt) else {
                    self.say(Level::Error, format!("unknown format `{fmt}`"));
                    return vec![];
                };
                let fmt = tfg_formats::archive::compress_format(requested, p.is_dir())
                    .map(|(f, _)| f)
                    .unwrap_or(requested);
                return self.quick(&p, fmt);
            }
            Cmd::Extract => {
                let p = files::resolve(args, &self.cwd);
                return match plan::plan(&self.engine, &p) {
                    Ok(pl) => match pl
                        .targets
                        .iter()
                        .find(|t| t.format.is_directory() || matches!(t.kind, Kind::Extract))
                        .cloned()
                    {
                        Some(t) => self.enqueue(&pl, &t),
                        None => {
                            self.say(Level::Error, format!("{args} isn't an archive"));
                            vec![]
                        }
                    },
                    Err(e) => {
                        self.say(Level::Error, format!("{args}: {e}"));
                        vec![]
                    }
                };
            }
            Cmd::Quality => match args.parse::<Quality>() {
                Ok(q) => {
                    self.quality = q;
                    self.say(Level::Info, format!("quality set to {q} for this session"));
                }
                Err(e) => self.say(Level::Error, e),
            },
            Cmd::Cd => {
                let p = files::resolve(if args.is_empty() { "~" } else { args }, &self.cwd);
                if p.is_dir() {
                    self.cwd = p.canonicalize().unwrap_or(p);
                    self.index = None;
                    self.say(Level::Info, format!("now in {}", self.cwd.display()));
                } else {
                    self.say(Level::Error, format!("{args}: not a folder"));
                }
            }
            Cmd::Settings => {
                self.modal = Some(Modal::Settings { sel: 0, edit: None });
            }
            Cmd::Formats => self.modal = Some(Modal::Formats { scroll: 0 }),
            Cmd::Clear => {
                let before = self.jobs.len();
                self.jobs.retain(JobRow::is_active);
                self.queue_sel = 0;
                if self.jobs.is_empty() {
                    self.focus = Focus::Prompt;
                }
                self.say(
                    Level::Info,
                    format!("cleared {} job(s)", before - self.jobs.len()),
                );
            }
            Cmd::Help => self.modal = Some(Modal::Help),
            Cmd::Quit => return self.on_ctrl_c_quit(),
        }
        vec![]
    }

    fn on_ctrl_c_quit(&mut self) -> Vec<Effect> {
        if self.active_jobs() > 0 && !self.quit_armed {
            self.quit_armed = true;
            self.say(
                Level::Warn,
                "jobs still running; /quit again (or Ctrl+C) to stop them",
            );
            return vec![];
        }
        self.quit()
    }

    // ---- Convert screen -----------------------------------------------------------------

    fn on_convert_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        let Screen::Convert(v) = &mut self.screen else {
            return vec![];
        };
        let n = v.visible().len();
        match k.code {
            KeyCode::Esc if !v.filter.is_empty() => {
                v.filter.clear();
                v.sel = 0;
            }
            KeyCode::Esc => {
                self.screen = Screen::Home;
            }
            KeyCode::Up => v.sel = v.sel.checked_sub(1).unwrap_or(n.saturating_sub(1)),
            KeyCode::Down => v.sel = if n == 0 { 0 } else { (v.sel + 1) % n },
            KeyCode::PageUp => v.sel = v.sel.saturating_sub(8),
            KeyCode::PageDown => v.sel = (v.sel + 8).min(n.saturating_sub(1)),
            KeyCode::Home => v.sel = 0,
            KeyCode::End => v.sel = n.saturating_sub(1),
            KeyCode::BackTab => {
                self.quality = cycle_quality(self.quality);
                let q = self.quality;
                self.say(Level::Info, format!("quality: {q}"));
            }
            KeyCode::Tab if self.jobs.is_empty() => {
                self.quality = cycle_quality(self.quality);
                let q = self.quality;
                self.say(Level::Info, format!("quality: {q}"));
            }
            KeyCode::Tab => self.focus = Focus::Queue,
            KeyCode::Backspace => {
                v.filter.pop();
                v.sel = 0;
            }
            // `/` and `@` jump back to the prompt, like on the home screen.
            KeyCode::Char(c @ ('/' | '@')) if v.filter.is_empty() => {
                self.screen = Screen::Home;
                self.prompt.set(&c.to_string());
                self.popup_closed = false;
                self.popup_sel = 0;
            }
            KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                v.filter.push(c);
                v.sel = 0;
            }
            KeyCode::Enter => {
                let Some(t) = v.selected().cloned() else {
                    return vec![];
                };
                // Clear the filter so the next pick starts from the full list.
                v.filter.clear();
                v.sel = 0;
                let plan = v.plan.clone();
                return self.enqueue(&plan, &t);
            }
            _ => {}
        }
        vec![]
    }

    fn enqueue(&mut self, plan: &Plan, target: &plan::Target) -> Vec<Effect> {
        if let Some(t) = target.needs().first() {
            let how = t
                .install_command()
                .map(|c| c.to_string())
                .unwrap_or_else(|| t.homepage.to_string());
            self.say(
                Level::Warn,
                format!(
                    "{} {} · install: {how}",
                    target.label(),
                    target.needs_text().unwrap_or_default()
                ),
            );
            return vec![];
        }
        let out_dir = self.out_dir();
        let spec = Spec {
            input: plan.input.clone(),
            from: plan.from,
            target: target.clone(),
            output: plan::output_for(plan, target, out_dir.as_deref()),
            opts: Options {
                quality: self.quality,
            },
            overwrite: self.config.output.overwrite,
        };
        let id = self.next_id;
        self.next_id += 1;
        let name = files::display(&spec.output, &self.cwd);
        let notes = target.notes();
        self.jobs.push(JobRow {
            id,
            in_bytes: tfg_core::job::size_on_disk(&spec.input),
            spec: spec.clone(),
            state: JobState::Queued,
            started: self.tick,
            elapsed: None,
        });
        if notes.is_empty() {
            self.say(Level::Info, format!("queued → {name}"));
        } else {
            self.say(
                Level::Warn,
                format!("queued → {name} ({})", notes.join("; ")),
            );
        }
        vec![Effect::Run(id, Box::new(spec))]
    }

    // ---- Queue --------------------------------------------------------------------------

    fn on_queue_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        let n = self.jobs.len();
        if n == 0 {
            self.focus = Focus::Prompt;
            return vec![];
        }
        match k.code {
            KeyCode::Esc => self.focus = Focus::Prompt,
            KeyCode::Up | KeyCode::Char('k') => {
                self.queue_sel = self.queue_sel.checked_sub(1).unwrap_or(n - 1)
            }
            KeyCode::Down | KeyCode::Char('j') => self.queue_sel = (self.queue_sel + 1) % n,
            KeyCode::Char('c') => return self.run_command(Cmd::Clear, ""),
            KeyCode::Char('d') | KeyCode::Delete | KeyCode::Backspace => {
                if !self.jobs[self.queue_sel].is_active() {
                    self.jobs.remove(self.queue_sel);
                    self.queue_sel = self.queue_sel.min(self.jobs.len().saturating_sub(1));
                    if self.jobs.is_empty() {
                        self.focus = Focus::Prompt;
                    }
                }
            }
            KeyCode::Char('r') => {
                if matches!(self.jobs[self.queue_sel].state, JobState::Failed(_)) {
                    let row = &mut self.jobs[self.queue_sel];
                    row.state = JobState::Queued;
                    row.started = self.tick;
                    row.elapsed = None;
                    return vec![Effect::Run(row.id, Box::new(row.spec.clone()))];
                }
            }
            // Open the output to convert it again: chains are one Enter away.
            KeyCode::Enter => {
                if let JobState::Done { output, .. } = &self.jobs[self.queue_sel].state {
                    let o = output.clone();
                    self.open(&o);
                }
            }
            _ => {}
        }
        vec![]
    }

    // ---- Modals -------------------------------------------------------------------------

    /// Palette entries matching the palette filter.
    pub fn palette_hits(query: &str) -> Vec<Command> {
        let mut hits: Vec<(i64, Command)> = COMMANDS
            .iter()
            .filter_map(|c| {
                let hay = format!("{} {}", c.name, c.title);
                files::score(query, &hay).map(|s| (s, *c))
            })
            .collect();
        if !query.is_empty() {
            hits.sort_by_key(|a| std::cmp::Reverse(a.0));
        }
        hits.into_iter().map(|(_, c)| c).collect()
    }

    fn on_modal_key(&mut self, k: KeyEvent) -> Vec<Effect> {
        let Some(modal) = self.modal.as_mut() else {
            return vec![];
        };
        match modal {
            Modal::Help => {
                if matches!(
                    k.code,
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | '?')
                ) {
                    self.modal = None;
                }
            }
            Modal::Formats { scroll } => match k.code {
                KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => *scroll += 1,
                KeyCode::PageUp => *scroll = scroll.saturating_sub(10),
                KeyCode::PageDown => *scroll += 10,
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.modal = None,
                _ => {}
            },
            Modal::Palette { input, sel } => {
                let hits = Self::palette_hits(input.text());
                match k.code {
                    KeyCode::Esc => self.modal = None,
                    KeyCode::Up => {
                        *sel = sel.checked_sub(1).unwrap_or(hits.len().saturating_sub(1))
                    }
                    KeyCode::Down => *sel = (*sel + 1) % hits.len().max(1),
                    KeyCode::Enter => {
                        let chosen = hits.get(*sel).copied();
                        self.modal = None;
                        if let Some(c) = chosen {
                            if c.args.is_empty()
                                || matches!(c.id, Cmd::Open | Cmd::Compress | Cmd::Extract)
                            {
                                return self.run_command(c.id, "");
                            }
                            self.screen = Screen::Home;
                            self.focus = Focus::Prompt;
                            self.prompt.set(&format!("/{} ", c.name));
                        }
                    }
                    KeyCode::Backspace => {
                        input.backspace();
                        *sel = 0;
                    }
                    KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                        input.insert(c);
                        *sel = 0;
                    }
                    _ => {}
                }
            }
            Modal::Settings { sel, edit } => {
                let key = SETTINGS[*sel].0;
                if let Some(input) = edit {
                    match k.code {
                        KeyCode::Esc => *edit = None,
                        KeyCode::Enter => {
                            let value = input.text().to_string();
                            *edit = None;
                            return self.set_setting(key, &value);
                        }
                        KeyCode::Backspace => input.backspace(),
                        KeyCode::Left => input.left(),
                        KeyCode::Right => input.right(),
                        KeyCode::Char(c) => input.insert(c),
                        _ => {}
                    }
                    return vec![];
                }
                match k.code {
                    KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
                    KeyCode::Up | KeyCode::Char('k') => {
                        *sel = sel.checked_sub(1).unwrap_or(SETTINGS.len() - 1)
                    }
                    KeyCode::Down | KeyCode::Char('j') => *sel = (*sel + 1) % SETTINGS.len(),
                    KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right | KeyCode::Left => {
                        let back = k.code == KeyCode::Left;
                        let current = self.config.get(key).unwrap_or_default();
                        let next = match key {
                            "quality" => Some(step(QUALITIES, &current, back)),
                            "output.compress_format" => {
                                Some(step(COMPRESS_CHOICES, &current, back))
                            }
                            _ if current == "true" || current == "false" => {
                                Some(if current == "true" { "false" } else { "true" }.to_string())
                            }
                            _ => None,
                        };
                        match next {
                            Some(v) => return self.set_setting(key, &v),
                            None if k.code == KeyCode::Enter => {
                                if let Some(Modal::Settings { edit, .. }) = &mut self.modal {
                                    *edit = Some(Input::new(&current));
                                }
                            }
                            None => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        vec![]
    }

    fn set_setting(&mut self, key: &str, value: &str) -> Vec<Effect> {
        match self.config.set(key, value) {
            Ok(()) => {
                if key == "quality" {
                    self.quality = self.config.quality;
                }
                self.say(
                    Level::Success,
                    format!("{key} = {}", self.config.get(key).unwrap_or_default()),
                );
                vec![Effect::SaveConfig]
            }
            Err(e) => {
                self.say(Level::Error, e.to_string());
                vec![]
            }
        }
    }
}

fn cycle_quality(q: Quality) -> Quality {
    match q {
        Quality::Low => Quality::Balanced,
        Quality::Balanced => Quality::High,
        Quality::High => Quality::Lossless,
        Quality::Lossless => Quality::Low,
    }
}

/// The next (or previous) choice after `current`, wrapping around.
fn step(choices: &[&str], current: &str, back: bool) -> String {
    let i = choices.iter().position(|c| *c == current).unwrap_or(0);
    let n = choices.len();
    let j = if back { (i + n - 1) % n } else { (i + 1) % n };
    choices[j].to_string()
}
