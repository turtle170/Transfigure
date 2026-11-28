//! External tools: finding them, their versions, and how to install them.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A command-line program Transfigure can drive.
#[derive(Debug)]
pub struct Tool {
    /// Stable id, also the backend name (`"ffmpeg"`).
    pub id: &'static str,
    pub name: &'static str,
    /// Executable names to look for, in order.
    pub bins: &'static [&'static str],
    /// Argument that prints the version on the first line.
    pub version_arg: &'static str,
    /// What it unlocks, for `tfg doctor`.
    pub unlocks: &'static str,
    pub homepage: &'static str,
    /// Package names per manager. `None` means the manager doesn't carry it.
    pub packages: Packages,
}

#[derive(Debug, Default)]
pub struct Packages {
    pub brew: Option<&'static str>,
    /// Installed with `brew install --cask`.
    pub brew_cask: bool,
    pub apt: Option<&'static str>,
    pub dnf: Option<&'static str>,
    pub pacman: Option<&'static str>,
    pub zypper: Option<&'static str>,
    pub apk: Option<&'static str>,
    pub winget: Option<&'static str>,
    pub scoop: Option<&'static str>,
    pub choco: Option<&'static str>,
}

pub static FFMPEG: Tool = Tool {
    id: "ffmpeg",
    name: "FFmpeg",
    bins: &["ffmpeg"],
    version_arg: "-version",
    unlocks: "video and audio (MP4, MKV, WebM, MOV, AVI, MP3, WAV, FLAC, Ogg, Opus, AAC), video → GIF",
    homepage: "https://ffmpeg.org/download.html",
    packages: Packages {
        brew: Some("ffmpeg"),
        brew_cask: false,
        apt: Some("ffmpeg"),
        dnf: Some("ffmpeg"),
        pacman: Some("ffmpeg"),
        zypper: Some("ffmpeg"),
        apk: Some("ffmpeg"),
        winget: Some("Gyan.FFmpeg"),
        scoop: Some("ffmpeg"),
        choco: Some("ffmpeg"),
    },
};

pub static PANDOC: Tool = Tool {
    id: "pandoc",
    name: "Pandoc",
    bins: &["pandoc"],
    version_arg: "--version",
    unlocks: "documents (Markdown, HTML, Word, OpenDocument, EPUB, RTF)",
    homepage: "https://pandoc.org/installing.html",
    packages: Packages {
        brew: Some("pandoc"),
        brew_cask: false,
        apt: Some("pandoc"),
        dnf: Some("pandoc"),
        pacman: Some("pandoc-cli"),
        zypper: Some("pandoc"),
        apk: Some("pandoc-cli"),
        winget: Some("JohnMacFarlane.Pandoc"),
        scoop: Some("pandoc"),
        choco: Some("pandoc"),
    },
};

pub static LIBREOFFICE: Tool = Tool {
    id: "libreoffice",
    name: "LibreOffice",
    bins: &["soffice", "libreoffice"],
    version_arg: "--version",
    unlocks: "office files and PDF (Word, Excel, PowerPoint, OpenDocument → PDF and each other)",
    homepage: "https://www.libreoffice.org/download/",
    packages: Packages {
        brew: Some("libreoffice"),
        brew_cask: true,
        apt: Some("libreoffice"),
        dnf: Some("libreoffice"),
        pacman: Some("libreoffice-fresh"),
        zypper: Some("libreoffice"),
        apk: Some("libreoffice"),
        winget: Some("TheDocumentFoundation.LibreOffice"),
        scoop: Some("extras/libreoffice"),
        choco: Some("libreoffice-fresh"),
    },
};

pub static IMAGEMAGICK: Tool = Tool {
    id: "imagemagick",
    name: "ImageMagick",
    // `convert` is ImageMagick 6's name. Windows ships an unrelated convert.exe, so
    // there only `magick` counts.
    bins: if cfg!(windows) {
        &["magick"]
    } else {
        &["magick", "convert"]
    },
    version_arg: "-version",
    unlocks: "HEIC/HEIF, SVG and AVIF input",
    homepage: "https://imagemagick.org/script/download.php",
    packages: Packages {
        brew: Some("imagemagick"),
        brew_cask: false,
        apt: Some("imagemagick"),
        dnf: Some("ImageMagick"),
        pacman: Some("imagemagick"),
        zypper: Some("ImageMagick"),
        apk: Some("imagemagick"),
        winget: Some("ImageMagick.ImageMagick"),
        scoop: Some("imagemagick"),
        choco: Some("imagemagick"),
    },
};

/// Every external tool, in the order `tfg doctor` lists them.
/// Optional: tfg writes .7z itself, but 7-Zip's encoder is faster and packs tighter.
pub static SEVENZIP: Tool = Tool {
    id: "7zip",
    name: "7-Zip",
    bins: &["7zz", "7z", "7za"],
    version_arg: "i",
    unlocks: "faster, smaller .7z archives (optional: tfg can write .7z without it)",
    homepage: "https://www.7-zip.org/download.html",
    packages: Packages {
        brew: Some("sevenzip"),
        brew_cask: false,
        apt: Some("7zip"),
        dnf: Some("p7zip-plugins"),
        pacman: Some("7zip"),
        zypper: Some("7zip"),
        apk: Some("7zip"),
        winget: Some("7zip.7zip"),
        scoop: Some("7zip"),
        choco: Some("7zip"),
    },
};

pub static TOOLS: &[&Tool] = &[&FFMPEG, &PANDOC, &LIBREOFFICE, &IMAGEMAGICK, &SEVENZIP];

impl Tool {
    /// Speed-ups are tools tfg can do without; nothing needs them to convert.
    pub fn is_speedup(&self) -> bool {
        self.id == "7zip"
    }
}

pub fn by_id(id: &str) -> Option<&'static Tool> {
    TOOLS.iter().copied().find(|t| t.id == id)
}

/// Where a tool was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
}

impl Tool {
    /// The env var that points Transfigure at a specific executable, e.g. `TFG_FFMPEG`.
    pub fn env_var(&self) -> String {
        format!("TFG_{}", self.id.to_ascii_uppercase())
    }

    /// Look for the tool: `TFG_<ID>` first, then `PATH`, then well-known install folders.
    pub fn find(&self) -> Option<Found> {
        if let Some(p) = std::env::var_os(self.env_var()) {
            let p = PathBuf::from(p);
            // An empty or missing override hides the tool (handy for testing the prompt).
            return is_executable(&p).then_some(Found { path: p });
        }
        let path = tool_search_path();
        for bin in self.bins {
            if let Some(p) = search_path(bin, &path) {
                return Some(Found { path: p });
            }
        }
        if std::env::var_os("TFG_TOOLS_PATH").is_some() {
            return None;
        }
        self.extra_locations()
            .into_iter()
            .find(|p| is_executable(p))
            .map(|path| Found { path })
    }

    fn extra_locations(&self) -> Vec<PathBuf> {
        let mut v = Vec::new();
        if self.id == "libreoffice" {
            if cfg!(target_os = "macos") {
                v.push("/Applications/LibreOffice.app/Contents/MacOS/soffice".into());
            }
            if cfg!(windows) {
                for var in ["ProgramFiles", "ProgramFiles(x86)"] {
                    if let Some(pf) = std::env::var_os(var) {
                        v.push(PathBuf::from(pf).join("LibreOffice\\program\\soffice.exe"));
                    }
                }
            }
        }
        // 7-Zip's Windows installer doesn't add itself to PATH.
        if self.id == "7zip" && cfg!(windows) {
            for var in ["ProgramFiles", "ProgramFiles(x86)"] {
                if let Some(pf) = std::env::var_os(var) {
                    v.push(PathBuf::from(pf).join("7-Zip\\7z.exe"));
                }
            }
        }
        if cfg!(target_os = "macos") {
            // Homebrew isn't always on PATH for GUI-launched terminals.
            for prefix in ["/opt/homebrew/bin", "/usr/local/bin"] {
                for bin in self.bins {
                    v.push(Path::new(prefix).join(bin));
                }
            }
        }
        v
    }

    /// First line of `<tool> <version_arg>`, trimmed to the version-ish part.
    pub fn version(&self, found: &Found) -> Option<String> {
        let out = Command::new(&found.path)
            .arg(self.version_arg)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().find(|l| !l.trim().is_empty())?;
        Some(
            line.split_whitespace()
                // A version: starts with a digit and has a dot ("7-Zip" is a name, "26.06" isn't).
                .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()) && w.contains('.'))
                .unwrap_or(line.trim())
                .trim_end_matches(',')
                .to_string(),
        )
    }

    /// How to install this tool on this machine, if a known package manager is present.
    pub fn install_command(&self) -> Option<InstallCommand> {
        let path = tool_search_path();
        install_command_with(self, &|bin| search_path(bin, &path))
    }
}

/// Where to look for tools and package managers: `TFG_TOOLS_PATH` if set (it replaces
/// `PATH` and the well-known folders; used by tests), otherwise `PATH`.
fn tool_search_path() -> OsString {
    std::env::var_os("TFG_TOOLS_PATH")
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default()
}

fn is_executable(p: &Path) -> bool {
    match std::fs::metadata(p) {
        Ok(m) if m.is_file() => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                m.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                true
            }
        }
        _ => false,
    }
}

/// Find `bin` on a `PATH`-style list, adding `.exe`/`.cmd`/`.bat` on Windows.
pub fn search_path(bin: &str, path: &OsString) -> Option<PathBuf> {
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(path) {
        for ext in exts {
            let p = dir.join(format!("{bin}{ext}"));
            if is_executable(&p) {
                return Some(p);
            }
        }
    }
    None
}

/// A command that installs a tool. Run directly, never through a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallCommand {
    /// The package manager, e.g. `"brew"`.
    pub manager: &'static str,
    /// The program as shown to the user (`brew`, `sudo`).
    pub program: String,
    pub args: Vec<String>,
    /// The exact executable to run: the one found on the tool search path, so tfg never
    /// runs a different package manager from the one it showed.
    pub exe: PathBuf,
}

impl InstallCommand {
    /// Whether the command asks for an administrator password (`sudo …`).
    pub fn needs_sudo(&self) -> bool {
        self.program == "sudo"
    }

    /// Run it with the terminal attached, so the user sees progress and password prompts.
    pub fn run(&self) -> std::io::Result<bool> {
        let status = Command::new(&self.exe).args(&self.args).status()?;
        Ok(status.success())
    }
}

impl fmt::Display for InstallCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.program)?;
        for (i, a) in self.args.iter().enumerate() {
            // Show `sudo apt-get …`, not the full path tfg will run.
            let a = if i == 0 && self.needs_sudo() {
                self.manager
            } else {
                a.as_str()
            };
            if a.contains(' ') {
                write!(f, " \"{a}\"")?;
            } else {
                write!(f, " {a}")?;
            }
        }
        Ok(())
    }
}

/// Pick an install command given a way to locate package managers (testable).
pub fn install_command_with(
    tool: &Tool,
    locate: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<InstallCommand> {
    let p = &tool.packages;
    let has = |bin: &str| locate(bin).is_some();
    let cmd = |manager: &'static str, program: &str, args: &[&str]| InstallCommand {
        manager,
        program: program.to_string(),
        args: args.iter().map(|s| s.to_string()).collect(),
        exe: locate(program).unwrap_or_else(|| PathBuf::from(program)),
    };
    let sudo = |manager: &'static str, args: &[&str]| {
        let mut full = vec![manager];
        full.extend_from_slice(args);
        let mut c = cmd(manager, "sudo", &full);
        // sudo resolves the manager itself; pass the path we found so it's the same one.
        if let Some(m) = locate(manager) {
            c.args[0] = m.to_string_lossy().into_owned();
        }
        c
    };
    if cfg!(windows) {
        if let (Some(id), true) = (p.winget, has("winget")) {
            return Some(cmd(
                "winget",
                "winget",
                &[
                    "install",
                    "--id",
                    id,
                    "--exact",
                    "--accept-source-agreements",
                    "--accept-package-agreements",
                ],
            ));
        }
        // Bucket-qualified names (`extras/libreoffice`) need that bucket added first.
        if let (Some(pkg), true) = (p.scoop, has("scoop")) {
            return Some(cmd("scoop", "scoop", &["install", pkg]));
        }
        if let (Some(pkg), true) = (p.choco, has("choco")) {
            return Some(cmd("choco", "choco", &["install", pkg, "-y"]));
        }
        return None;
    }
    if let (Some(pkg), true) = (p.brew, has("brew")) {
        return Some(if p.brew_cask {
            cmd("brew", "brew", &["install", "--cask", pkg])
        } else {
            cmd("brew", "brew", &["install", pkg])
        });
    }
    if cfg!(target_os = "linux") {
        if let (Some(pkg), true) = (p.apt, has("apt-get")) {
            return Some(sudo("apt-get", &["install", "-y", pkg]));
        }
        if let (Some(pkg), true) = (p.dnf, has("dnf")) {
            return Some(sudo("dnf", &["install", "-y", pkg]));
        }
        if let (Some(pkg), true) = (p.pacman, has("pacman")) {
            return Some(sudo("pacman", &["-S", "--noconfirm", pkg]));
        }
        if let (Some(pkg), true) = (p.zypper, has("zypper")) {
            return Some(sudo("zypper", &["install", "-y", pkg]));
        }
        if let (Some(pkg), true) = (p.apk, has("apk")) {
            return Some(sudo("apk", &["add", pkg]));
        }
    }
    None
}

/// Which tools are present right now.
#[derive(Debug, Clone, Default)]
pub struct Available {
    found: Vec<(&'static str, Found)>,
}

impl Available {
    /// Look for every tool.
    pub fn detect() -> Self {
        Self {
            found: TOOLS
                .iter()
                .filter_map(|t| t.find().map(|f| (t.id, f)))
                .collect(),
        }
    }

    /// Pretend no tools exist.
    pub fn none() -> Self {
        Self::default()
    }

    /// Pretend every tool exists at its bare name (for working out what *could* be done).
    pub fn all() -> Self {
        Self {
            found: TOOLS
                .iter()
                .map(|t| {
                    (
                        t.id,
                        Found {
                            path: PathBuf::from(t.bins[0]),
                        },
                    )
                })
                .collect(),
        }
    }

    pub fn get(&self, id: &str) -> Option<&Found> {
        self.found.iter().find(|(i, _)| *i == id).map(|(_, f)| f)
    }

    pub fn has(&self, id: &str) -> bool {
        self.get(id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_commands_per_manager() {
        if cfg!(windows) {
            let c = install_command_with(&FFMPEG, &|b| (b == "winget").then(|| PathBuf::from(b)))
                .unwrap();
            assert_eq!(c.program, "winget");
            assert!(c.args.contains(&"Gyan.FFmpeg".to_string()));
            let c = install_command_with(&PANDOC, &|b| (b == "scoop").then(|| PathBuf::from(b)))
                .unwrap();
            assert_eq!(c.to_string(), "scoop install pandoc");
            return;
        }
        let c = install_command_with(&FFMPEG, &|b| {
            (b == "brew").then(|| PathBuf::from("/x/brew"))
        })
        .unwrap();
        assert_eq!(c.to_string(), "brew install ffmpeg");
        assert_eq!(
            c.exe,
            PathBuf::from("/x/brew"),
            "runs the brew it found, not one on PATH"
        );
        assert!(!c.needs_sudo());
        let c = install_command_with(&LIBREOFFICE, &|b| {
            (b == "brew").then(|| PathBuf::from("/x/brew"))
        })
        .unwrap();
        assert_eq!(c.to_string(), "brew install --cask libreoffice");
        if cfg!(target_os = "linux") {
            let c = install_command_with(&PANDOC, &|b| {
                matches!(b, "apt-get" | "sudo").then(|| PathBuf::from(format!("/usr/bin/{b}")))
            })
            .unwrap();
            assert_eq!(c.to_string(), "sudo apt-get install -y pandoc");
            assert!(c.needs_sudo());
            assert_eq!(c.args[0], "/usr/bin/apt-get");
            let c = install_command_with(&IMAGEMAGICK, &|b| {
                matches!(b, "dnf" | "sudo").then(|| PathBuf::from(format!("/usr/bin/{b}")))
            })
            .unwrap();
            assert_eq!(c.to_string(), "sudo dnf install -y ImageMagick");
        }
        assert!(install_command_with(&FFMPEG, &|_| None).is_none());
    }

    #[test]
    fn path_search_and_version_parsing() {
        let d = tempfile::tempdir().unwrap();
        let fake = d
            .path()
            .join(if cfg!(windows) { "fake.exe" } else { "fake" });
        std::fs::write(&fake, "#!/bin/sh\necho 'fake version 9.9.1'\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // A tool only this test uses, so parallel tests don't race on the variable.
        let tool = Tool {
            id: "faketool",
            name: "Fake",
            bins: &["definitely-not-installed-xyz"],
            version_arg: "--version",
            unlocks: "",
            homepage: "",
            packages: Packages::default(),
        };
        assert!(tool.find().is_none());
        // `set_var` is unsafe in edition 2024, so check the PATH search directly.
        let path = OsString::from(d.path());
        assert_eq!(search_path("fake", &path), Some(fake.clone()));
        if cfg!(unix) {
            let v = tool.version(&Found { path: fake }).unwrap();
            assert_eq!(v, "9.9.1");
        }
    }

    #[test]
    fn every_tool_has_a_package_somewhere() {
        for t in TOOLS {
            assert!(
                t.packages.brew.is_some() && t.packages.winget.is_some(),
                "{}",
                t.id
            );
            assert!(by_id(t.id).is_some());
        }
    }
}
