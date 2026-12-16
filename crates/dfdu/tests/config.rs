//! `dfdu config`, and the configuration file read by the other commands.

mod common;

use std::fs;
use std::path::Path;
use std::process::Output;

use common::{bin_in, ok, shared_state};

/// Runs `dfdu args` with the configuration file `file`.
fn with(file: &Path, args: &[&str]) -> Output {
    bin_in(&shared_state())
        .env("DFDU_CONFIG", file)
        .args(args)
        .output()
        .unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn init_writes_the_template_and_never_replaces_a_file_unasked() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("new/dir/config.toml");
    let name = file.display().to_string();
    assert!(ok(with(&file, &["config", "init"])).contains(&name));
    let written = fs::read_to_string(&file).unwrap();
    assert_eq!(written, dfdu_session::config::TEMPLATE);
    assert_eq!(ok(with(&file, &["config", "path"])).trim(), name);

    fs::write(&file, "[scan]\ncross-mounts = true\n").unwrap();
    let again = with(&file, &["config", "init"]);
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("--force"), "{}", stderr(&again));
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "[scan]\ncross-mounts = true\n"
    );
    ok(with(&file, &["config", "init", "--force"]));
    assert_eq!(fs::read_to_string(&file).unwrap(), written);
}

#[test]
fn show_says_where_each_setting_comes_from() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("config.toml");
    fs::write(&file, "[scan]\ncross-mounts = true\n").unwrap();
    let line = |out: &str, key: &str| {
        let l = out.lines().find(|l| l.starts_with(key)).unwrap();
        l.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let out = ok(with(&file, &["config", "show"]));
    assert_eq!(line(&out, "cross-mounts"), "cross-mounts = true # file");
    assert_eq!(line(&out, "network"), "network = false # default");
    let out = ok(with(&file, &["config", "show", "--no-config"]));
    assert_eq!(line(&out, "cross-mounts"), "cross-mounts = false # default");
}

/// The mounts a snapshot says its scan entered.
fn entered(file: &Path, dir: &Path, flags: &[&str]) -> (bool, bool) {
    let snap = dir.with_extension("snap");
    let (dir, out) = (dir.to_str().unwrap(), snap.to_str().unwrap());
    ok(with(
        file,
        &[&["export", dir, "--snapshot", "-o", out], flags].concat(),
    ));
    let f = std::io::BufReader::new(fs::File::open(&snap).unwrap());
    let read = dfdu_store::snapshot::read(f, &dfdu_store::Limits::default()).unwrap();
    (read.header.cross_mounts, read.header.network)
}

#[test]
fn a_scan_enters_the_mounts_the_file_says_unless_a_flag_does_not() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("config.toml");
    fs::write(&file, "[scan]\ncross-mounts = true\nnetwork = true\n").unwrap();
    let dir = tmp.path().join("t");
    fs::create_dir(&dir).unwrap();
    assert_eq!(entered(&file, &dir, &[]), (true, true));
    assert_eq!(entered(&file, &dir, &["--no-network"]), (true, false));
    assert_eq!(entered(&file, &dir, &["-x"]), (false, false));
    assert_eq!(entered(&file, &dir, &["--no-config"]), (false, false));
}

#[test]
fn a_mistake_in_the_file_ends_the_command_and_no_config_gets_past_it() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("config.toml");
    let dir = tmp.path().join("t");
    fs::create_dir(&dir).unwrap();
    let dir = dir.to_str().unwrap();
    fs::write(&file, "[browse]\nread_only = true\n").unwrap();
    for args in [
        &["scan", dir][..],
        &["report", dir],
        &["clean", dir, "--yes"],
        &["config", "show"],
    ] {
        let out = with(&file, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let err = stderr(&out);
        assert!(
            err.contains("config.toml:2: ") && err.contains("read_only"),
            "{err}"
        );
    }
    ok(with(&file, &["scan", dir, "--no-config"]));
    // Also one in a part the command does not use.
    let bad = tmp.path().join("tui.toml");
    fs::write(&bad, "[tui]\ncolor = \"bogus\"\n").unwrap();
    let out = with(&bad, &["scan", dir]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("color: "), "{}", stderr(&out));
    ok(with(&file, &["config", "path"]));
    // A file named that is not there is a mistake too.
    let gone = with(&tmp.path().join("gone.toml"), &["scan", dir]);
    assert_eq!(gone.status.code(), Some(2));
}

#[test]
fn read_only_in_the_file_refuses_the_commands_that_delete() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("config.toml");
    fs::write(&file, "[browse]\nread-only = true\n").unwrap();
    let dir = tmp.path().join("t");
    fs::create_dir(&dir).unwrap();
    let dir = dir.to_str().unwrap();
    for args in [
        &["clean", dir, "--yes"][..],
        &["recover", "--finish", "1", "--yes"],
    ] {
        let out = with(&file, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(stderr(&out).contains("read-only is set in"), "{args:?}");
    }
    // Dry runs change nothing.
    ok(with(&file, &["clean", dir]));
    ok(with(&file, &["clean", dir, "--yes", "--no-config"]));
}
