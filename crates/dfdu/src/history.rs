//! Scan history in the CLI: `dfdu scan` records each scan, `dfdu history` lists them and
//! `dfdu diff` prints what grew.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use dfdu_engine::{EngineOptions, Model};
use dfdu_store::history::{self, Change, History, Scanned, SizeMap, Sizes};
use dfdu_tree::{HostPath, Ix, now_secs};
use serde_json::{Map, Value, json};

use crate::args::{ReportFormat, age_arg, size_arg};
use crate::output::{json as js, put_path};
use crate::{EXIT_PARTIAL, MountArgs, launch, print_out, written};

/// Records the scan below `root` in the history database. Problems are reported, never fatal.
pub fn record(m: &Model, root: Ix, options: &str, started_at: i64) {
    let Some(path) = dfdu_sys::dirs::history_path() else {
        return;
    };
    let scan = Scanned::read(&m.tree, root, m.complete(root));
    let r = History::open(&path)
        .and_then(|mut h| h.record(&scan.record(options, started_at, now_secs())));
    if let Err(e) = r {
        eprintln!("dfdu: history {}: {e}", path.display());
    }
}

fn open() -> Result<History, ExitCode> {
    let Some(path) = dfdu_sys::dirs::history_path() else {
        eprintln!("dfdu: no state directory for the history");
        return Err(ExitCode::from(1));
    };
    History::open(&path).map_err(|e| {
        eprintln!("dfdu: history {}: {e}", path.display());
        ExitCode::from(1)
    })
}

#[derive(Args)]
pub struct HistoryArgs {
    /// Only scans of this directory.
    pub path: Option<PathBuf>,
}

/// `dfdu history`: the recorded scans, newest first.
pub fn list(args: HistoryArgs) -> Result<ExitCode, ExitCode> {
    let h = open()?;
    let root = match args.path.as_deref().map(dunce::canonicalize).transpose() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("dfdu: {}: {e}", args.path.unwrap_or_default().display());
            return Err(ExitCode::from(1));
        }
    };
    let scans = match h.scans(root.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("dfdu: history: {e}");
            return Err(ExitCode::from(1));
        }
    };
    print_out(|w| {
        if scans.is_empty() {
            writeln!(w, "no scans recorded")?;
        }
        for s in scans {
            writeln!(
                w,
                "{}  {:>10}  {:>9} entries{}  {}",
                dfdu_tree::date_time(s.finished_at),
                dfdu_engine::human(s.total.disk),
                s.total.entries,
                if s.complete { "" } else { " (partial)" },
                s.root.display()
            )?;
        }
        Ok(())
    })?;
    Ok(ExitCode::SUCCESS)
}

#[derive(Args)]
pub struct DiffArgs {
    /// A directory, scanned now and compared with its last recorded scan; or two files (a
    /// snapshot or an ncdu export each), the older first.
    #[arg(num_args = 0..=2, value_name = "PATH")]
    pub paths: Vec<PathBuf>,
    /// Compare with the recorded scan closest to this long ago (`7d`, `2w`, `12h`) instead of
    /// the last one.
    #[arg(long, value_name = "AGE", value_parser = age_arg)]
    pub since: Option<u64>,
    /// Levels below the root to list.
    #[arg(long, default_value_t = 3)]
    pub depth: usize,
    /// Changes to list, largest first.
    #[arg(long, default_value_t = 30)]
    pub top: usize,
    /// Leave out changes smaller than this (`1M`, `500K`).
    #[arg(long, value_name = "SIZE", value_parser = size_arg, default_value = "1M")]
    pub min_change: u64,
    /// Output: table or json (schema/diff.v1.json).
    #[arg(long, value_enum, default_value_t = ReportFormat::Table)]
    pub format: ReportFormat,
    /// Worker threads.
    #[arg(long)]
    pub threads: Option<usize>,
    #[command(flatten)]
    pub mounts: MountArgs,
}

/// One side of a diff: where it came from, when, and its directory sizes.
struct Side {
    source: String,
    at: Option<i64>,
    sizes: SizeMap,
    /// Read errors are available only for a scan made now, and only needed for JSON.
    errors: Option<Vec<Map<String, Value>>>,
}

fn side_json(s: &Side) -> Value {
    let mut o = Map::new();
    o.insert("source".into(), s.source.clone().into());
    if let Some(at) = s.at {
        o.insert("finished_at".into(), at.into());
    }
    Value::Object(o)
}

/// A file's tree as a side, every directory to `depth` levels (all sizes kept).
fn file_side(path: &Path, depth: usize) -> Result<(Side, PathBuf), ExitCode> {
    let im = crate::transfer::read_export(path)?;
    let root = im.tree.path_buf(im.root);
    let sizes = history::rows_to(&im.tree, im.root, depth, u64::MAX, usize::MAX);
    Ok((
        Side {
            source: path.display().to_string(),
            at: None,
            sizes,
            errors: None,
        },
        root,
    ))
}

pub fn diff(args: &DiffArgs) -> Result<ExitCode, ExitCode> {
    let (old, new, root, complete, partial) = if args.paths.len() == 2 {
        let (old, root) = file_side(&args.paths[0], args.depth)?;
        let (new, _) = file_side(&args.paths[1], args.depth)?;
        (old, new, root, usize::MAX, false)
    } else {
        scan_and_base(args)?
    };
    let changes: Vec<Change> = history::diff(&old.sizes, &new.sizes, complete)
        .into_iter()
        .filter(|c| history::depth(&c.path) <= args.depth)
        .collect();
    let total = changes.iter().find(|c| c.path.is_empty()).cloned();
    let shown: Vec<&Change> = changes
        .iter()
        .filter(|c| !c.path.is_empty() && c.delta().unsigned_abs() >= u128::from(args.min_change))
        .take(args.top)
        .collect();
    if args.format == ReportFormat::Json {
        written(print_json(&old, new, &root, total.as_ref(), &shown))?;
    } else {
        print_out(|w| print_table(w, &old, &new, &root, total.as_ref(), &shown))?;
    }
    Ok(if partial {
        ExitCode::from(EXIT_PARTIAL)
    } else {
        ExitCode::SUCCESS
    })
}

/// Scans the directory now, finds the recorded scan to compare with, then records the new
/// one. Returns the old and new sides, the root, the depth to which both sides are complete,
/// and whether the new scan was partial.
fn scan_and_base(args: &DiffArgs) -> Result<(Side, Side, PathBuf, usize, bool), ExitCode> {
    let path = args
        .paths
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));
    let h = open()?;
    let key = history::options_key(
        &args.mounts.job(),
        EngineOptions::default().measure_workers > 0,
    );
    let started = now_secs();
    // The matches of the rules are kept in the history at any depth.
    let rules = crate::RuleArgs::default().load();
    let engine = launch::scan(&path, args.mounts, args.threads, rules, false)?;
    let out = engine.read(|m| {
        let root_ix = m.tree.roots().next()?;
        let root = m.tree.path_buf(root_ix);
        let base = match args.since {
            Some(age) => h.nearest(
                &root,
                &key,
                started.saturating_sub(i64::try_from(age).unwrap_or(i64::MAX)),
            ),
            None => h.latest(&root, &key, None),
        };
        let partial = !m.complete(root_ix);
        let new = Side {
            source: "scan".into(),
            at: Some(now_secs()),
            sizes: history::rows(&m.tree, root_ix),
            errors: (args.format == ReportFormat::Json).then(|| js::errors(m, root_ix)),
        };
        record(m, root_ix, &key, started);
        Some((root, base, new, partial))
    });
    engine.shutdown(launch::SHUTDOWN);
    let Some((root, base, new, partial)) = out else {
        return Err(ExitCode::from(1));
    };
    let base = match base {
        Ok(Some(b)) => b,
        Ok(None) => {
            eprintln!(
                "dfdu: no earlier scan of {} with these options is recorded; this one is now",
                root.display()
            );
            return Err(ExitCode::from(1));
        }
        Err(e) => {
            eprintln!("dfdu: history: {e}");
            return Err(ExitCode::from(1));
        }
    };
    let sizes = h.sizes(base.id).map_err(|e| {
        eprintln!("dfdu: history: {e}");
        ExitCode::from(1)
    })?;
    let old = Side {
        source: "history".into(),
        at: Some(base.finished_at),
        sizes,
        errors: None,
    };
    Ok((old, new, root, history::KEEP_DEPTH, partial))
}

fn signed(d: i128) -> String {
    let h = dfdu_engine::human(u64::try_from(d.unsigned_abs()).unwrap_or(u64::MAX));
    match d.signum() {
        1 => format!("+{h}"),
        -1 => format!("-{h}"),
        _ => h,
    }
}

fn shown_path(root: &Path, rel: &[u8]) -> String {
    if rel.is_empty() {
        root.display().to_string()
    } else {
        root.join(String::from_utf8_lossy(rel).as_ref())
            .display()
            .to_string()
    }
}

fn label(s: &Side) -> String {
    match s.at {
        Some(at) => format!("{} of {}", s.source, dfdu_tree::date_time(at)),
        None => s.source.clone(),
    }
}

fn print_table(
    w: &mut dyn Write,
    old: &Side,
    new: &Side,
    root: &Path,
    total: Option<&Change>,
    shown: &[&Change],
) -> std::io::Result<()> {
    let size = |s: &Side| s.sizes.get(&b""[..]).map_or(0, |s| s.disk);
    writeln!(
        w,
        "{}: {} ({}) to {} ({}), {}",
        root.display(),
        dfdu_engine::human(size(old)),
        label(old),
        dfdu_engine::human(size(new)),
        label(new),
        signed(total.map_or(0, dfdu_store::history::Change::delta))
    )?;
    if shown.is_empty() {
        writeln!(w, "no other changes")?;
    }
    for c in shown {
        let what = match (c.old, c.new) {
            (None, _) => "  (new)",
            (_, None) => "  (gone)",
            _ => "",
        };
        writeln!(
            w,
            "{:>11}  {}{what}",
            signed(c.delta()),
            shown_path(root, &c.path)
        )?;
    }
    Ok(())
}

fn sizes_json(s: Option<Sizes>) -> Value {
    match s {
        Some(s) => json!({ "disk": s.disk, "apparent": s.apparent, "entries": s.entries }),
        None => Value::Null,
    }
}

/// `d` as an `i64`, clamped to its range.
fn saturated(d: i128) -> i64 {
    i64::try_from(d).unwrap_or(if d < 0 { i64::MIN } else { i64::MAX })
}

fn change_json(root: &Path, c: &Change) -> Value {
    let mut o = Map::new();
    put_path(&mut o, "path", Path::new(&shown_path(root, &c.path)));
    o.insert(
        "status".into(),
        match (c.old, c.new) {
            (None, _) => "new",
            (_, None) => "gone",
            _ if c.delta() == 0 => "unchanged",
            _ if c.delta() > 0 => "grown",
            _ => "shrunk",
        }
        .into(),
    );
    o.insert("old".into(), sizes_json(c.old));
    o.insert("new".into(), sizes_json(c.new));
    o.insert("delta_disk".into(), saturated(c.delta()).into());
    o.insert(
        "delta_apparent".into(),
        saturated(c.apparent_delta()).into(),
    );
    Value::Object(o)
}

fn print_json(
    old: &Side,
    new: Side,
    root: &Path,
    total: Option<&Change>,
    shown: &[&Change],
) -> std::io::Result<()> {
    let mut doc = js::document(&HostPath::local(root));
    doc.insert("old".into(), side_json(old));
    doc.insert("new".into(), side_json(&new));
    let get = |s: &Side| s.sizes.get(&b""[..]).copied();
    let t = total.cloned().unwrap_or(Change {
        path: vec![],
        old: get(old),
        new: get(&new),
    });
    doc.insert("total".into(), change_json(root, &t));
    doc.insert(
        "changes".into(),
        shown
            .iter()
            .map(|c| change_json(root, c))
            .collect::<Vec<_>>()
            .into(),
    );
    if let Some(errors) = new.errors {
        doc.insert("errors".into(), errors.into());
    }
    js::print(doc)
}
