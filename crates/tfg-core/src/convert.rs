//! Converters, options and the engine that runs a route.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::format::Format;
use crate::graph::{Edge, Graph, Route};

/// Error type returned by converters. Anything that implements `std::error::Error` works.
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Quality preset, mapped by each backend to its own settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Low,
    #[default]
    Balanced,
    High,
    Lossless,
}

impl Quality {
    /// A 0–100 knob for backends with a single quality setting (JPEG, AVIF).
    pub fn percent(self) -> u8 {
        match self {
            Quality::Low => 60,
            Quality::Balanced => 82,
            Quality::High => 92,
            Quality::Lossless => 100,
        }
    }

    /// Pick one of four values for low/balanced/high/lossless.
    pub fn pick<T>(self, low: T, balanced: T, high: T, lossless: T) -> T {
        match self {
            Quality::Low => low,
            Quality::Balanced => balanced,
            Quality::High => high,
            Quality::Lossless => lossless,
        }
    }
}

impl fmt::Display for Quality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Quality::Low => "low",
            Quality::Balanced => "balanced",
            Quality::High => "high",
            Quality::Lossless => "lossless",
        })
    }
}

impl FromStr for Quality {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "low" => Ok(Quality::Low),
            "balanced" | "default" | "medium" => Ok(Quality::Balanced),
            "high" => Ok(Quality::High),
            "lossless" | "max" => Ok(Quality::Lossless),
            other => Err(format!(
                "unknown quality `{other}` (use low, balanced, high or lossless)"
            )),
        }
    }
}

/// Settings passed to every conversion step.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub quality: Quality,
}

/// A direct conversion a converter offers. The engine turns these into graph edges.
#[derive(Debug, Clone)]
pub struct EdgeSpec {
    pub from: &'static str,
    pub to: &'static str,
    pub cost: u32,
    pub lossy: bool,
    pub note: Option<&'static str>,
}

impl EdgeSpec {
    pub fn new(from: &'static str, to: &'static str, cost: u32) -> Self {
        Self {
            from,
            to,
            cost,
            lossy: false,
            note: None,
        }
    }
    pub fn lossy(mut self) -> Self {
        self.lossy = true;
        self
    }
    pub fn note(mut self, note: &'static str) -> Self {
        self.note = Some(note);
        self
    }
}

/// A backend that can perform some direct conversions.
pub trait Converter: Send + Sync {
    /// Backend name shown to users, e.g. `"images"`.
    fn name(&self) -> &'static str;
    /// The direct conversions this backend offers.
    fn edges(&self) -> Vec<EdgeSpec>;
    /// Convert `input` (in format `from`) to `output` (in format `to`).
    ///
    /// `output` does not exist yet. For [`Format::is_directory`] targets the converter
    /// creates the folder.
    fn convert(
        &self,
        from: &Format,
        to: &Format,
        input: &Path,
        output: &Path,
        opts: &Options,
    ) -> Result<(), BoxError>;
}

/// Why a conversion failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{backend} couldn't convert {from} → {to}: {source}")]
    Step {
        backend: &'static str,
        from: &'static str,
        to: &'static str,
        #[source]
        source: BoxError,
    },
    #[error("no way to convert {from} to {to}{hint}")]
    NoRoute {
        from: &'static str,
        to: &'static str,
        hint: String,
    },
}

/// Holds the registered converters and the graph built from them.
pub struct Engine {
    converters: Vec<Box<dyn Converter>>,
    graph: Graph,
}

impl Engine {
    pub fn new(converters: Vec<Box<dyn Converter>>) -> Self {
        let mut graph = Graph::new();
        for (i, c) in converters.iter().enumerate() {
            for spec in c.edges() {
                // Every edge must reference a known format; a typo is a programming error.
                Format::by_id(spec.from);
                Format::by_id(spec.to);
                graph.add(Edge {
                    from: spec.from,
                    to: spec.to,
                    cost: spec.cost,
                    lossy: spec.lossy,
                    backend: c.name(),
                    note: spec.note,
                    converter: i,
                });
            }
        }
        Self { converters, graph }
    }

    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    pub fn backends(&self) -> Vec<&'static str> {
        self.converters.iter().map(|c| c.name()).collect()
    }

    /// Find a route, or explain why there isn't one.
    pub fn route(&self, from: &'static Format, to: &'static Format) -> Result<Route, Error> {
        self.graph.route(from, to).ok_or_else(|| Error::NoRoute {
            from: from.id,
            to: to.id,
            hint: no_route_hint(&self.graph, from, to),
        })
    }

    /// Run every step of `route`, writing the final result to `output` (which must not
    /// exist). Intermediate files go in a temporary folder that is removed afterwards.
    pub fn run(
        &self,
        route: &Route,
        input: &Path,
        output: &Path,
        opts: &Options,
        on_step: &dyn Fn(usize, &Edge),
    ) -> Result<(), Error> {
        let scratch = tempfile::Builder::new().prefix("tfg-work-").tempdir()?;
        let mut current: PathBuf = input.to_path_buf();
        for (i, edge) in route.steps.iter().enumerate() {
            on_step(i, edge);
            let last = i + 1 == route.steps.len();
            let to = Format::by_id(edge.to);
            let next = if last {
                output.to_path_buf()
            } else if to.is_directory() {
                scratch.path().join(format!("step{i}"))
            } else {
                scratch
                    .path()
                    .join(format!("step{i}.{}", to.primary_extension()))
            };
            self.converters[edge.converter]
                .convert(Format::by_id(edge.from), to, &current, &next, opts)
                .map_err(|source| Error::Step {
                    backend: edge.backend,
                    from: edge.from,
                    to: edge.to,
                    source,
                })?;
            current = next;
        }
        Ok(())
    }
}

fn no_route_hint(graph: &Graph, from: &Format, to: &Format) -> String {
    use crate::format::Category::*;
    if from.id == to.id {
        return " (it's already in that format)".into();
    }
    let external = |f: &Format| {
        matches!(f.category, Audio | Video | Document) || matches!(f.id, "heic" | "svg")
    };
    if external(from) || external(to) {
        return " here. Audio, video, document, HEIC and SVG conversions use ffmpeg, pandoc, \
                 LibreOffice or ImageMagick; run `tfg doctor` to see which are installed"
            .into();
    }
    if !graph.can_read(from.id) {
        return format!(" ({} can't be read yet)", from.name);
    }
    if !graph.can_write(to.id) {
        return format!(" ({} can't be written yet)", to.name);
    }
    if from.category != to.category {
        return format!(
            " ({} and {} are different kinds of file)",
            from.category.label().to_lowercase(),
            to.category.label().to_lowercase()
        );
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Copies bytes and appends `→to` so the chain is visible in the output.
    struct Tagger(AtomicUsize);

    impl Converter for Tagger {
        fn name(&self) -> &'static str {
            "tagger"
        }
        fn edges(&self) -> Vec<EdgeSpec> {
            vec![
                EdgeSpec::new("json", "yaml", 5),
                EdgeSpec::new("yaml", "toml", 5),
                EdgeSpec::new("toml", "csv", 30).lossy(),
            ]
        }
        fn convert(
            &self,
            _from: &Format,
            to: &Format,
            input: &Path,
            output: &Path,
            _opts: &Options,
        ) -> Result<(), BoxError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let mut s = std::fs::read_to_string(input)?;
            s.push_str(&format!("→{}", to.id));
            std::fs::write(output, s)?;
            Ok(())
        }
    }

    #[test]
    fn runs_multi_step_route_through_scratch_files() {
        let engine = Engine::new(vec![Box::new(Tagger(AtomicUsize::new(0)))]);
        let route = engine
            .route(Format::by_id("json"), Format::by_id("csv"))
            .unwrap();
        assert_eq!(route.describe(), "json → yaml → toml → csv");
        assert!(route.is_lossy());

        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in.json");
        let output = dir.path().join("out.csv");
        std::fs::write(&input, "start").unwrap();
        let steps = std::sync::Mutex::new(Vec::new());
        engine
            .run(&route, &input, &output, &Options::default(), &|i, e| {
                steps.lock().unwrap().push((i, e.to));
            })
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&output).unwrap(),
            "start→yaml→toml→csv"
        );
        assert_eq!(steps.into_inner().unwrap().len(), 3);
    }

    #[test]
    fn missing_route_explains_external_tools() {
        let engine = Engine::new(vec![Box::new(Tagger(AtomicUsize::new(0)))]);
        let err = engine
            .route(Format::by_id("mp4"), Format::by_id("gif"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("tfg doctor"), "{err}");
    }

    #[test]
    fn quality_parses() {
        assert_eq!("HIGH".parse::<Quality>().unwrap(), Quality::High);
        assert!("ultra".parse::<Quality>().is_err());
        assert_eq!(Quality::Lossless.to_string(), "lossless");
    }
}
