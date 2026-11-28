//! Terminal output: colours, warnings and result lines.

use std::io::IsTerminal;

/// How chatty to be, and whether colour is on.
#[derive(Debug, Clone, Copy)]
pub struct Ui {
    pub json: bool,
    pub quiet: bool,
    pub verbose: bool,
    pub color: bool,
    pub tty: bool,
}

impl Ui {
    pub fn new(json: bool, quiet: bool, verbose: bool) -> Self {
        let tty = std::io::stderr().is_terminal();
        let color = tty && std::env::var_os("NO_COLOR").is_none();
        Self {
            json,
            quiet,
            verbose,
            color,
            tty,
        }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }

    pub fn green(&self, s: &str) -> String {
        self.paint("32", s)
    }
    pub fn yellow(&self, s: &str) -> String {
        self.paint("33", s)
    }
    pub fn red(&self, s: &str) -> String {
        self.paint("31", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    pub fn bold(&self, s: &str) -> String {
        self.paint("1", s)
    }
    pub fn accent(&self, s: &str) -> String {
        self.paint("38;2;139;124;255", s)
    }

    /// Human chatter (not shown with `--quiet` or `--json`).
    pub fn info(&self, msg: &str) {
        if !self.quiet && !self.json {
            eprintln!("{msg}");
        }
    }

    pub fn warn(&self, msg: &str) {
        if !self.quiet {
            eprintln!("{} {msg}", self.yellow("warning:"));
        }
    }

    pub fn note(&self, msg: &str) {
        if !self.quiet && !self.json {
            eprintln!("{} {msg}", self.dim("note:"));
        }
    }

    pub fn error(&self, msg: &str) {
        eprintln!("{} {msg}", self.red("error:"));
    }

    /// The `✓` result line, on stdout.
    pub fn done(&self, msg: &str) {
        if !self.quiet && !self.json {
            println!("{} {msg}", self.green("✓"));
        }
    }

    pub fn failed(&self, msg: &str) {
        eprintln!("{} {msg}", self.red("✗"));
    }
}

/// Paths as users typed them where possible, otherwise as-is.
pub fn show(p: &std::path::Path) -> String {
    let s = p.display().to_string();
    s.strip_prefix("./").map(str::to_string).unwrap_or(s)
}
