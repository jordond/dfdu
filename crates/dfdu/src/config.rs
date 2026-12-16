//! The configuration file on the command line: what the commands take from it, and
//! `dfdu config`, which writes a commented one, says where it is and what it sets. The file
//! itself is [`dfdu_session::config`]'s.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use clap::Subcommand;
use dfdu_session::config::{self, Config, Entry, PATH_VAR, TEMPLATE, Tui};
use dfdu_tui::{Bars, ColorLevel};

use crate::args::{bars_flag, color_flag};
use crate::print_out;

#[derive(Subcommand)]
pub enum ConfigCmd {
    /// Write a configuration file with every setting at its default, commented out.
    Init {
        /// Replace the file if there is one.
        #[arg(long)]
        force: bool,
    },
    /// Print where the configuration file is.
    Path,
    /// Print every setting in force and where it comes from.
    Show,
}

/// The configuration file, or an empty configuration with `--no-config` (`ignored`). A file
/// with a mistake ends the command: what it meant to set, `read-only` say, is not known.
pub fn load(ignored: bool) -> Result<Config, ExitCode> {
    if ignored {
        return Ok(Config::default());
    }
    let config = config::load().map_err(|e| refused(&e))?;
    look(&config.tui)?;
    Ok(config)
}

/// [`load`] for a command that only reads: where the file cannot even be looked for (another
/// user's home directory, say), it goes on without one.
pub fn load_to_read(ignored: bool) -> Result<Config, ExitCode> {
    if !ignored
        && let Err(e) = config::load()
        && e.unreachable()
    {
        eprintln!("dfdu: {e}; going on without a configuration file");
        return Ok(Config::default());
    }
    load(ignored)
}

fn refused(e: &config::Error) -> ExitCode {
    eprintln!("dfdu: {e}\ndfdu: --no-config runs without the configuration file");
    ExitCode::from(2)
}

/// The colour level and bars `tui` names. `auto` is no colour level, and so is any level when
/// an environment variable sets one.
pub fn look(tui: &Tui) -> Result<(Option<ColorLevel>, Option<Bars>), ExitCode> {
    let bad = |key: &str, e: &dyn std::fmt::Display| {
        let file = config::path().unwrap_or_default();
        eprintln!("dfdu: {}: {key}: {e}", file.display());
        ExitCode::from(2)
    };
    let color = (tui.color.as_deref().map(color_flag).transpose())
        .map_err(|e| bad("color", &e))?
        .and_then(|c| c.0);
    let bars = (tui.bars.as_deref().map(bars_flag).transpose()).map_err(|e| bad("bars", &e))?;
    Ok((color.filter(|_| color_var().is_none()), bars))
}

/// The environment variable that sets the colours, if one does.
fn color_var() -> Option<&'static str> {
    color_var_in(|v| std::env::var_os(v))
}

/// [`color_var`] in the environment `env`, counted as `dfdu_tui` counts them: the ones that
/// force colours are off at `0` and `false`.
fn color_var_in(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<&'static str> {
    ["NO_COLOR", "FORCE_COLOR", "CLICOLOR_FORCE"]
        .into_iter()
        .find(|&name| {
            env(name).is_some_and(|v| {
                !v.is_empty() && (name == "NO_COLOR" || (v != "0" && v != "false"))
            })
        })
}

/// Whether a switch is on: the flag that turns it on or off, else the file, else `default`.
pub fn switch(on: bool, off: bool, file: Option<bool>, default: bool) -> bool {
    if on || off {
        on
    } else {
        file.unwrap_or(default)
    }
}

/// Ends a command that would change files (`what`) when the configuration file says nothing is
/// deleted.
pub fn refuse_read_only(config: &Config, what: &str) -> Result<(), ExitCode> {
    if config.browse.read_only != Some(true) {
        return Ok(());
    }
    let file = config::path().unwrap_or_default();
    eprintln!(
        "dfdu: {what}: read-only is set in {} (--no-config ignores it)",
        file.display()
    );
    Err(ExitCode::from(2))
}

pub fn run(cmd: &ConfigCmd, no_config: bool) -> Result<ExitCode, ExitCode> {
    match cmd {
        ConfigCmd::Init { force } => init(*force),
        ConfigCmd::Path => {
            let path = path()?;
            print_out(|w| writeln!(w, "{}", path.display()))?;
            Ok(ExitCode::SUCCESS)
        }
        ConfigCmd::Show => show(no_config),
    }
}

/// Where the file is, or why there is none.
fn path() -> Result<std::path::PathBuf, ExitCode> {
    config::path().ok_or_else(|| {
        if std::env::var_os(PATH_VAR).is_some() {
            eprintln!("dfdu: {PATH_VAR} is empty: no configuration file is used");
        } else {
            eprintln!("dfdu: no configuration directory");
        }
        ExitCode::from(1)
    })
}

fn init(force: bool) -> Result<ExitCode, ExitCode> {
    if dfdu_sys::acting::current().is_some() {
        eprintln!("dfdu: config init writes your own file: run it without sudo");
        return Err(ExitCode::from(1));
    }
    let path = path()?;
    match write(&path, force) {
        Ok(()) => {
            print_out(|w| writeln!(w, "wrote {}", path.display()))?;
            Ok(ExitCode::SUCCESS)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            eprintln!(
                "dfdu: {} exists already (--force replaces it)",
                path.display()
            );
            Err(ExitCode::from(1))
        }
        Err(e) => {
            eprintln!("dfdu: {}: {e}", path.display());
            Err(ExitCode::from(1))
        }
    }
}

/// Writes the template to `path`, making its directory. A file there is replaced only with
/// `force`; through a link, the file it names is.
fn write(path: &Path, force: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if force {
        return std::fs::write(path, TEMPLATE);
    }
    std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(TEMPLATE.as_bytes())
}

fn show(no_config: bool) -> Result<ExitCode, ExitCode> {
    let config = load(no_config)?;
    let file = config::path().filter(|p| !no_config && p.exists());
    print_out(|w| {
        match &file {
            Some(p) => writeln!(w, "# {}", p.display())?,
            None => writeln!(w, "# no configuration file")?,
        }
        let mut section = "";
        for e in config.entries() {
            if e.section != section {
                section = e.section;
                writeln!(w, "\n[{section}]")?;
            }
            let (value, from) = in_force(&e);
            writeln!(w, "{:<32} # {from}", format!("{} = {value}", e.key))?;
        }
        Ok(())
    })?;
    Ok(ExitCode::SUCCESS)
}

/// The value of `e` without any flag, and what sets it.
fn in_force(e: &Entry) -> (String, &'static str) {
    if e.key == "cache" && dfdu_store::cache::off_by_env() {
        return ("false".into(), dfdu_store::cache::OFF_VAR);
    }
    if e.key == "color"
        && let Some(var) = color_var()
    {
        return ("\"auto\"".into(), var);
    }
    match &e.value {
        Some(v) => (v.clone(), "file"),
        None => (e.default.into(), "default"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flag_wins_over_the_file_and_the_file_over_the_default() {
        for default in [false, true] {
            for file in [None, Some(false), Some(true)] {
                assert!(switch(true, false, file, default));
                assert!(!switch(false, true, file, default));
            }
            assert_eq!(switch(false, false, None, default), default);
            assert!(switch(false, false, Some(true), default));
            assert!(!switch(false, false, Some(false), default));
        }
    }

    #[test]
    fn a_color_variable_counts_as_the_browser_counts_it() {
        let with = |name: &'static str, value: &'static str| {
            color_var_in(move |v| (v == name).then(|| value.into()))
        };
        assert_eq!(with("NO_COLOR", "0"), Some("NO_COLOR"));
        assert_eq!(with("NO_COLOR", ""), None);
        assert_eq!(with("FORCE_COLOR", "1"), Some("FORCE_COLOR"));
        assert_eq!(with("FORCE_COLOR", "0"), None);
        assert_eq!(with("CLICOLOR_FORCE", "false"), None);
    }

    #[test]
    fn the_names_the_template_gives_are_known() {
        let tui = |color: &str, bars: &str| Tui {
            color: Some(color.into()),
            bars: Some(bars.into()),
            ..Tui::default()
        };
        for color in ["auto", "never", "16", "256", "truecolor"] {
            assert!(look(&tui(color, "ascii")).is_ok(), "{color}");
        }
        assert!(look(&tui("always", "ascii")).is_err());
        assert!(look(&tui("auto", "blocks")).is_err());
    }
}
