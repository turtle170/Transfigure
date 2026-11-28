//! Behaviour tests: drive the app with keys, run effects inline, check state and screen.

use std::sync::Arc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tfg_core::config::Config;

use crate::app::{App, Effect, Focus, JobEvent, JobState, Modal, Msg, Popup, Screen};
use crate::{plan, view};

struct Harness {
    app: App,
    dir: tempfile::TempDir,
    saved: usize,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("notes.txt"), "hello ".repeat(200)).unwrap();
        std::fs::write(
            root.join("data.json"),
            r#"{"people":[{"id":1,"name":"Ada"}]}"#,
        )
        .unwrap();
        std::fs::create_dir(root.join("site")).unwrap();
        std::fs::write(root.join("site/index.html"), "<h1>hi</h1>").unwrap();
        let app = App::new(
            root.clone(),
            Arc::new(tfg_formats::builtin_engine()),
            Config::default(),
            root.join(".config/config.toml"),
        );
        Self { app, dir, saved: 0 }
    }

    fn root(&self) -> std::path::PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    /// Send a message and perform its effects synchronously, like the runtime would.
    fn send(&mut self, msg: Msg) -> bool {
        let mut quit = false;
        for e in self.app.update(msg) {
            match e {
                Effect::Quit => quit = true,
                Effect::SaveConfig => {
                    self.app.config.save(&self.app.config_path).unwrap();
                    self.saved += 1;
                }
                Effect::Run(id, spec) => {
                    let engine = Arc::clone(&self.app.engine);
                    let r = plan::run(&engine, &spec, &|_, _| {});
                    let ev = match r {
                        Ok(output) => JobEvent::Done {
                            bytes: tfg_core::job::size_on_disk(&output),
                            id,
                            output,
                        },
                        Err(e) => JobEvent::Failed {
                            id,
                            error: e.to_string(),
                        },
                    };
                    self.app.update(Msg::Job(ev));
                }
            }
        }
        quit
    }

    fn key(&mut self, code: KeyCode) -> bool {
        self.send(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)))
    }

    fn ctrl(&mut self, c: char) -> bool {
        self.send(Msg::Key(KeyEvent::new(
            KeyCode::Char(c),
            KeyModifiers::CONTROL,
        )))
    }

    fn typ(&mut self, s: &str) {
        for c in s.chars() {
            self.key(KeyCode::Char(c));
        }
    }

    fn screen(&mut self, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| view::draw(f, &mut self.app)).unwrap();
        let buf = t.backend().buffer().clone();
        let mut s = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                s.push_str(buf[(x, y)].symbol());
            }
            s.push('\n');
        }
        s
    }
}

#[test]
fn home_screen_renders_logo_prompt_and_hints() {
    let mut h = Harness::new();
    let s = h.screen(100, 30);
    assert!(s.contains("▀█▀"), "logo:\n{s}");
    assert!(s.contains("Point it at a file"));
    assert!(s.contains("@ to search"));
    assert!(s.contains("^P palette"));
    assert!(s.contains(" tfg "));
}

#[test]
fn renders_in_a_tiny_terminal_without_panicking() {
    let mut h = Harness::new();
    for (w, ht) in [(20, 5), (1, 1), (40, 10)] {
        h.screen(w, ht);
    }
    h.typ("notes.txt");
    h.key(KeyCode::Enter);
    h.key(KeyCode::Enter);
    for (w, ht) in [(20, 5), (2, 2), (60, 12)] {
        h.screen(w, ht);
    }
    h.ctrl('p');
    h.screen(10, 4);
}

#[test]
fn at_search_completes_a_file_and_opens_it() {
    let mut h = Harness::new();
    h.typ("@datjs");
    match h.app.popup() {
        Some(Popup::Files { hits, .. }) => assert_eq!(hits[0].rel, "data.json"),
        other => panic!("expected file hits, got {other:?}"),
    }
    let s = h.screen(100, 30);
    assert!(s.contains("data.json"));
    h.key(KeyCode::Enter);
    match &h.app.screen {
        Screen::Convert(v) => assert_eq!(v.plan.from.unwrap().id, "json"),
        _ => panic!("enter on a file hit should open it"),
    }
    let s = h.screen(100, 30);
    assert!(s.contains("turn it into"), "{s}");
    assert!(s.contains("YAML"));
}

#[test]
fn tab_into_a_folder_keeps_searching_inside_it() {
    let mut h = Harness::new();
    h.typ("@site");
    h.key(KeyCode::Tab);
    assert_eq!(h.app.prompt.text(), "@site/");
    match h.app.popup() {
        Some(Popup::Files { hits, .. }) => assert!(hits.iter().any(|e| e.rel == "site/index.html")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn convert_screen_filters_and_converts() {
    let mut h = Harness::new();
    h.typ("data.json");
    h.key(KeyCode::Enter);
    h.typ("yaml");
    let Screen::Convert(v) = &h.app.screen else {
        panic!()
    };
    assert_eq!(v.selected().unwrap().format.id, "yaml");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.jobs.len(), 1);
    match &h.app.jobs[0].state {
        JobState::Done { output, .. } => {
            assert_eq!(output, &h.root().join("data.yaml"));
            let yaml = std::fs::read_to_string(output).unwrap();
            assert!(yaml.contains("Ada"));
        }
        s => panic!("{s:?}"),
    }
    let s = h.screen(100, 30);
    assert!(s.contains("✓") && s.contains("data.yaml"), "{s}");
}

#[test]
fn quick_form_converts_without_the_menu() {
    let mut h = Harness::new();
    h.typ("data.json to toml");
    h.key(KeyCode::Enter);
    assert!(matches!(h.app.screen, Screen::Home));
    assert!(h.root().join("data.toml").exists());
    h.typ("data.json csv");
    h.key(KeyCode::Enter);
    assert!(h.root().join("data.csv").exists());
}

#[test]
fn quick_form_reports_impossible_targets() {
    let mut h = Harness::new();
    h.typ("data.json png");
    h.key(KeyCode::Enter);
    assert!(h.app.jobs.is_empty());
    assert!(h.app.status.as_ref().unwrap().text.contains("can't turn"));
}

#[test]
fn compress_and_extract_commands() {
    let mut h = Harness::new();
    h.typ("/compress site tar.zst");
    h.key(KeyCode::Enter);
    assert!(h.root().join("site.tar.zst").exists(), "{:?}", h.app.status);
    h.typ("/compress notes.txt");
    h.key(KeyCode::Enter);
    assert!(
        h.root().join("notes.zip").exists(),
        "default comes from the config"
    );
    std::fs::remove_dir_all(h.root().join("site")).unwrap();
    h.typ("/extract site.tar.zst");
    h.key(KeyCode::Enter);
    assert!(
        h.root().join("site/index.html").exists(),
        "{:?}",
        h.app.jobs
    );
}

#[test]
fn slash_popup_completes_commands() {
    let mut h = Harness::new();
    h.typ("/se");
    assert!(matches!(h.app.popup(), Some(Popup::Commands(c)) if c[0].name == "settings"));
    h.key(KeyCode::Enter);
    assert!(matches!(h.app.modal, Some(Modal::Settings { .. })));
}

#[test]
fn unknown_slash_command_is_reported() {
    let mut h = Harness::new();
    h.typ("/nope");
    h.key(KeyCode::Esc); // close the (empty) popup state
    h.typ("");
    h.app.prompt.set("/nope");
    h.key(KeyCode::Enter);
    assert!(
        h.app
            .status
            .as_ref()
            .unwrap()
            .text
            .contains("unknown command")
    );
}

#[test]
fn palette_filters_and_runs() {
    let mut h = Harness::new();
    h.ctrl('p');
    h.typ("format");
    let s = h.screen(100, 30);
    assert!(s.contains("Supported formats"), "{s}");
    h.key(KeyCode::Enter);
    assert!(matches!(h.app.modal, Some(Modal::Formats { .. })));
    let s = h.screen(100, 40);
    assert!(
        s.contains("MessagePack") && s.contains("read & write"),
        "{s}"
    );
    h.key(KeyCode::Esc);
    assert!(h.app.modal.is_none());
}

#[test]
fn settings_toggle_cycle_edit_and_save() {
    let mut h = Harness::new();
    h.typ("/settings");
    h.key(KeyCode::Enter);
    // quality: balanced → high
    h.key(KeyCode::Enter);
    assert_eq!(h.app.config.quality.to_string(), "high");
    assert_eq!(h.app.quality.to_string(), "high", "session quality follows");
    // jobs: edit as text, bad value rejected
    h.key(KeyCode::Down);
    h.key(KeyCode::Enter);
    h.key(KeyCode::Backspace);
    h.typ("lots");
    h.key(KeyCode::Enter);
    assert!(h.app.status.as_ref().unwrap().text.contains("whole number"));
    h.key(KeyCode::Enter);
    h.key(KeyCode::Backspace);
    h.typ("3");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.config.jobs, 3);
    // overwrite: toggle
    h.key(KeyCode::Down);
    h.key(KeyCode::Char(' '));
    assert!(h.app.config.output.overwrite);
    let saved = std::fs::read_to_string(&h.app.config_path).unwrap();
    assert!(
        saved.contains("jobs = 3") && saved.contains("overwrite = true"),
        "{saved}"
    );
    assert_eq!(h.saved, 3);
}

#[test]
fn ctrl_c_clears_then_warns_then_quits() {
    let mut h = Harness::new();
    h.typ("abc");
    assert!(!h.ctrl('c'));
    assert!(h.app.prompt.is_empty());
    // A running job makes the first Ctrl+C a warning.
    h.app.jobs.push(fake_running(&h));
    assert!(!h.ctrl('c'));
    assert!(h.app.quit_armed);
    assert!(h.ctrl('c'));
}

#[test]
fn queue_focus_retry_and_reopen() {
    let mut h = Harness::new();
    h.typ("data.json yaml");
    h.key(KeyCode::Enter);
    h.key(KeyCode::Tab);
    assert_eq!(h.app.focus, Focus::Queue);
    // Enter on a finished job opens its output for another conversion.
    h.key(KeyCode::Enter);
    match &h.app.screen {
        Screen::Convert(v) => assert_eq!(v.plan.from.unwrap().id, "yaml"),
        _ => panic!("expected the yaml to open"),
    }
    h.key(KeyCode::Esc);
    h.key(KeyCode::Tab);
    h.key(KeyCode::Char('c'));
    assert!(h.app.jobs.is_empty());
}

#[test]
fn failed_jobs_show_the_error() {
    let mut h = Harness::new();
    std::fs::write(h.root().join("broken.png"), b"\x89PNG\r\n\x1a\nnot really").unwrap();
    h.typ("broken.png webp");
    h.key(KeyCode::Enter);
    assert!(matches!(h.app.jobs[0].state, JobState::Failed(_)));
    let s = h.screen(120, 30);
    assert!(s.contains("✗"), "{s}");
    assert!(h.app.status.as_ref().unwrap().text.contains("failed"));
}

#[test]
fn paste_of_a_dragged_path_opens_it() {
    let mut h = Harness::new();
    let p = h.root().join("notes.txt");
    h.send(Msg::Paste(format!("'{}'", p.display())));
    h.key(KeyCode::Enter);
    match &h.app.screen {
        Screen::Convert(v) => {
            assert!(v.plan.from.is_none());
            assert!(v.plan.targets.iter().any(|t| t.format.id == "gz"));
        }
        _ => panic!("{:?}", h.app.status),
    }
}

#[test]
fn cd_changes_folder_and_rebuilds_index() {
    let mut h = Harness::new();
    h.typ("@x");
    let _ = h.app.popup();
    assert!(h.app.index.is_some());
    h.app.prompt.clear();
    h.typ("/cd site");
    h.key(KeyCode::Enter);
    assert!(h.app.cwd.ends_with("site"));
    assert!(h.app.index.is_none());
}

fn fake_running(h: &Harness) -> crate::app::JobRow {
    let p = plan::plan(&h.app.engine, &h.root().join("notes.txt")).unwrap();
    let t = p.targets[0].clone();
    crate::app::JobRow {
        id: 999,
        spec: plan::Spec {
            input: p.input.clone(),
            from: p.from,
            output: plan::output_for(&p, &t, None),
            target: t,
            opts: Default::default(),
            overwrite: false,
        },
        in_bytes: 1,
        state: JobState::Running { step: 0, total: 1 },
        started: 0,
        elapsed: None,
    }
}

/// `cargo test -p tfg-tui print_screens -- --ignored --nocapture` shows each screen as text.
#[test]
#[ignore]
fn print_screens() {
    let mut h = Harness::new();
    println!("{}", h.screen(100, 28));
    h.typ("@a");
    println!("{}", h.screen(100, 28));
    h.app.prompt.clear();
    h.typ("data.json yaml");
    h.key(KeyCode::Enter);
    h.typ("site");
    h.key(KeyCode::Enter);
    println!("{}", h.screen(100, 28));
    h.key(KeyCode::Down);
    h.key(KeyCode::Down);
    println!("{}", h.screen(100, 28));
    h.key(KeyCode::Esc);
    h.typ("/");
    println!("{}", h.screen(100, 28));
    h.app.prompt.clear();
    h.typ("/settings");
    h.key(KeyCode::Enter);
    println!("{}", h.screen(100, 28));
    h.key(KeyCode::Esc);
    h.ctrl('p');
    println!("{}", h.screen(100, 28));
    h.key(KeyCode::Esc);
    h.key(KeyCode::Char('?'));
    println!("{}", h.screen(100, 34));
}

#[test]
fn falls_back_to_256_colours() {
    let mut h = Harness::new();
    h.app.truecolor = false;
    let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
    t.draw(|f| view::draw(f, &mut h.app)).unwrap();
    let rgb = t.backend().buffer().content.iter().any(|c| {
        matches!(c.fg, ratatui::style::Color::Rgb(..))
            || matches!(c.bg, ratatui::style::Color::Rgb(..))
    });
    assert!(!rgb, "no RGB colours left");
}

#[test]
fn targets_that_need_a_missing_tool_say_so_and_do_not_run() {
    let mut h = Harness::new();
    let root = h.root();
    std::fs::write(root.join("clip.mp4"), b"\0\0\0\x18ftypisom").unwrap();
    h.typ("clip.mp4");
    h.key(KeyCode::Enter);
    let Screen::Convert(v) = &h.app.screen else {
        panic!("convert screen expected")
    };
    let mp3 = v
        .plan
        .targets
        .iter()
        .find(|t| t.format.id == "mp3")
        .expect("mp3 offered");
    assert_eq!(mp3.needs_text().as_deref(), Some("needs FFmpeg"));
    let ids: Vec<&str> = v.plan.targets.iter().map(|t| t.format.id).collect();
    assert!(ids.contains(&"gif") && !ids.contains(&"png"), "{ids:?}");
    h.typ("mp3");
    let s = h.screen(120, 34);
    assert!(
        s.contains("NEEDS A TOOL") && s.contains("needs FFmpeg"),
        "{s}"
    );
    assert!(s.contains("FFmpeg isn't installed"), "{s}");
    h.key(KeyCode::Enter);
    assert!(h.app.jobs.is_empty(), "nothing queued");
    let s = h.screen(120, 34);
    assert!(s.contains("MP3 needs FFmpeg · install:"), "{s}");
}
