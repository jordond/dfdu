use super::*;

/// The template with every key in force.
fn uncommented() -> String {
    let key = |l: &str| {
        let l = l.strip_prefix("# ")?;
        let (name, _) = l.split_once(" = ")?;
        let is_key = name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        is_key.then(|| l.to_owned())
    };
    (TEMPLATE.lines())
        .map(|l| key(l).unwrap_or_else(|| l.to_owned()) + "\n")
        .collect()
}

#[test]
fn the_template_changes_nothing_and_shows_every_key_at_its_default() {
    assert_eq!(Config::parse(TEMPLATE), Ok(Config::default()));
    let all = Config::parse(&uncommented()).expect("the template's keys are valid");
    for e in all.entries() {
        assert_eq!(e.value.as_deref(), Some(e.default), "{}", e.key);
    }
    for e in Config::default().entries() {
        assert_eq!(e.value, None, "{}", e.key);
    }
    // What the template calls the defaults is how a browser starts without a file.
    let (said, built_in) = (Defaults::of(&all.browse), Defaults::default());
    assert_eq!(said.size_mode, built_in.size_mode);
    assert_eq!(said.sort, SortSpec::default());
    assert_eq!(said.hide_hidden, built_in.hide_hidden);
    assert_eq!(said.dupes_min_size, crate::dupes::min_size());
}

#[test]
fn what_is_wrong_is_reported_with_its_line() {
    let err = |text: &str| Config::parse(text).expect_err(text);
    let (line, why) = err("[browse]\nsort = \"name\"\nread_only = true\n");
    assert_eq!(line, Some(3));
    assert!(
        why.contains("read_only") && why.contains("read-only"),
        "{why}"
    );
    assert_eq!(err("[scan]\ncross-mounts = \"yes\"\n").0, Some(2));
    assert_eq!(err("[browse]\nconfirm-delete = \"never\"\n").0, Some(2));
    let (_, why) = err("[browse]\ndupes-min-size = \"big\"\n");
    assert!(why.contains("`big` is not a size"), "{why}");
    assert_eq!(err("[scan\n").0, Some(1));
    // Never settings: deleting without being asked.
    assert!(Config::parse("[clean]\nyes = true\n").is_err());
}

#[test]
fn a_missing_file_is_empty_unless_it_was_named() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let path = tmp.path().join("config.toml");
    assert_eq!(load_from(&path, false), Ok(Config::default()));
    let e = load_from(&path, true).expect_err("named").to_string();
    assert!(e.contains("config.toml"), "{e}");

    std::fs::write(&path, "[scan]\ncross-mounts = true\n").expect("write");
    let c = load_from(&path, false).expect("read");
    assert_eq!(c.scan.cross_mounts, Some(true));
    std::fs::write(&path, "[scan]\n\ncross = true\n").expect("write");
    let e = load_from(&path, false)
        .expect_err("a wrong key")
        .to_string();
    assert!(e.contains("config.toml:3: "), "{e}");
    assert!(load_from(tmp.path(), false).is_err(), "a directory");
}

#[test]
fn a_file_too_long_is_refused_rather_than_cut() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let path = tmp.path().join("config.toml");
    let pad = "#".repeat(usize::try_from(MAX_LEN).expect("fits"));
    std::fs::write(&path, format!("{pad}\n[browse]\nread-only = true\n")).expect("write");
    let e = Config::read(&path).expect_err("too long").to_string();
    assert!(e.contains("longer than 1 MiB"), "{e}");
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_looked_for_is_told_apart_from_a_wrong_one() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().expect("temp dir");
    let file = tmp.path().join("f");
    std::fs::write(&file, "").expect("write");
    // A file where the directory would be: there is no configuration.
    assert_eq!(
        load_from(&file.join("config.toml"), false),
        Ok(Config::default())
    );
    let path = tmp.path().join("bad.toml");
    std::fs::write(&path, "nonsense").expect("write");
    assert!(!load_from(&path, false).expect_err("wrong").unreachable());
    if dfdu_sys::is_privileged() {
        return; // Root looks anywhere.
    }
    let shut = tmp.path().join("shut");
    std::fs::create_dir(&shut).expect("mkdir");
    let mode = |m| std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(m));
    mode(0o000).expect("chmod");
    let r = load_from(&shut.join("config.toml"), false);
    let named = load_from(&shut.join("config.toml"), true);
    mode(0o700).expect("chmod");
    assert!(r.expect_err("not looked for").unreachable());
    assert!(!named.expect_err("named").unreachable());
}

#[test]
fn the_word_is_asked_for_once_only_when_the_file_says_so_and_never_as_root() {
    let b = |confirm_delete| Browse {
        confirm_delete,
        ..Browse::default()
    };
    let always = WordGate::always();
    let is_always = |d: Defaults| d.word.same(&always);
    assert!(is_always(Defaults::run_as(&b(None), false)));
    let set = Some(ConfirmDelete::Always);
    assert!(is_always(Defaults::run_as(&b(set), false)));
    let once = b(Some(ConfirmDelete::Once));
    assert!(!is_always(Defaults::run_as(&once, false)));
    assert!(is_always(Defaults::run_as(&once, true)));
}

#[test]
fn sizes_read_back_as_they_are_shown() {
    for n in [0, 1, 1000, 1 << 10, 1 << 20, 3 << 29, 5 << 40] {
        assert_eq!(parse_size(&size_text(n)), Some(n), "{}", size_text(n));
    }
    assert_eq!(size_text(1 << 20), "1M");
}

#[test]
fn a_browser_starts_as_the_file_says() {
    let text = "[browse]\nsize = \"apparent\"\nsort = \"name\"\nhidden = false\n\
                dupes-min-size = \"10M\"\n";
    let c = Config::parse(text).expect("valid");
    let mut s = SessionState::new(std::time::Instant::now());
    Defaults::of(&c.browse).apply(&mut s);
    assert_eq!(s.size_mode, SizeMode::Apparent);
    assert_eq!(s.sort, SortSpec::for_key(SortKey::Name));
    assert!(s.hide_hidden);
    assert_eq!(s.dupes.min_size, 10 << 20);
}
