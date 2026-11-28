//! End-to-end checks that run the real `tfg` and `transfigure` binaries.

use std::process::{Command, Output};

fn run(bin: &str, args: &[&str]) -> Output {
    Command::new(bin).args(args).output().expect("binary runs")
}

fn tfg(args: &[&str]) -> Output {
    run(env!("CARGO_BIN_EXE_tfg"), args)
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn short_version_flag() {
    let o = tfg(&["-V"]);
    assert!(o.status.success());
    assert_eq!(
        stdout(&o).trim(),
        format!("tfg {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn long_version_shows_target_and_backends() {
    let o = tfg(&["--version"]);
    assert!(o.status.success());
    let s = stdout(&o);
    let first = s.lines().next().unwrap_or_default();
    assert!(
        first.starts_with(&format!("tfg {} (", env!("CARGO_PKG_VERSION"))),
        "got {s:?}"
    );
    assert!(!s.contains("tfg Transfigure"), "name duplicated: {s:?}");
    assert!(s.contains("backends: images, data, archives"), "got {s:?}");
}

#[test]
fn help_lists_every_command() {
    let o = tfg(&["--help"]);
    assert!(o.status.success());
    let s = stdout(&o);
    for cmd in [
        "compress", "extract", "info", "formats", "route", "config", "doctor",
    ] {
        assert!(s.contains(cmd), "help is missing `{cmd}`:\n{s}");
    }
}

#[test]
fn no_args_opens_tui_placeholder() {
    let o = tfg(&[]);
    assert!(o.status.success());
    assert!(stdout(&o).contains("terminal UI arrives in milestone M2"));
}

#[test]
fn unimplemented_commands_exit_3_with_issue_id() {
    for (args, issue) in [
        (vec!["doctor"], "TRA-22"),
        (vec!["formats"], "TRA-9"),
        (vec!["compress", "x", "--as", "zip"], "TRA-16"),
        (vec!["in.png", "out.jpg"], "TRA-13"),
    ] {
        let o = tfg(&args);
        assert_eq!(o.status.code(), Some(3), "args {args:?}");
        assert!(stderr(&o).contains(issue), "args {args:?}: {}", stderr(&o));
    }
}

#[test]
fn bad_flag_is_a_usage_error() {
    let o = tfg(&["--definitely-not-a-flag"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn transfigure_alias_matches_tfg() {
    let a = run(env!("CARGO_BIN_EXE_transfigure"), &["--version"]);
    let b = tfg(&["--version"]);
    assert!(a.status.success());
    assert_eq!(a.stdout, b.stdout);
}
