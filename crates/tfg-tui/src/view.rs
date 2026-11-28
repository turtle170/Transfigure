//! Rendering. Pure: reads the app state and draws a frame.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use tfg_core::Category;
use tfg_core::format::FORMATS;
use tfg_formats::human_bytes;

use crate::app::{
    App, COMMANDS, ConvertView, Focus, JobState, Level, Modal, POPUP_ROWS, Popup, SETTINGS, Screen,
};
use crate::files;
use crate::theme;

const LOGO: [&str; 3] = [
    "▀█▀ █▀█ ▄▀█ █▄ █ █▀ █▀▀ █ █▀▀ █ █ █▀█ █▀▀",
    " █  █▀▄ █▀█ █ ▀█ ▄█ █▀  █ █▄█ █▄█ █▀▄ ██▄",
    "",
];
const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    f.render_widget(Block::new().style(theme::base()), area);
    let [main, status] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);

    let queue_h = if app.jobs.is_empty() {
        0
    } else {
        (app.jobs.len() as u16 + 2).min(10).min(main.height / 2)
    };
    let [body, queue] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(queue_h)]).areas(main);

    match &app.screen {
        Screen::Home => draw_home(f, app, body),
        Screen::Convert(v) => {
            let v = v.clone();
            draw_convert(f, app, &v, body)
        }
    }
    if queue_h > 0 {
        draw_queue(f, app, queue);
    }
    draw_status(f, app, status);

    if let Some(m) = app.modal.clone() {
        match m {
            Modal::Help => draw_help(f, area),
            Modal::Palette { input, sel } => {
                draw_palette(f, area, input.text(), input.cursor(), sel)
            }
            Modal::Settings { sel, edit } => draw_settings(f, app, area, sel, edit.as_ref()),
            Modal::Formats { scroll } => draw_formats(f, app, area, scroll),
        }
    }
    if !app.truecolor {
        for cell in f.buffer_mut().content.iter_mut() {
            cell.fg = theme::to_256(cell.fg);
            cell.bg = theme::to_256(cell.bg);
        }
    }
}

fn hint(keys: &[(&str, &str)]) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, (k, what)) in keys.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("   ", theme::muted()));
        }
        spans.push(Span::styled(k.to_string(), theme::key()));
        spans.push(Span::styled(format!(" {what}"), theme::muted()));
    }
    Line::from(spans)
}

fn centered(area: Rect, width: u16) -> Rect {
    let w = width.min(area.width.saturating_sub(2)).max(1);
    Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        width: w,
        ..area
    }
}

fn panel(title: &str, focused: bool) -> Block<'static> {
    Block::new()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(if focused {
            theme::border_focused()
        } else {
            theme::border()
        })
        .title(Span::styled(
            format!(" {title} "),
            if focused {
                theme::accent()
            } else {
                theme::muted()
            },
        ))
        .style(theme::base())
}

// ---- Home ------------------------------------------------------------------------------

fn draw_home(f: &mut Frame, app: &mut App, area: Rect) {
    let popup = app.popup();
    let popup_h = popup
        .as_ref()
        .map(|p| p.len().min(POPUP_ROWS) as u16 + 2)
        .unwrap_or(0);
    let content_h = 3 + 2 + 3 + popup_h + 2;
    let top = area.height.saturating_sub(content_h) / 3;
    let [_, logo, tagline, _, prompt, pop, hints] = Layout::vertical([
        Constraint::Length(top),
        Constraint::Length(2),
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Length(3),
        Constraint::Length(popup_h),
        Constraint::Length(2),
    ])
    .areas(area);

    let width = LOGO[0].chars().count();
    let logo_lines: Vec<Line> = LOGO[..2]
        .iter()
        .map(|row| {
            Line::from(
                row.chars()
                    .enumerate()
                    .map(|(i, c)| {
                        Span::styled(
                            c.to_string(),
                            Style::new()
                                .fg(theme::gradient(i as f32 / width as f32))
                                .add_modifier(Modifier::BOLD),
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    f.render_widget(
        Paragraph::new(logo_lines).alignment(Alignment::Center),
        logo,
    );
    f.render_widget(
        Paragraph::new(vec![
            Line::from(""),
            Line::styled(
                "Point it at a file, say what you want, get it.",
                theme::muted(),
            ),
        ])
        .alignment(Alignment::Center),
        tagline,
    );

    let box_area = centered(prompt, 78);
    let focused = app.focus == Focus::Prompt && app.modal.is_none();
    let block = panel("convert", focused);
    let inner = block.inner(box_area);
    f.render_widget(block, box_area);
    let line = if app.prompt.is_empty() {
        Line::from(vec![
            Span::styled("› ", theme::accent()),
            Span::styled(
                "drop a file, type a path, @ to search, / for commands",
                theme::muted(),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled("› ", theme::accent()),
            Span::raw(app.prompt.text().to_string()),
        ])
    };
    f.render_widget(Paragraph::new(line), inner);
    if focused {
        let col = app.prompt.text().chars().take(app.prompt.cursor()).count() as u16;
        f.set_cursor_position((
            inner.x + 2 + col.min(inner.width.saturating_sub(3)),
            inner.y,
        ));
    }

    if let Some(p) = popup {
        draw_popup(f, app, centered(pop, 78), &p);
    }

    f.render_widget(
        Paragraph::new(vec![
            Line::from(""),
            hint(&[
                ("↵", "open"),
                ("@", "find file"),
                ("/", "commands"),
                ("^P", "palette"),
                ("?", "help"),
                ("^C", "quit"),
            ]),
        ])
        .alignment(Alignment::Center),
        hints,
    );
}

fn draw_popup(f: &mut Frame, app: &App, area: Rect, p: &Popup) {
    let sel = app.popup_sel.min(p.len().saturating_sub(1));
    let first = sel.saturating_sub(POPUP_ROWS - 1);
    let lines: Vec<Line> = match p {
        Popup::Commands(cmds) => cmds
            .iter()
            .enumerate()
            .skip(first)
            .take(POPUP_ROWS)
            .map(|(i, c)| {
                let style = if i == sel {
                    theme::selected()
                } else {
                    Style::new()
                };
                Line::from(vec![
                    Span::styled(format!(" /{:<10}", c.name), style.patch(theme::accent())),
                    Span::styled(format!("{:<30}", c.args), style.patch(theme::muted())),
                    Span::styled(c.title.to_string(), style),
                ])
                .style(style)
            })
            .collect(),
        Popup::Files { hits, .. } if hits.is_empty() => {
            vec![Line::styled(" no matching files", theme::muted())]
        }
        Popup::Files { hits, .. } => hits
            .iter()
            .enumerate()
            .skip(first)
            .take(POPUP_ROWS)
            .map(|(i, e)| {
                let style = if i == sel {
                    theme::selected()
                } else {
                    Style::new()
                };
                let icon = if e.is_dir { "▸ " } else { "  " };
                let kind = if e.is_dir {
                    "folder".to_string()
                } else {
                    tfg_core::Format::from_extension(std::path::Path::new(&e.rel))
                        .map(|f| f.name.to_string())
                        .unwrap_or_default()
                };
                Line::from(vec![
                    Span::styled(format!(" {icon}"), style.patch(theme::accent())),
                    Span::styled(e.rel.clone(), style),
                    Span::styled(format!("  {kind}"), style.patch(theme::muted())),
                ])
                .style(style)
            })
            .collect(),
    };
    let title = match p {
        Popup::Commands(_) => "commands",
        Popup::Files { .. } => "files  ↑↓ choose · ↵ open · ⇥ complete",
    };
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines).block(panel(title, true).style(theme::surface())),
        area,
    );
}

// ---- Convert ---------------------------------------------------------------------------

fn draw_convert(f: &mut Frame, app: &App, v: &ConvertView, area: Rect) {
    let [header, body, hints] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area);

    let name = files::display(&v.plan.input, &app.cwd);
    let kind = v.plan.from.map(|f| f.name).unwrap_or("unrecognised file");
    f.render_widget(
        Paragraph::new(vec![
            Line::from(""),
            Line::from(vec![
                Span::styled("  ◆ ", theme::accent()),
                Span::styled(name, theme::bold()),
                Span::styled(
                    format!("   {kind} · {}", human_bytes(v.size)),
                    theme::muted(),
                ),
            ]),
        ]),
        header,
    );

    let [left, right] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(body);
    let focused = app.focus == Focus::Prompt && app.modal.is_none();
    let title = if v.filter.is_empty() {
        "turn it into…".to_string()
    } else {
        format!("turn it into…  filter: {}", v.filter)
    };
    let block = panel(&title, focused);
    let inner = block.inner(left);
    f.render_widget(block, left);

    let visible = v.visible();
    let mut lines: Vec<Line> = Vec::new();
    let mut sel_line = 0;
    let mut group = "";
    for (row, &i) in visible.iter().enumerate() {
        let t = &v.plan.targets[i];
        if t.group() != group {
            group = t.group();
            if !lines.is_empty() {
                lines.push(Line::from(""));
            }
            lines.push(Line::styled(
                format!(" {}", group.to_uppercase()),
                theme::muted().add_modifier(Modifier::BOLD),
            ));
        }
        let selected = row == v.sel;
        if selected {
            sel_line = lines.len();
        }
        let style = if selected {
            theme::selected()
        } else {
            Style::new()
        };
        let marker = if selected { "› " } else { "  " };
        let ext = if t.format.is_directory() {
            "/".to_string()
        } else {
            format!(".{}", t.format.primary_extension())
        };
        let mut spans = vec![
            Span::styled(format!(" {marker}"), style.patch(theme::accent())),
            Span::styled(format!("{:<18}", t.label()), style),
            Span::styled(format!("{ext:<10}"), style.patch(theme::muted())),
        ];
        if let Some(n) = t.needs_text() {
            spans.push(Span::styled(n, style.patch(theme::muted())));
        } else if t.is_lossy() {
            spans.push(Span::styled("lossy", style.patch(theme::warning())));
        }
        lines.push(Line::from(spans).style(style));
    }
    if visible.is_empty() {
        lines.push(Line::styled(
            " nothing matches; Esc clears the filter",
            theme::muted(),
        ));
    }
    let h = inner.height as usize;
    let scroll = sel_line.saturating_sub(h.saturating_sub(2)) as u16;
    f.render_widget(Paragraph::new(lines).scroll((scroll, 0)), inner);

    // Details of the selection.
    let block = panel("details", false);
    let inner = block.inner(right);
    f.render_widget(block, right);
    let mut d: Vec<Line> = Vec::new();
    if let Some(t) = v.selected() {
        let from = v.plan.from.unwrap_or(tfg_core::Format::by_id("directory"));
        let out = crate::plan::output_for(&v.plan, t, out_dir(app).as_deref());
        let out = tfg_core::job::unique_path(&out);
        let out = if app.config.output.overwrite {
            crate::plan::output_for(&v.plan, t, out_dir(app).as_deref())
        } else {
            out
        };
        d.push(kv("route", t.route_text(from)));
        d.push(kv("output", files::display(&out, &app.cwd)));
        d.push(kv("quality", app.quality.to_string()));
        let steps = match &t.kind {
            crate::plan::Kind::Convert(r) => r
                .steps
                .iter()
                .map(|e| e.backend)
                .collect::<Vec<_>>()
                .join(", "),
            crate::plan::Kind::Needs(tools) => {
                tools.iter().map(|t| t.id).collect::<Vec<_>>().join(", ") + " (not installed)"
            }
            _ => "archives".into(),
        };
        d.push(kv("backend", steps));
        d.push(Line::from(""));
        for tool in t.needs() {
            d.push(Line::from(vec![
                Span::styled("✗ ", theme::error()),
                Span::raw(format!("{} isn't installed", tool.name)),
            ]));
            let how = tool
                .install_command()
                .map(|c| c.to_string())
                .unwrap_or_else(|| tool.homepage.to_string());
            d.push(Line::from(vec![
                Span::styled("  install: ", theme::muted()),
                Span::styled(how, theme::accent()),
            ]));
        }
        let notes = t.notes();
        if notes.is_empty() && t.needs().is_empty() {
            d.push(Line::from(vec![
                Span::styled("✓ ", theme::success()),
                Span::styled("lossless", theme::muted()),
            ]));
        }
        for n in notes {
            d.push(Line::from(vec![
                Span::styled("! ", theme::warning()),
                Span::raw(n),
            ]));
        }
    }
    f.render_widget(Paragraph::new(d).wrap(Wrap { trim: false }), inner);

    let tab = if app.jobs.is_empty() {
        ("⇥", "quality")
    } else {
        ("⇧⇥", "quality")
    };
    f.render_widget(
        Paragraph::new(hint(&[
            ("↑↓", "choose"),
            ("↵", "convert"),
            ("type", "filter"),
            tab,
            ("esc", "back"),
        ]))
        .alignment(Alignment::Center),
        hints,
    );
}

fn out_dir(app: &App) -> Option<std::path::PathBuf> {
    let d = &app.config.output.dir;
    (!d.is_empty()).then(|| files::resolve(d, &app.cwd))
}

fn kv(k: &str, v: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{k:<9}"), theme::muted()),
        Span::raw(v),
    ])
}

// ---- Queue -----------------------------------------------------------------------------

fn draw_queue(f: &mut Frame, app: &App, area: Rect) {
    let focused = app.focus == Focus::Queue && app.modal.is_none();
    let active = app.active_jobs();
    let title = if focused {
        "queue  ↵ open output · r retry · d remove · c clear done · esc back".to_string()
    } else if active > 0 {
        format!("queue  {active} running · ⇥ focus")
    } else {
        "queue  ⇥ focus".to_string()
    };
    let block = panel(&title, focused);
    let inner = block.inner(area);
    f.render_widget(block, area);
    let spin = SPINNER[(app.tick as usize) % SPINNER.len()];
    let rows = inner.height as usize;
    let first = if focused {
        app.queue_sel.saturating_sub(rows.saturating_sub(1))
    } else {
        app.jobs.len().saturating_sub(rows)
    };
    let lines: Vec<Line> = app
        .jobs
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .map(|(i, j)| {
            let style = if focused && i == app.queue_sel {
                theme::selected()
            } else {
                Style::new()
            };
            let input = files::display(&j.spec.input, &app.cwd);
            let (icon, icon_style, out, detail) = match &j.state {
                JobState::Queued => (
                    "·",
                    theme::muted(),
                    files::display(&j.spec.output, &app.cwd),
                    "queued".to_string(),
                ),
                JobState::Running { step, total } => (
                    spin,
                    theme::running(),
                    files::display(&j.spec.output, &app.cwd),
                    if *total > 1 {
                        format!("step {}/{}", step + 1, total)
                    } else {
                        "working".into()
                    },
                ),
                JobState::Done { output, bytes } => {
                    let secs = j
                        .elapsed
                        .map(|d| format!("  {:.1}s", d.as_secs_f32()))
                        .unwrap_or_default();
                    let delta = if *bytes < j.in_bytes && j.in_bytes > 0 {
                        format!(", {}% smaller", 100 - bytes * 100 / j.in_bytes)
                    } else {
                        String::new()
                    };
                    (
                        "✓",
                        theme::success(),
                        files::display(output, &app.cwd),
                        format!("{}{delta}{secs}", human_bytes(*bytes)),
                    )
                }
                JobState::Failed(e) => (
                    "✗",
                    theme::error(),
                    files::display(&j.spec.output, &app.cwd),
                    e.clone(),
                ),
            };
            let detail_style = if matches!(j.state, JobState::Failed(_)) {
                theme::error()
            } else {
                theme::muted()
            };
            Line::from(vec![
                Span::styled(format!(" {icon} "), style.patch(icon_style)),
                Span::styled(input, style),
                Span::styled(" → ", style.patch(theme::muted())),
                Span::styled(out, style),
                Span::styled(format!("  {detail}"), style.patch(detail_style)),
            ])
            .style(style)
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// ---- Status bar ------------------------------------------------------------------------

fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    let left = Line::from(vec![
        Span::styled(
            " tfg ",
            Style::new()
                .fg(theme::BG)
                .bg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                " {}",
                short_path(
                    &files::display(&app.cwd, std::path::Path::new("/nonexistent")),
                    32
                )
            ),
            theme::muted(),
        ),
    ]);
    let right_text = format!(
        "{} · {} workers · v{} ",
        app.quality,
        app.config.effective_jobs(),
        tfg_core::VERSION
    );
    let [l, m, r] = Layout::horizontal([
        Constraint::Length(left.width() as u16 + 2),
        Constraint::Fill(1),
        Constraint::Length(right_text.chars().count() as u16),
    ])
    .areas(area);
    let bar = Style::new().bg(theme::SURFACE);
    f.render_widget(Paragraph::new(left).style(bar), l);
    let msg = match &app.status {
        Some(s) => {
            let (icon, style) = match s.level {
                Level::Info => ("•", theme::accent()),
                Level::Success => ("✓", theme::success()),
                Level::Warn => ("!", theme::warning()),
                Level::Error => ("✗", theme::error()),
            };
            Line::from(vec![
                Span::styled(format!("{icon} "), style),
                Span::styled(s.text.clone(), style),
            ])
        }
        None => Line::from(""),
    };
    f.render_widget(Paragraph::new(msg).style(bar), m);
    f.render_widget(
        Paragraph::new(Span::styled(right_text, theme::muted())).style(bar),
        r,
    );
}

/// Keep the end of a long path: `…/Projects/site`.
fn short_path(p: &str, max: usize) -> String {
    let n = p.chars().count();
    if n <= max {
        return p.to_string();
    }
    let tail: String = p.chars().skip(n - (max - 1)).collect();
    match tail.find('/') {
        Some(i) => format!("…{}", &tail[i..]),
        None => format!("…{tail}"),
    }
}

// ---- Modals ----------------------------------------------------------------------------

fn modal_area(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(4));
    let h = h.min(area.height.saturating_sub(2));
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 3,
        width: w,
        height: h,
    }
}

fn draw_help(f: &mut Frame, area: Rect) {
    let rows: &[(&str, &str)] = &[
        ("↵", "open the file or folder typed in the prompt"),
        ("@name", "search files under the working folder"),
        ("/", "slash commands (/compress, /extract, /settings …)"),
        ("photo.png webp", "convert straight away, no questions"),
        ("Ctrl+P", "command palette"),
        ("⇥", "move between the prompt and the queue"),
        ("↑ ↓", "choose in lists"),
        ("type", "filter the target list on the convert screen"),
        ("⇧⇥", "cycle quality: low, balanced, high, lossless"),
        ("Esc", "back / close"),
        ("Ctrl+W / Ctrl+U", "delete word / line"),
        ("Ctrl+C", "clear the prompt, close, or quit"),
    ];
    let mut lines: Vec<Line> = vec![Line::from("")];
    for (k, what) in rows {
        lines.push(Line::from(vec![
            Span::styled(format!("  {k:<18}"), theme::key()),
            Span::raw(what.to_string()),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  Commands",
        theme::muted().add_modifier(Modifier::BOLD),
    ));
    for c in COMMANDS {
        lines.push(Line::from(vec![
            Span::styled(format!("  /{:<10}", c.name), theme::accent()),
            Span::styled(format!("{:<30}", c.args), theme::muted()),
            Span::raw(c.title),
        ]));
    }
    let a = modal_area(area, 84, lines.len() as u16 + 3);
    f.render_widget(Clear, a);
    f.render_widget(
        Paragraph::new(lines).block(panel("help  esc close", true).style(theme::surface())),
        a,
    );
}

fn draw_palette(f: &mut Frame, area: Rect, query: &str, cursor: usize, sel: usize) {
    let hits = App::palette_hits(query);
    let a = modal_area(area, 64, hits.len().min(12) as u16 + 5);
    f.render_widget(Clear, a);
    let block = panel("command palette", true).style(theme::surface());
    let inner = block.inner(a);
    f.render_widget(block, a);
    let [input, _, list] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(inner);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("› ", theme::accent()),
            if query.is_empty() {
                Span::styled("type to filter", theme::muted())
            } else {
                Span::raw(query.to_string())
            },
        ])),
        input,
    );
    f.set_cursor_position((input.x + 2 + cursor as u16, input.y));
    let lines: Vec<Line> = hits
        .iter()
        .enumerate()
        .take(12)
        .map(|(i, c)| {
            let style = if i == sel {
                theme::selected()
            } else {
                Style::new()
            };
            Line::from(vec![
                Span::styled(format!(" {:<34}", c.title), style),
                Span::styled(format!("/{}", c.name), style.patch(theme::muted())),
            ])
            .style(style)
        })
        .collect();
    f.render_widget(Paragraph::new(lines), list);
}

fn draw_settings(
    f: &mut Frame,
    app: &App,
    area: Rect,
    sel: usize,
    edit: Option<&crate::input::Input>,
) {
    let a = modal_area(area, 76, SETTINGS.len() as u16 + 5);
    f.render_widget(Clear, a);
    let block = panel("settings  ↵ change · esc close", true).style(theme::surface());
    let inner = block.inner(a);
    f.render_widget(block, a);
    let mut lines = vec![Line::from("")];
    for (i, (key, label)) in SETTINGS.iter().enumerate() {
        let style = if i == sel {
            theme::selected()
        } else {
            Style::new()
        };
        let value = match (i == sel, edit) {
            (true, Some(input)) => format!("{}▏", input.text()),
            _ => {
                let v = app.config.get(key).unwrap_or_default();
                if v.is_empty() { "—".into() } else { v }
            }
        };
        let value_style = match value.as_str() {
            "true" => theme::success(),
            "false" => theme::muted(),
            _ => theme::accent(),
        };
        lines.push(
            Line::from(vec![
                Span::styled(format!("  {label:<40}"), style),
                Span::styled(value, style.patch(value_style)),
            ])
            .style(style),
        );
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        format!("  saved to {}", files::display(&app.config_path, &app.cwd)),
        theme::muted(),
    ));
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_formats(f: &mut Frame, app: &App, area: Rect, scroll: usize) {
    let g = app.engine.graph();
    let mut lines: Vec<Line> = Vec::new();
    let mut cat: Option<Category> = None;
    for fmt in FORMATS.iter().filter(|f| !f.is_directory()) {
        if cat != Some(fmt.category) {
            cat = Some(fmt.category);
            lines.push(Line::from(""));
            lines.push(Line::styled(
                format!("  {}", fmt.category.label()),
                theme::muted().add_modifier(Modifier::BOLD),
            ));
        }
        let (r, w) = (g.can_read(fmt.id), g.can_write(fmt.id));
        let support = match (r, w) {
            (true, true) => Span::styled("read & write", theme::success()),
            (true, false) => Span::styled("read", theme::success()),
            (false, true) => Span::styled("write", theme::success()),
            _ => Span::styled("needs a tool (tfg doctor)", theme::muted()),
        };
        lines.push(Line::from(vec![
            Span::styled(format!("    {:<14}", fmt.name), Style::new()),
            Span::styled(
                format!(
                    "{:<22}",
                    fmt.extensions
                        .iter()
                        .map(|e| format!(".{e}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                theme::muted(),
            ),
            support,
        ]));
    }
    let a = modal_area(area, 66, area.height.saturating_sub(4));
    let max = lines.len().saturating_sub(a.height as usize - 2);
    f.render_widget(Clear, a);
    f.render_widget(
        Paragraph::new(lines)
            .scroll((scroll.min(max) as u16, 0))
            .block(panel("formats  ↑↓ scroll · esc close", true).style(theme::surface())),
        a,
    );
}
