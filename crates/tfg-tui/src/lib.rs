//! Transfigure's terminal UI: ratatui + crossterm, Elm-style.
//!
//! [`app::App::update`] turns a [`app::Msg`] into state changes and [`app::Effect`]s;
//! [`view::draw`] renders the state; this module runs the loop and performs effects
//! (running jobs on a worker pool, saving settings).

pub mod app;
pub mod files;
pub mod input;
pub mod plan;
pub mod theme;
pub mod view;

use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use ratatui::crossterm::execute;
use tfg_core::config::Config;

use app::{App, Effect, JobEvent, Msg};

/// Whether stdin and stdout are a terminal the UI can take over.
pub fn is_interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// Run the TUI until the user quits.
pub fn run(config: Config, config_path: PathBuf) -> std::io::Result<()> {
    let cwd = std::env::current_dir()?;
    let engine = Arc::new(if config.tools.auto_detect {
        tfg_formats::engine()
    } else {
        tfg_formats::builtin_engine()
    });
    let threads = config.effective_jobs();
    let mut app = App::new(cwd, engine, config, config_path);
    app.truecolor = theme::truecolor();

    let mut terminal = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableBracketedPaste);
    let result = event_loop(&mut terminal, &mut app, threads);
    let _ = execute!(std::io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    // Anything still being written is incomplete: remove it.
    tfg_core::job::cleanup_partials();
    result
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    threads: usize,
) -> std::io::Result<()> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .thread_name(|i| format!("tfg-job-{i}"))
        .build()
        .map_err(std::io::Error::other)?;
    let (tx, rx) = mpsc::channel::<JobEvent>();
    let tick = Duration::from_millis(1000 / app::TICKS_PER_SEC);
    let mut last_tick = Instant::now();

    loop {
        terminal.draw(|f| view::draw(f, app))?;

        let timeout = tick.saturating_sub(last_tick.elapsed());
        let mut msgs = Vec::new();
        if event::poll(timeout)? {
            match event::read()? {
                Event::Key(k) => msgs.push(Msg::Key(k)),
                Event::Paste(s) => msgs.push(Msg::Paste(s)),
                _ => {}
            }
        }
        while let Ok(e) = rx.try_recv() {
            msgs.push(Msg::Job(e));
        }
        if last_tick.elapsed() >= tick {
            last_tick = Instant::now();
            msgs.push(Msg::Tick);
        }

        for msg in msgs {
            for effect in app.update(msg) {
                match effect {
                    Effect::Quit => return Ok(()),
                    Effect::SaveConfig => {
                        if let Err(e) = app.config.save(&app.config_path) {
                            app.say(app::Level::Error, format!("couldn't save settings: {e}"));
                        }
                    }
                    Effect::Run(id, spec) => {
                        let engine = Arc::clone(&app.engine);
                        let tx = tx.clone();
                        pool.spawn(move || {
                            let step_tx = tx.clone();
                            let r = plan::run(&engine, &spec, &|step, total| {
                                let _ = step_tx.send(JobEvent::Step { id, step, total });
                            });
                            let _ = tx.send(match r {
                                Ok(output) => JobEvent::Done {
                                    bytes: tfg_core::job::size_on_disk(&output),
                                    id,
                                    output,
                                },
                                Err(e) => JobEvent::Failed {
                                    id,
                                    error: e.to_string(),
                                },
                            });
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
