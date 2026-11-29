//! Transfigure command-line interface.

mod archive_cmd;
mod convert;
mod inspect;
mod tools_cmd;
mod ui;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;

use clap::{Parser, Subcommand};
use tfg_core::config::{Config, config_path};
use tfg_core::{Engine, Options, Quality};

pub use ui::Ui;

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

#[derive(Debug, Parser)]
#[command(
    name = "tfg",
    bin_name = "tfg",
    version = tfg_core::VERSION,
    long_version = LONG_VERSION.as_str(),
    about = tfg_core::TAGLINE,
    after_help = "\
Examples:
  tfg photo.heic photo.png          convert, formats taken from the extensions
  tfg *.png --to webp -o out/       batch convert into a folder
  tfg data.json data.yaml           data formats too (yaml, toml, csv, xml …)
  tfg compress site/ --as tar.zst   pack a folder
  tfg extract backup.7z             unpack an archive
  tfg route a.tar.gz b.zip          show how tfg would get there
  tfg install                       list the free tools that add video, documents …

Run `tfg` with no arguments to open the terminal UI."
)]
pub struct Cli {
    /// Input file(s) to convert, then the output file (e.g. `tfg in.heic out.png`).
    #[arg(value_name = "FILES")]
    pub files: Vec<PathBuf>,

    /// Target format for batch conversion (e.g. `--to webp`).
    #[arg(short = 't', long, value_name = "FORMAT")]
    pub to: Option<String>,

    /// Output folder (default: next to each input, or `output.dir` in the config).
    #[arg(short, long, value_name = "DIR", global = true)]
    pub output: Option<PathBuf>,

    #[command(flatten)]
    pub global: GlobalOpts,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, clap::Args)]
pub struct GlobalOpts {
    /// Quality preset: low, balanced, high or lossless.
    #[arg(long, global = true, value_name = "PRESET", value_parser = parse_quality)]
    pub quality: Option<Quality>,
    /// Overwrite existing output files instead of adding " (1)".
    #[arg(long, global = true)]
    pub overwrite: bool,
    /// Number of parallel jobs (default: CPU count).
    #[arg(short, long, global = true, value_name = "N")]
    pub jobs: Option<usize>,
    /// Show what would happen without writing anything.
    #[arg(short = 'n', long, global = true)]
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
    /// Only print errors.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    pub quiet: bool,
    /// More output.
    #[arg(short, long, global = true)]
    pub verbose: bool,
}

fn parse_quality(s: &str) -> Result<Quality, String> {
    s.parse()
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Compress a file or folder (default format: zip).
    #[command(alias = "c")]
    Compress {
        path: PathBuf,
        /// Archive/compression format (e.g. zip, 7z, tar.zst, gz).
        #[arg(long = "as", short = 'a', value_name = "FORMAT")]
        format: Option<String>,
    },
    /// Decompress or unpack an archive.
    #[command(alias = "x")]
    Extract { archive: PathBuf },
    /// Detect a file's format and show its details.
    Info { file: PathBuf },
    /// List supported formats.
    Formats,
    /// Show the conversion route between two files or formats.
    Route { from: String, to: String },
    /// View or change settings.
    Config {
        #[arg(value_name = "get|set|edit|path|reset")]
        action: Option<String>,
        key: Option<String>,
        value: Option<String>,
    },
    /// Check which external tools (ffmpeg, pandoc, LibreOffice, ImageMagick) are installed.
    Doctor,
    /// Install the free tools tfg uses (`tfg install` lists them; `tfg install all`).
    Install {
        /// Tools to install (e.g. ffmpeg, libreoffice), or `all`.
        #[arg(value_name = "TOOL")]
        tools: Vec<String>,
    },
}

/// Everything a command needs: settings merged from the config file and flags.
pub struct Context {
    pub ui: Ui,
    pub engine: Engine,
    pub config: Config,
    pub opts: Options,
    pub jobs: usize,
    pub overwrite: bool,
    pub dry_run: bool,
    pub out_dir: Option<PathBuf>,
    /// How to answer "install the missing tool?" prompts.
    pub answer: tools_cmd::Answer,
}

impl Context {
    fn new(cli: &Cli, ui: Ui) -> anyhow::Result<Self> {
        let path = config_path();
        let (config, created) = Config::load_or_init(&path)?;
        if created {
            ui.info(&ui.dim(&format!(
                "First run: saved default settings to {} (see `tfg config`).",
                ui::show(&path)
            )));
        }
        let g = &cli.global;
        let out_dir = cli
            .output
            .clone()
            .or_else(|| (!config.output.dir.is_empty()).then(|| PathBuf::from(&config.output.dir)));
        let engine = if config.tools.auto_detect {
            tfg_formats::engine()
        } else {
            tfg_formats::builtin_engine()
        };
        let answer = if g.yes {
            tools_cmd::Answer::Yes
        } else if g.no || g.dry_run {
            tools_cmd::Answer::No
        } else {
            tools_cmd::Answer::Ask
        };
        Ok(Self {
            ui,
            engine,
            answer,
            opts: Options {
                quality: g.quality.unwrap_or(config.quality),
            },
            jobs: g.jobs.unwrap_or_else(|| config.effective_jobs()),
            overwrite: g.overwrite || config.output.overwrite,
            dry_run: g.dry_run,
            out_dir,
            config,
        })
    }

    fn out_dir(&self) -> Option<&Path> {
        self.out_dir.as_deref()
    }
}

/// Bare `tfg`: open the terminal UI, or explain why it can't open.
fn tui(ui: Ui) -> anyhow::Result<ExitCode> {
    if !tfg_tui::is_interactive() {
        ui.error(
            "the terminal UI needs an interactive terminal; run `tfg --help` for the commands",
        );
        return Ok(ExitCode::from(2));
    }
    let path = config_path();
    let (config, _) = Config::load_or_init(&path)?;
    tfg_tui::run(config, path)?;
    Ok(ExitCode::SUCCESS)
}

fn dispatch(cli: Cli, ui: Ui) -> anyhow::Result<ExitCode> {
    match &cli.command {
        Some(Command::Config { action, key, value }) => {
            return inspect::config(ui, action.as_deref(), key.as_deref(), value.as_deref());
        }
        Some(Command::Install { tools }) => {
            return tools_cmd::install(ui, tools, cli.global.dry_run);
        }
        None if cli.files.is_empty() && cli.to.is_none() => return tui(ui),
        _ => {}
    }
    let mut ctx = Context::new(&cli, ui)?;
    let out_dir = ctx.out_dir.clone();
    match &cli.command {
        Some(Command::Doctor) => tools_cmd::doctor(&ctx),
        Some(Command::Compress { path, format }) => {
            archive_cmd::compress(&mut ctx, path, format.as_deref(), out_dir.as_deref())
        }
        Some(Command::Extract { archive }) => archive_cmd::extract(&ctx, archive, ctx.out_dir()),
        Some(Command::Info { file }) => inspect::info(&ctx, file),
        Some(Command::Formats) => inspect::formats(&ctx),
        Some(Command::Route { from, to }) => inspect::route(&ctx, from, to),
        Some(Command::Config { .. } | Command::Install { .. }) => unreachable!("handled above"),
        None => convert::run(&mut ctx, &cli.files, cli.to.as_deref(), out_dir.as_deref()),
    }
}

/// Run the CLI with already-parsed arguments.
pub fn run_with(cli: Cli) -> ExitCode {
    let ui = Ui::new(cli.global.json, cli.global.quiet, cli.global.verbose);
    let _ = ctrlc::set_handler(|| {
        tfg_core::job::cleanup_partials();
        eprintln!("\ninterrupted; removed partial output");
        std::process::exit(130);
    });
    match dispatch(cli, ui) {
        Ok(code) => code,
        Err(e) => {
            ui.error(&format!("{e:#}"));
            ExitCode::FAILURE
        }
    }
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
        assert_eq!(cli.global.quality, Some(Quality::High));
        assert!(cli.command.is_none());
    }

    #[test]
    fn rejects_bad_quality() {
        assert!(Cli::try_parse_from(["tfg", "a.png", "b.jpg", "--quality", "ultra"]).is_err());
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
