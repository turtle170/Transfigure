//! Transfigure terminal UI (ratatui). Arrives in milestone M2.

/// Message shown when the TUI is requested before it exists.
pub fn placeholder_message() -> String {
    format!(
        "{} — the terminal UI arrives in milestone M2.\nRun `tfg --help` to see the commands.",
        tfg_core::long_version()
    )
}

/// Launch the TUI. In M0 this only prints a placeholder and returns.
pub fn run() -> std::io::Result<()> {
    println!("{}", placeholder_message());
    Ok(())
}
