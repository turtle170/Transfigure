//! Jobs: output naming, atomic writes, parallel execution and progress events.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;

use crate::convert::{Engine, Error, Options};
use crate::format::Format;
use crate::graph::Route;

/// One conversion to perform.
#[derive(Debug, Clone)]
pub struct Job {
    pub input: PathBuf,
    pub output: PathBuf,
    pub from: &'static Format,
    pub to: &'static Format,
    pub route: Route,
}

/// Progress events, emitted from worker threads.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Started {
        job: usize,
    },
    Step {
        job: usize,
        step: usize,
        total: usize,
        from: &'static str,
        to: &'static str,
    },
    Finished {
        job: usize,
        output: PathBuf,
        bytes: u64,
    },
    Failed {
        job: usize,
        error: String,
    },
}

/// Where a job's output should go if the user didn't name it.
///
/// `photo.heic` + png → `photo.png`; `folder` + zip → `folder.zip`;
/// `backup.tar.gz` + directory → `backup`; `notes.txt` + gz → `notes.txt.gz`.
pub fn default_output(input: &Path, from: &Format, to: &Format, out_dir: Option<&Path>) -> PathBuf {
    let name = input
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".into());
    let stem = if from.is_directory() {
        name.as_str()
    } else {
        from.strip_extension(&name)
    };
    let file = if to.is_directory() {
        stem.to_string()
    } else {
        format!("{stem}.{}", to.primary_extension())
    };
    let dir = match out_dir {
        Some(d) => d.to_path_buf(),
        None => input
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")),
    };
    dir.join(file)
}

/// `out.png` → `out (1).png` → `out (2).png` …, keeping compound extensions together
/// (`a.tar.gz` → `a (1).tar.gz`). Returns `path` unchanged if it's free.
pub fn unique_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let parent = path.parent().unwrap_or(Path::new(""));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (stem, ext) = match Format::from_extension(path) {
        Some(f) => {
            let stem = f.strip_extension(&name);
            (stem.to_string(), name[stem.len()..].to_string())
        }
        None => match name.rfind('.') {
            Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
            _ => (name.clone(), String::new()),
        },
    };
    (1..)
        .map(|n| parent.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("an unused name exists")
}

// Partial outputs currently being written, so Ctrl+C can remove them.
static PARTIALS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn track(p: &Path) {
    PARTIALS.lock().unwrap().push(p.to_path_buf());
}

fn untrack(p: &Path) {
    PARTIALS.lock().unwrap().retain(|x| x != p);
}

/// Delete any half-written outputs. Call from a Ctrl+C handler before exiting.
pub fn cleanup_partials() {
    for p in PARTIALS.lock().unwrap().drain(..) {
        let _ = std::fs::remove_dir_all(&p);
    }
}

/// Produce `output` atomically: `write` fills a path inside a hidden temp folder next to
/// `output`, which is then renamed into place, so a crash or Ctrl+C never leaves a
/// half-written file under the real name. Returns the final path, which differs from
/// `output` (` (1)` …) when it already exists and `overwrite` is false.
pub fn write_atomically(
    output: &Path,
    overwrite: bool,
    write: impl FnOnce(&Path) -> Result<(), Error>,
) -> Result<PathBuf, Error> {
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".tfg-partial-")
        .tempdir_in(parent)?;
    track(staging.path());
    let staged = staging.path().join(output.file_name().unwrap_or_default());
    let result = write(&staged).and_then(|()| {
        let target = if overwrite {
            remove_existing(output)?;
            output.to_path_buf()
        } else {
            unique_path(output)
        };
        std::fs::rename(&staged, &target)?;
        Ok(target)
    });
    untrack(staging.path());
    result
}

/// Run one job's route, writing the output atomically.
pub fn run_job(
    engine: &Engine,
    job: &Job,
    opts: &Options,
    overwrite: bool,
    on_step: &dyn Fn(usize, usize, &'static str, &'static str),
) -> Result<PathBuf, Error> {
    let total = job.route.steps.len();
    write_atomically(&job.output, overwrite, |staged| {
        engine.run(&job.route, &job.input, staged, opts, &|i, e| {
            on_step(i, total, e.from, e.to)
        })
    })
}

fn remove_existing(p: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
        Ok(_) => std::fs::remove_file(p),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Size of a file, or the total size of a folder's files.
pub fn size_on_disk(p: &Path) -> u64 {
    match std::fs::metadata(p) {
        Ok(m) if m.is_file() => m.len(),
        Ok(m) if m.is_dir() => std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| size_on_disk(&e.path()))
            .sum(),
        _ => 0,
    }
}

/// Run jobs in parallel on `threads` workers. Results are in job order.
pub fn run_jobs(
    engine: &Engine,
    jobs: &[Job],
    opts: &Options,
    overwrite: bool,
    threads: usize,
    on_event: &(dyn Fn(Event) + Sync),
) -> Vec<Result<PathBuf, Error>> {
    use rayon::prelude::*;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .build()
        .expect("thread pool");
    pool.install(|| {
        jobs.par_iter()
            .enumerate()
            .map(|(i, job)| {
                on_event(Event::Started { job: i });
                let r = run_job(engine, job, opts, overwrite, &|step, total, from, to| {
                    on_event(Event::Step {
                        job: i,
                        step,
                        total,
                        from,
                        to,
                    })
                });
                match &r {
                    Ok(out) => on_event(Event::Finished {
                        job: i,
                        output: out.clone(),
                        bytes: size_on_disk(out),
                    }),
                    Err(e) => on_event(Event::Failed {
                        job: i,
                        error: e.to_string(),
                    }),
                }
                r
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: &str) -> &'static Format {
        Format::by_id(id)
    }

    #[test]
    fn default_output_names() {
        let p = Path::new("/x/photo.heic");
        assert_eq!(
            default_output(p, f("heic"), f("png"), None),
            Path::new("/x/photo.png")
        );
        assert_eq!(
            default_output(Path::new("/x/site"), f("directory"), f("zip"), None),
            Path::new("/x/site.zip")
        );
        assert_eq!(
            default_output(Path::new("/x/b.tar.gz"), f("tar.gz"), f("directory"), None),
            Path::new("/x/b")
        );
        assert_eq!(
            default_output(p, f("heic"), f("jpeg"), Some(Path::new("/out"))),
            Path::new("/out/photo.jpg")
        );
    }

    #[test]
    fn unique_path_counts_up_and_keeps_compound_ext() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.tar.gz");
        assert_eq!(unique_path(&a), a);
        std::fs::write(&a, "").unwrap();
        assert_eq!(unique_path(&a), d.path().join("a (1).tar.gz"));
        std::fs::write(d.path().join("a (1).tar.gz"), "").unwrap();
        assert_eq!(unique_path(&a), d.path().join("a (2).tar.gz"));

        let plain = d.path().join("notes");
        std::fs::create_dir(&plain).unwrap();
        assert_eq!(unique_path(&plain), d.path().join("notes (1)"));
    }
}
