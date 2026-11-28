//! Transfigure command-line interface.
//!
//! M0 defines the full command surface so `--help` is accurate; each command
//! reports which milestone implements it.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::LazyLock;

use clap::{Parser, Subcommand};

/// `tfg --version` output: version, target, and the backends compiled in.
pub static LONG_VERSION: LazyLock<String> = LazyLock::new(|| {
    // clap prefixes this with the binary name, so it starts at the version number.
    format!(
        "{} ({})\nbackends: {}",
        tfg_core::VERSION,
        tfg_core::target(),
        tfg_formats::enabled_backends().join(", ")
    )
});

/// Exit code for commands that are defined but not implemented yet.
pub const EXIT_NOT_IMPLEMENTED: u8 = 3;

#[derive(Debug, Parser)]
#[command(
    name = "tfg",
    bin_name = "tfg",
    version = tfg_core::VERSION,
    long_version = LONG_VERSION.as_str(),
    about = tfg_core::TAGLINE,
    after_help = "Run `tfg` with no arguments to open the terminal UI."
)]
pub struct Cli {
    /// Input file(s) to convert, then the output file (e.g. `tfg in.heic out.png`).
    #[arg(value_name = "FILES")]
    pub files: Vec<PathBuf>,

    /// Target format for batch conversion (e.g. `--to webp`).
    #[arg(long, value_name = "FORMAT")]
    pub to: Option<String>,

    /// Output directory for batch conversion.
    #[arg(short, long, value_name = "DIR")]
    pub output: Option<PathBuf>,

    #[command(flatten)]
    pub global: GlobalOpts,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, clap::Args)]
pub struct GlobalOpts {
    /// Quality preset: low, balanced, high or lossless.
    #[arg(long, global = true, value_name = "PRESET")]
    pub quality: Option<String>,
    /// Overwrite existing output files instead of adding " (1)".
    #[arg(long, global = true)]
    pub overwrite: bool,
    /// Number of parallel jobs (default: CPU count).
    #[arg(short, long, global = true, value_name = "N")]
    pub jobs: Option<usize>,
    /// Show what would happen without writing anything.
    #[arg(long, global = true)]
    pub dry_run: bool,
    /// Machine-readable JSON output.
    #[arg(long, global = true)]
    pub json: bool,
    /// Answer yes to prompts (e.g. installing a missing tool).
    #[arg(short = 'y', long, global = true, conflicts_with = "no")]
    pub yes: bool,
    /// Answer no to prompts.
    #[arg(long, global = true)]
    pub no: bool,
    /// Less output.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    pub quiet: bool,
    /// More output.
    #[arg(short, long, global = true)]
    pub verbose: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Compress a file or folder.
    Compress {
        path: PathBuf,
        /// Archive/compression format (e.g. zip, tar.zst, 7z).
        #[arg(long = "as", value_name = "FORMAT")]
        format: Option<String>,
    },
    /// Decompress or unpack an archive.
    Extract { archive: PathBuf },
    /// Detect a file's format and show its metadata.
    Info { file: PathBuf },
    /// List supported formats and conversions.
    Formats,
    /// Show the conversion route between two files or formats.
    Route { from: String, to: String },
    /// View or change preferences.
    Config {
        #[arg(value_name = "get|set|edit|path")]
        action: Option<String>,
        key: Option<String>,
        value: Option<String>,
    },
    /// Check external tools and terminal support.
    Doctor,
}

impl Command {
    /// (command name, milestone, Linear issue) that implements this command.
    pub fn planned_in(&self) -> (&'static str, &'static str, &'static str) {
        match self {
            Command::Compress { .. } => ("compress", "M1", "TRA-16"),
            Command::Extract { .. } => ("extract", "M1", "TRA-16"),
            Command::Info { .. } => ("info", "M1", "TRA-9"),
            Command::Formats => ("formats", "M1", "TRA-9"),
            Command::Route { .. } => ("route", "M1", "TRA-10"),
            Command::Config { .. } => ("config", "M1", "TRA-12"),
            Command::Doctor => ("doctor", "M3", "TRA-22"),
        }
    }
}

fn not_yet(what: &str, milestone: &str, issue: &str) -> ExitCode {
    eprintln!("tfg: `{what}` isn't implemented yet (planned for milestone {milestone}, {issue}).");
    ExitCode::from(EXIT_NOT_IMPLEMENTED)
}

/// Run the CLI with already-parsed arguments.
pub fn run_with(cli: Cli) -> ExitCode {
    if let Some(cmd) = &cli.command {
        let (name, milestone, issue) = cmd.planned_in();
        return not_yet(name, milestone, issue);
    }
    if cli.files.is_empty() && cli.to.is_none() {
        return match tfg_tui::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("tfg: {e}");
                ExitCode::FAILURE
            }
        };
    }
    not_yet("convert", "M1", "TRA-13")
}

/// Parse `std::env::args` and run.
pub fn run() -> ExitCode {
    run_with(Cli::parse())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_convert_form() {
        let cli = Cli::try_parse_from(["tfg", "a.heic", "b.png", "--quality", "high"]).unwrap();
        assert_eq!(cli.files.len(), 2);
        assert_eq!(cli.global.quality.as_deref(), Some("high"));
        assert!(cli.command.is_none());
    }

    #[test]
    fn parses_compress_as() {
        let cli = Cli::try_parse_from(["tfg", "compress", "dir", "--as", "zst"]).unwrap();
        match cli.command {
            Some(Command::Compress { format, .. }) => assert_eq!(format.as_deref(), Some("zst")),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn yes_and_no_conflict() {
        assert!(Cli::try_parse_from(["tfg", "--yes", "--no", "doctor"]).is_err());
    }
}
