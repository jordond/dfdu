//! The user's configuration file, `config.toml` ([`path`]): defaults for what the command line
//! does not say. Every key is optional. A flag wins over the file, and so does an environment
//! variable that sets the same thing. [`TEMPLATE`] is the file `dfdu config init` writes, with
//! every key at its default and commented out.
//!
//! A key that is unknown or has a wrong value is an error, not a warning: a misspelt
//! `read-only` must not leave deleting on.
//!
//! [`Defaults`] is what the file says about how a browser starts, for both front ends.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

use dfdu_engine::SizeMode;
use serde::{Deserialize, Deserializer};

use crate::confirm::WordGate;
use crate::order::{SortKey, SortSpec};
use crate::state::SessionState;

/// Names the configuration file to read instead of the default one; empty reads none.
pub const PATH_VAR: &str = "DFDU_CONFIG";

/// The file `dfdu config init` writes: every key, commented out, at its default.
pub const TEMPLATE: &str = include_str!("config/template.toml");

/// Longest file read: far more than every key with its comments.
const MAX_LEN: u64 = 1 << 20;

/// The configuration file; a key left out is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Config {
    pub scan: Scan,
    pub browse: Browse,
    pub tui: Tui,
}

/// `[scan]`: what every scan enters, except the one `dfdu clean` deletes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Scan {
    pub cross_mounts: Option<bool>,
    pub network: Option<bool>,
}

/// `[browse]`: the browser, in a terminal and in a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Browse {
    /// Nothing is deleted. `dfdu clean --yes` and `dfdu recover --yes` refuse as well.
    pub read_only: Option<bool>,
    pub confirm_delete: Option<ConfirmDelete>,
    pub size: Option<Size>,
    pub sort: Option<Sort>,
    /// Hidden files are listed.
    pub hidden: Option<bool>,
    pub history: Option<bool>,
    pub cache: Option<bool>,
    pub rules: Option<bool>,
    /// Smaller files are left out of the Duplicates view, in bytes.
    #[serde(deserialize_with = "size")]
    pub dupes_min_size: Option<u64>,
}

/// `[tui]`: the browser in a terminal. The names are checked by the front end that knows them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Tui {
    pub theme: Option<String>,
    pub color: Option<String>,
    pub bars: Option<String>,
    pub mouse: Option<bool>,
    pub columns: Option<Columns>,
    pub animations: Option<bool>,
}

/// When a permanent delete asks for the word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfirmDelete {
    /// Every time.
    #[default]
    Always,
    /// Until it was typed once; after that until the browser is closed, a delete only has to
    /// be confirmed.
    Once,
}

impl ConfirmDelete {
    pub const NAMES: [&str; 2] = ["always", "once"];

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "always" => Some(ConfirmDelete::Always),
            "once" => Some(ConfirmDelete::Once),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ConfirmDelete::Always => "always",
            ConfirmDelete::Once => "once",
        }
    }
}

/// Which size is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Size {
    /// Disk usage.
    #[default]
    Disk,
    Apparent,
}

/// What rows are sorted by, each in its usual direction ([`SortSpec::for_key`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    Size,
    Name,
    Items,
    Modified,
}

/// The optional columns of the terminal's list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Columns {
    /// Items and the change since the last scan.
    #[default]
    Items,
    /// Those and the modification date.
    Modified,
    /// Size and share only.
    None,
}

/// A size such as `100M`, `1.5GiB` or `500 KB`: `K`, `M`, `G` and `T` alone are binary units.
#[must_use]
pub fn parse_size(s: &str) -> Option<u64> {
    let t = s.trim();
    match t.strip_suffix(['K', 'M', 'G', 'T']) {
        Some(n) => dfdu_rules::parse_size(&format!("{n}{}iB", &t[n.len()..])),
        None => dfdu_rules::parse_size(t),
    }
}

fn size<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    let s = String::deserialize(d)?;
    let n = parse_size(&s).ok_or_else(|| {
        serde::de::Error::custom(format!("`{s}` is not a size (100M, 1.5GiB, 500KB)"))
    })?;
    Ok(Some(n))
}

/// Why the configuration file was not read: names the file, and the line when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    message: String,
    unreachable: bool,
}

impl Error {
    fn new(message: String) -> Self {
        Error {
            message,
            unreachable: false,
        }
    }

    /// The default file could not be looked for, so there may be none: a command that deletes
    /// nothing can go on without it.
    #[must_use]
    pub fn unreachable(&self) -> bool {
        self.unreachable
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl Config {
    /// The configuration `text` says.
    ///
    /// # Errors
    ///
    /// `text` is not TOML, or a key is unknown or has a wrong value: the line (from 1), when it
    /// is known, and what is wrong with it.
    pub fn parse(text: &str) -> Result<Config, (Option<usize>, String)> {
        toml::from_str(text).map_err(|e| {
            let line = e.span().map(|s| {
                let before = &text.as_bytes()[..s.start.min(text.len())];
                before.iter().filter(|&&b| b == b'\n').count() + 1
            });
            (line, e.message().trim().replace('\n', " "))
        })
    }

    /// The configuration in the file at `path`.
    ///
    /// # Errors
    ///
    /// As [`Config::parse`], or the file cannot be read.
    pub fn read(path: &Path) -> Result<Config, Error> {
        let shown = path.display();
        let mut text = String::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(MAX_LEN + 1).read_to_string(&mut text))
            .map_err(|e| Error::new(format!("{shown}: {e}")))?;
        // Never the part read: what was cut off may have said read-only.
        if text.len() as u64 > MAX_LEN {
            return Err(Error::new(format!("{shown}: longer than 1 MiB")));
        }
        Config::parse(&text).map_err(|(line, why)| {
            let at = line.map(|n| format!(":{n}")).unwrap_or_default();
            // Read as root for another user, the file may be a link to one that user cannot
            // read: nothing of it is repeated.
            let why = if dfdu_sys::acting::current().is_some() {
                "not a valid configuration (run dfdu without sudo to see why)".to_owned()
            } else {
                why
            };
            Error::new(format!("{shown}{at}: {why}"))
        })
    }

    /// Every key in the order of [`TEMPLATE`].
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        let (s, b, t) = (&self.scan, &self.browse, &self.tui);
        let flag = |v: Option<bool>| v.map(|v| v.to_string());
        let quoted = |v: Option<&str>| v.map(|v| format!("{v:?}"));
        let e = |section, key, value, default| Entry {
            section,
            key,
            value,
            default,
        };
        vec![
            e("scan", "cross-mounts", flag(s.cross_mounts), "false"),
            e("scan", "network", flag(s.network), "false"),
            e("browse", "read-only", flag(b.read_only), "false"),
            e(
                "browse",
                "confirm-delete",
                quoted(b.confirm_delete.map(ConfirmDelete::as_str)),
                "\"always\"",
            ),
            e(
                "browse",
                "size",
                quoted(b.size.map(|v| match v {
                    Size::Disk => "disk",
                    Size::Apparent => "apparent",
                })),
                "\"disk\"",
            ),
            e(
                "browse",
                "sort",
                quoted(b.sort.map(|v| match v {
                    Sort::Size => "size",
                    Sort::Name => "name",
                    Sort::Items => "items",
                    Sort::Modified => "modified",
                })),
                "\"size\"",
            ),
            e("browse", "hidden", flag(b.hidden), "true"),
            e("browse", "history", flag(b.history), "true"),
            e("browse", "cache", flag(b.cache), "true"),
            e("browse", "rules", flag(b.rules), "true"),
            e(
                "browse",
                "dupes-min-size",
                quoted(b.dupes_min_size.map(size_text).as_deref()),
                "\"1M\"",
            ),
            e("tui", "theme", quoted(t.theme.as_deref()), "\"auto\""),
            e("tui", "color", quoted(t.color.as_deref()), "\"auto\""),
            e("tui", "bars", quoted(t.bars.as_deref()), "\"unicode\""),
            e("tui", "mouse", flag(t.mouse), "true"),
            e(
                "tui",
                "columns",
                quoted(t.columns.map(|v| match v {
                    Columns::Items => "items",
                    Columns::Modified => "modified",
                    Columns::None => "none",
                })),
                "\"items\"",
            ),
            e("tui", "animations", flag(t.animations), "true"),
        ]
    }
}

/// `n` bytes as [`parse_size`] reads them back, in the largest unit that loses nothing.
fn size_text(n: u64) -> String {
    for (shift, unit) in [(40, 'T'), (30, 'G'), (20, 'M'), (10, 'K')] {
        if n > 0 && n.trailing_zeros() >= shift {
            return format!("{}{unit}", n >> shift);
        }
    }
    format!("{n}B")
}

/// One key of the configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub section: &'static str,
    pub key: &'static str,
    /// What the file says, as TOML; `None` when it does not.
    pub value: Option<String>,
    /// What holds without it, as TOML.
    pub default: &'static str,
}

/// The configuration file to use: [`PATH_VAR`], else `config.toml` in dfdu's configuration
/// directory. `None` when the variable is empty or there is no home directory.
#[must_use]
pub fn path() -> Option<PathBuf> {
    match std::env::var_os(PATH_VAR) {
        Some(p) if p.is_empty() => None,
        Some(p) => Some(p.into()),
        None => dfdu_sys::dirs::config_path(),
    }
}

/// The configuration in the file at [`path`], with that path; empty when there is no such file.
///
/// # Errors
///
/// As [`Config::read`]; and the file [`PATH_VAR`] names does not exist.
pub fn load() -> Result<Config, Error> {
    let Some(path) = path() else {
        return Ok(Config::default());
    };
    load_from(&path, std::env::var_os(PATH_VAR).is_some())
}

/// [`load`] of `path`, which must exist when it was `named` by the user.
fn load_from(path: &Path, named: bool) -> Result<Config, Error> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    // The file itself, not what it links to: a link to nothing is reported.
    match std::fs::symlink_metadata(path) {
        Err(e) if !named && matches!(e.kind(), NotFound | NotADirectory) => Ok(Config::default()),
        Err(e) if !named => Err(Error {
            message: format!("{}: {e}", path.display()),
            unreachable: true,
        }),
        _ => Config::read(path),
    }
}

/// How a browser starts, before anything is changed in it.
#[derive(Clone, Debug)]
pub struct Defaults {
    pub size_mode: SizeMode,
    pub sort: SortSpec,
    pub hide_hidden: bool,
    /// Smaller files are left out of the Duplicates view.
    pub dupes_min_size: u64,
    /// When a permanent delete asks for the word. Clones share what was typed.
    pub word: WordGate,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults::of(&Browse::default())
    }
}

impl Defaults {
    /// What `browse` says. Run as root or as an administrator, the word is asked for every
    /// time whatever it says.
    #[must_use]
    pub fn of(browse: &Browse) -> Self {
        Defaults::run_as(browse, dfdu_sys::is_privileged())
    }

    /// [`Defaults::of`] in a process that is `privileged`.
    fn run_as(browse: &Browse, privileged: bool) -> Self {
        let once = browse.confirm_delete == Some(ConfirmDelete::Once);
        Defaults {
            size_mode: match browse.size.unwrap_or_default() {
                Size::Disk => SizeMode::Disk,
                Size::Apparent => SizeMode::Apparent,
            },
            sort: SortSpec::for_key(match browse.sort.unwrap_or_default() {
                Sort::Size => SortKey::Size,
                Sort::Name => SortKey::Name,
                Sort::Items => SortKey::Items,
                Sort::Modified => SortKey::Mtime,
            }),
            hide_hidden: browse.hidden == Some(false),
            dupes_min_size: (browse.dupes_min_size).unwrap_or_else(crate::dupes::min_size),
            word: if once && !privileged {
                WordGate::once()
            } else {
                WordGate::always()
            },
        }
    }

    /// Sets up the new browser `s`.
    pub fn apply(&self, s: &mut SessionState) {
        s.size_mode = self.size_mode;
        s.sort = self.sort;
        s.hide_hidden = self.hide_hidden;
        s.dupes.min_size = self.dupes_min_size;
        s.word = self.word.clone();
    }
}

#[cfg(test)]
mod tests;
