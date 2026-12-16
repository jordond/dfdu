//! Where dfdu keeps its files. This module is the one owner of that layout:
//!
//! - [`config_dir`]: the configuration directory, holding [`config_path`] (`config.toml`),
//!   [`rules_dir`] (rule files) and [`theme_dir`] (themes).
//! - [`state_dir`]: the state directory, holding [`journal_dir`] (`ops`, the deletion journals
//!   and staging), [`crash_dir`] (`crash`, crash reports) and [`history_path`]
//!   (`history.sqlite3`, the scan history).
//! - [`cache_dir`] (`scans`, the scan cache) and [`agent_cache_dir`] (`agents`, the agents
//!   downloaded for `--remote` hosts), in the platform's own cache directory.
//!
//! It also answers the lookups other crates make of the user's own directories: [`home_dir`],
//! and on Linux and the BSDs `xdg_data_dir` (the data directory, where the freedesktop trash
//! is).
//!
//! The layout lives in dfdu-sys because every user of these paths (dfdu-store, dfdu-clean,
//! dfdu-engine, dfdu-tui, dfdu) depends on it, and none of them should need the rules crate
//! only to find a directory.
//!
//! XDG directories on Linux and macOS, Known Folders on Windows (which has no state directory,
//! so the data directory is used there); the caches are in `~/Library/Caches` on macOS. Every
//! path is `None` without a home directory.

use std::path::PathBuf;

use etcetera::BaseStrategy;

/// The environment variable that replaces the state directory (used as given, without a
/// `dfdu` folder of its own).
pub const STATE_DIR_VAR: &str = "DFDU_STATE_DIR";

/// The environment variable that replaces the scan cache directory (used as given).
pub const CACHE_DIR_VAR: &str = "DFDU_CACHE_DIR";

/// The user's home directory.
#[must_use]
pub fn home_dir() -> Option<PathBuf> {
    etcetera::home_dir().ok()
}

/// The XDG data directory: `$XDG_DATA_HOME`, else `~/.local/share`.
#[cfg(all(unix, not(target_os = "macos")))]
#[must_use]
pub fn xdg_data_dir() -> Option<PathBuf> {
    Some(etcetera::base_strategy::Xdg::new().ok()?.data_dir())
}

/// `dfdu` in the configuration directory (the roaming `AppData` folder on Windows).
#[must_use]
pub fn config_dir() -> Option<PathBuf> {
    let dirs = etcetera::choose_base_strategy().ok()?;
    Some(dirs.config_dir().join("dfdu"))
}

/// The user's configuration file: `config.toml` in [`config_dir`].
#[must_use]
pub fn config_path() -> Option<PathBuf> {
    Some(config_dir()?.join("config.toml"))
}

/// Where the user's rule files are: `rules` in [`config_dir`].
#[must_use]
pub fn rules_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("rules"))
}

/// Where the user's theme files are: `themes` in [`config_dir`].
#[must_use]
pub fn theme_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("themes"))
}

/// `$DFDU_STATE_DIR`, else `dfdu` in the platform state directory.
#[must_use]
pub fn state_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os(STATE_DIR_VAR) {
        return Some(PathBuf::from(d));
    }
    let dirs = etcetera::choose_base_strategy().ok()?;
    let base = dirs.state_dir().unwrap_or_else(|| dirs.data_dir());
    Some(base.join("dfdu"))
}

/// The scan cache: `$DFDU_CACHE_DIR`, else `dfdu/scans` in the platform cache directory
/// (`~/Library/Caches` on macOS, `$XDG_CACHE_HOME` or `~/.cache` on Linux, the local
/// `AppData` folder on Windows).
#[must_use]
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os(CACHE_DIR_VAR) {
        return Some(PathBuf::from(d));
    }
    let dirs = etcetera::base_strategy::choose_native_strategy().ok()?;
    Some(dirs.cache_dir().join("dfdu").join("scans"))
}

/// The release agents downloaded for `--remote` hosts: `dfdu/agents` in the platform cache
/// directory.
#[must_use]
pub fn agent_cache_dir() -> Option<PathBuf> {
    let dirs = etcetera::base_strategy::choose_native_strategy().ok()?;
    Some(dirs.cache_dir().join("dfdu").join("agents"))
}

/// The deletion journals: `ops` in [`state_dir`].
#[must_use]
pub fn journal_dir() -> Option<PathBuf> {
    Some(state_dir()?.join("ops"))
}

/// The name of the staging directory in [`state_dir`], where staged items wait for their
/// undo window to end (`stage/<session>/`).
pub const STAGE_DIR_NAME: &str = "stage";

/// The staging directory: [`STAGE_DIR_NAME`] in [`state_dir`].
#[must_use]
pub fn stage_dir() -> Option<PathBuf> {
    Some(state_dir()?.join(STAGE_DIR_NAME))
}

/// Crash reports: `crash` in [`state_dir`].
#[must_use]
pub fn crash_dir() -> Option<PathBuf> {
    Some(state_dir()?.join("crash"))
}

/// The scan history database: `history.sqlite3` in [`state_dir`].
#[must_use]
pub fn history_path() -> Option<PathBuf> {
    Some(state_dir()?.join("history.sqlite3"))
}

/// Gives dfdu's own directories back to the user a root dfdu acts for
/// ([`crate::acting`]): the configuration, state and cache directories with everything in
/// them, except what is staged ([`stage_dir`] itself is given back, its sessions and the items in
/// them keep their owner: a staged root-owned file must not come back from an undo as the
/// user's), and on Linux the home trash's directories (not what was trashed, which keeps its
/// owner). Run when starting and before exiting, so files a root run created (history,
/// journals, cached scans) stay usable without root. Does nothing when acting for no one.
pub fn give_back() {
    if crate::acting::current().is_none() {
        return;
    }
    let cache = etcetera::base_strategy::choose_native_strategy()
        .ok()
        .map(|d| d.cache_dir().join("dfdu"));
    if let Some(d) = state_dir() {
        crate::acting::give_back_sealed(&d, true, &[STAGE_DIR_NAME]);
    }
    for d in [config_dir(), cache_dir(), cache].into_iter().flatten() {
        crate::acting::give_back(&d, true);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(trash) = xdg_data_dir().map(|d| d.join("Trash")) {
        for d in ["files", "info", "expunged"] {
            crate::acting::give_back(&trash.join(d), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_files_share_the_state_directory() {
        let Some(state) = state_dir() else { return };
        assert_eq!(journal_dir(), Some(state.join("ops")));
        assert_eq!(crash_dir(), Some(state.join("crash")));
        assert_eq!(stage_dir(), Some(state.join("stage")));
        assert_eq!(history_path(), Some(state.join("history.sqlite3")));
    }

    #[test]
    fn the_cache_is_apart_from_the_state() {
        if std::env::var_os(CACHE_DIR_VAR).is_some() {
            return;
        }
        let Some(cache) = cache_dir() else { return };
        assert!(cache.ends_with("dfdu/scans"), "{}", cache.display());
        assert_ne!(Some(cache.as_path()), state_dir().as_deref());
    }

    #[test]
    fn the_home_directory_is_absolute() {
        let Some(home) = home_dir() else { return };
        assert!(home.is_absolute(), "{}", home.display());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_data_directory_is_absolute() {
        let Some(data) = xdg_data_dir() else { return };
        assert!(data.is_absolute(), "{}", data.display());
    }

    #[test]
    fn agents_are_cached_beside_the_scans() {
        let Some(agents) = agent_cache_dir() else {
            return;
        };
        assert!(agents.ends_with("dfdu/agents"), "{}", agents.display());
    }
}
