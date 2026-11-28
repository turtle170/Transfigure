//! Finding files: the `@` search index, fuzzy matching and typed-path resolution.

use std::path::{Path, PathBuf};

/// Folders never worth searching.
const SKIP_DIRS: &[&str] = &["node_modules", "target", "__pycache__", "venv", ".venv"];
/// Stop indexing after this many entries so huge trees stay responsive.
pub const MAX_ENTRIES: usize = 20_000;
const MAX_DEPTH: usize = 8;

/// One searchable file or folder, relative to the search root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub rel: String,
    pub is_dir: bool,
}

/// Every file and folder under `root`, skipping hidden and build folders.
pub fn index(root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let walker = walkdir::WalkDir::new(root)
        .min_depth(1)
        .max_depth(MAX_DEPTH)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !(name.starts_with('.') || (e.file_type().is_dir() && SKIP_DIRS.contains(&&*name)))
        });
    for e in walker.flatten() {
        let Ok(rel) = e.path().strip_prefix(root) else {
            continue;
        };
        out.push(Entry {
            rel: rel.to_string_lossy().replace('\\', "/"),
            is_dir: e.file_type().is_dir(),
        });
        if out.len() >= MAX_ENTRIES {
            break;
        }
    }
    out
}

/// Fuzzy score of `query` against `candidate`, or `None` if it doesn't match.
///
/// Every query character must appear in order. Matches score more when they're
/// consecutive, start a word, or fall in the file name rather than the folder path.
pub fn score(query: &str, candidate: &str) -> Option<i64> {
    if query.is_empty() {
        return Some(-(candidate.len() as i64));
    }
    let cand: Vec<char> = candidate.chars().collect();
    let name_start = candidate
        .rfind('/')
        .map(|i| candidate[..=i].chars().count())
        .unwrap_or(0);
    let mut score = 0i64;
    let mut ci = 0;
    let mut prev: Option<usize> = None;
    for q in query.chars().filter(|c| !c.is_whitespace()) {
        let q = q.to_ascii_lowercase();
        let found = (ci..cand.len()).find(|&i| cand[i].to_ascii_lowercase() == q)?;
        score += 10;
        if prev.is_some_and(|p| p + 1 == found) {
            score += 15;
        }
        let boundary = found == 0 || matches!(cand[found - 1], '/' | '_' | '-' | '.' | ' ');
        if boundary {
            score += 12;
        }
        if found >= name_start {
            score += 8;
        }
        prev = Some(found);
        ci = found + 1;
    }
    // Prefer shorter paths among equal matches.
    Some(score * 100 - cand.len() as i64)
}

/// The best `limit` entries for `query`, best first.
pub fn search<'a>(entries: &'a [Entry], query: &str, limit: usize) -> Vec<&'a Entry> {
    let mut hits: Vec<(i64, &Entry)> = entries
        .iter()
        .filter_map(|e| score(query, &e.rel).map(|s| (s, e)))
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.rel.cmp(&b.1.rel)));
    hits.into_iter().take(limit).map(|(_, e)| e).collect()
}

/// Turn what the user typed or pasted into a path: strips quotes and the backslash
/// escapes terminals add when a file is dragged in, expands `~`, and resolves relative
/// paths against `cwd`.
pub fn resolve(input: &str, cwd: &Path) -> PathBuf {
    let mut s = input.trim().to_string();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s = s[1..s.len() - 1].to_string();
    } else if !cfg!(windows) {
        s = unescape(&s);
    }
    if let Some(rest) = s.strip_prefix("file://") {
        s = rest.to_string();
    }
    let p = if s == "~" || s.starts_with("~/") {
        match home() {
            Some(h) => h.join(s.trim_start_matches('~').trim_start_matches('/')),
            None => PathBuf::from(&s),
        }
    } else {
        PathBuf::from(&s)
    };
    if p.is_absolute() { p } else { cwd.join(p) }
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// `path` shown relative to `cwd` when it's inside it, with `~` for the home folder.
pub fn display(path: &Path, cwd: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(cwd)
        && !rel.as_os_str().is_empty()
    {
        return rel.display().to_string();
    }
    if let Some(h) = home()
        && let Ok(rel) = path.strip_prefix(&h)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsequence_required() {
        assert!(score("pht", "photo.png").is_some());
        assert!(score("xyz", "photo.png").is_none());
        assert!(score("PNG", "photo.png").is_some(), "case-insensitive");
    }

    #[test]
    fn file_name_beats_folder_match() {
        let in_name = score("data", "docs/data.json").unwrap();
        let in_folder = score("data", "data/other/x.json").unwrap();
        assert!(in_name > in_folder);
    }

    #[test]
    fn consecutive_beats_scattered() {
        assert!(score("site", "site.zip").unwrap() > score("site", "s_i_t_e.zip").unwrap());
    }

    #[test]
    fn search_orders_and_limits() {
        let entries: Vec<Entry> = ["a/notes.txt", "photo.png", "photos/old.png", "zzz"]
            .iter()
            .map(|r| Entry {
                rel: r.to_string(),
                is_dir: false,
            })
            .collect();
        let hits = search(&entries, "photo", 2);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].rel, "photo.png");
    }

    #[test]
    fn index_skips_hidden_and_build_dirs() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src")).unwrap();
        std::fs::create_dir_all(d.path().join(".git")).unwrap();
        std::fs::create_dir_all(d.path().join("target/debug")).unwrap();
        std::fs::write(d.path().join("src/main.rs"), "").unwrap();
        std::fs::write(d.path().join(".git/HEAD"), "").unwrap();
        std::fs::write(d.path().join("target/debug/x"), "").unwrap();
        let rels: Vec<String> = index(d.path()).into_iter().map(|e| e.rel).collect();
        assert_eq!(rels, ["src", "src/main.rs"]);
    }

    #[test]
    fn resolve_handles_drag_and_drop_forms() {
        let cwd = Path::new("/work");
        assert_eq!(resolve("photo.png", cwd), Path::new("/work/photo.png"));
        assert_eq!(resolve("  '/tmp/a b.png' ", cwd), Path::new("/tmp/a b.png"));
        assert_eq!(resolve("\"/tmp/a b.png\"", cwd), Path::new("/tmp/a b.png"));
        if !cfg!(windows) {
            assert_eq!(resolve("/tmp/a\\ b.png", cwd), Path::new("/tmp/a b.png"));
            assert_eq!(resolve("file:///tmp/x.png", cwd), Path::new("/tmp/x.png"));
        }
    }
}
