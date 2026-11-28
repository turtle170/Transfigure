//! User preferences in `config.toml`, created with defaults on first run.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::convert::Quality;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Quality preset: low, balanced, high or lossless.
    pub quality: Quality,
    /// Parallel jobs. 0 means one per CPU core.
    pub jobs: usize,
    pub output: OutputConfig,
    pub metadata: MetadataConfig,
    pub tools: ToolsConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    /// Folder for outputs. Empty means "next to the input".
    pub dir: String,
    /// Replace existing files. When false, outputs get " (1)", " (2)" … instead.
    pub overwrite: bool,
    /// Default format for `tfg compress`.
    pub compress_format: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MetadataConfig {
    /// Keep metadata such as EXIF when the target format supports it.
    pub keep: bool,
    /// Always remove GPS location, even when keeping other metadata.
    pub strip_gps: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ToolsConfig {
    /// Look for ffmpeg, pandoc, LibreOffice and ImageMagick on PATH (milestone M3).
    pub auto_detect: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            quality: Quality::Balanced,
            jobs: 0,
            output: OutputConfig::default(),
            metadata: MetadataConfig::default(),
            tools: ToolsConfig::default(),
        }
    }
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            dir: String::new(),
            overwrite: false,
            compress_format: "zip".into(),
        }
    }
}

impl Default for MetadataConfig {
    fn default() -> Self {
        Self {
            keep: true,
            strip_gps: true,
        }
    }
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self { auto_detect: true }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("couldn't read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("couldn't write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} isn't valid: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("unknown setting `{0}` (run `tfg config` to see them all)")]
    UnknownKey(String),
    #[error("`{key}` can't be set to `{value}`: {message}")]
    BadValue {
        key: String,
        value: String,
        message: String,
    },
}

const HEADER: &str = "\
# Transfigure settings. Edit freely, or use `tfg config set <key> <value>`.
# quality: low | balanced | high | lossless   jobs: 0 = one per CPU core
# output.dir: empty = next to the input       output.overwrite: false = add \" (1)\"

";

/// The folder holding `config.toml`.
///
/// `$TFG_CONFIG_DIR` if set; on Windows `%APPDATA%\Transfigure`; elsewhere
/// `$XDG_CONFIG_HOME/transfigure` or `~/.config/transfigure`.
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("TFG_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(d);
    }
    if cfg!(windows)
        && let Some(appdata) = std::env::var_os("APPDATA")
    {
        return PathBuf::from(appdata).join("Transfigure");
    }
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(x).join("transfigure");
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("transfigure")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

impl Config {
    /// Load the config, creating it with defaults if it doesn't exist.
    /// Returns the config and whether it was just created.
    pub fn load_or_init(path: &Path) -> Result<(Config, bool), ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok((Self::parse(&text, path)?, false)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let cfg = Config::default();
                cfg.save(path)?;
                Ok((cfg, true))
            }
            Err(source) => Err(ConfigError::Read {
                path: path.into(),
                source,
            }),
        }
    }

    fn parse(text: &str, path: &Path) -> Result<Config, ConfigError> {
        toml::from_str(text).map_err(|e| ConfigError::Parse {
            path: path.into(),
            message: e.message().to_string(),
        })
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let write_err = |source| ConfigError::Write {
            path: path.into(),
            source,
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(write_err)?;
        }
        let body = toml::to_string_pretty(self).expect("config serialises");
        std::fs::write(path, format!("{HEADER}{body}")).map_err(write_err)
    }

    /// Every setting as `(dotted.key, value)` pairs.
    pub fn entries(&self) -> Vec<(String, String)> {
        let table = toml::Table::try_from(self).expect("config serialises");
        let mut out = Vec::new();
        flatten("", &toml::Value::Table(table), &mut out);
        out
    }

    pub fn get(&self, key: &str) -> Result<String, ConfigError> {
        self.entries()
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .ok_or_else(|| ConfigError::UnknownKey(key.into()))
    }

    /// Set a dotted key from a string, validating the result.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), ConfigError> {
        let mut table = toml::Table::try_from(&*self).expect("config serialises");
        let (parents, leaf) = match key.rsplit_once('.') {
            Some((p, l)) => (p.split('.').collect::<Vec<_>>(), l),
            None => (Vec::new(), key),
        };
        let mut cur = &mut table;
        for p in parents {
            cur = cur
                .get_mut(p)
                .and_then(|v| v.as_table_mut())
                .ok_or_else(|| ConfigError::UnknownKey(key.into()))?;
        }
        let old = cur
            .get(leaf)
            .ok_or_else(|| ConfigError::UnknownKey(key.into()))?;
        let bad = |message: String| ConfigError::BadValue {
            key: key.into(),
            value: value.into(),
            message,
        };
        let new = match old {
            toml::Value::Boolean(_) => match value.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => toml::Value::Boolean(true),
                "false" | "no" | "off" | "0" => toml::Value::Boolean(false),
                _ => return Err(bad("expected true or false".into())),
            },
            toml::Value::Integer(_) => toml::Value::Integer(
                value
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n >= 0)
                    .ok_or_else(|| bad("expected a whole number ≥ 0".into()))?,
            ),
            _ => toml::Value::String(value.into()),
        };
        cur.insert(leaf.into(), new);
        *self = toml::Value::Table(table)
            .try_into()
            .map_err(|e: toml::de::Error| bad(e.message().to_string()))?;
        Ok(())
    }

    /// Parallel jobs to actually use.
    pub fn effective_jobs(&self) -> usize {
        if self.jobs == 0 {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        } else {
            self.jobs
        }
    }
}

fn flatten(prefix: &str, v: &toml::Value, out: &mut Vec<(String, String)>) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, v, out);
            }
        }
        toml::Value::String(s) => out.push((prefix.into(), s.clone())),
        other => out.push((prefix.into(), other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_writes_defaults_then_reloads() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/config.toml");
        let (cfg, created) = Config::load_or_init(&p).unwrap();
        assert!(created);
        assert_eq!(cfg, Config::default());
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("# Transfigure settings"));
        let (again, created) = Config::load_or_init(&p).unwrap();
        assert!(!created);
        assert_eq!(again, cfg);
    }

    #[test]
    fn defaults_match_the_plan() {
        let c = Config::default();
        assert_eq!(c.quality, Quality::Balanced);
        assert!(!c.output.overwrite);
        assert!(c.output.dir.is_empty());
        assert!(c.metadata.keep && c.metadata.strip_gps);
        assert!(c.effective_jobs() >= 1);
    }

    #[test]
    fn get_and_set_dotted_keys() {
        let mut c = Config::default();
        assert_eq!(c.get("quality").unwrap(), "balanced");
        c.set("quality", "high").unwrap();
        assert_eq!(c.quality, Quality::High);
        c.set("output.overwrite", "yes").unwrap();
        assert!(c.output.overwrite);
        c.set("jobs", "4").unwrap();
        assert_eq!(c.effective_jobs(), 4);
        assert!(matches!(
            c.set("jobs", "-1"),
            Err(ConfigError::BadValue { .. })
        ));
        assert!(matches!(
            c.set("quality", "ultra"),
            Err(ConfigError::BadValue { .. })
        ));
        assert!(matches!(
            c.set("nope", "1"),
            Err(ConfigError::UnknownKey(_))
        ));
        assert!(matches!(
            c.set("output.nope", "1"),
            Err(ConfigError::UnknownKey(_))
        ));
    }

    #[test]
    fn rejects_unknown_fields_in_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "qualty = \"high\"\n").unwrap();
        assert!(matches!(
            Config::load_or_init(&p),
            Err(ConfigError::Parse { .. })
        ));
    }
}
