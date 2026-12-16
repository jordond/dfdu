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
