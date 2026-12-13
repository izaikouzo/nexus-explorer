//! NEXUS: `nexus --bench index-compare [--bench-out file]`: builds the whole-disk search index
//! twice from scratch, once through the search service (read from the MFT) and once by walking
//! the folders, and reports what one has and the other hasn't, grouped by folder. Made to find
//! why the two differ (M08: 1.44 million items against 1.52 million on the developer's PC).
//!
//! Like `--bench index` (`bench_index.rs`): headless, default settings, the indexes are written
//! to a fresh folder under `%TEMP%` that is deleted afterwards, and the user's own index and
//! settings are never touched. The walk takes as long as a first build without the service.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arke_core::RealFs;
use arke_core::index::Index;
use arke_core::index_service::IndexService;
use arke_core::journal::Journal;

use crate::bench_index::console;
use crate::settings::Settings;

/// Folders shown per side, the ones with the most differing items first.
const GROUPS_SHOWN: usize = 40;
/// Paths shown per folder.
const SAMPLES: usize = 3;
/// Folders below the root a group is named by (`c:\users\me\appdata` is three).
const GROUP_DEPTH: usize = 3;

/// Runs the comparison and returns the process exit code.
pub(crate) fn run(out: Option<&Path>) -> ExitCode {
    let attached = console::attach();
    let lead = if attached { "\n" } else { "" };
    let text = match compare() {
        Ok(report) => report,
        Err(err) => format!("error: {err}\n"),
    };
    console::stdout(&format!("{lead}{text}"));
    if let Some(path) = out {
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| f.write_all(text.as_bytes()));
        if let Err(err) = written {
            console::stderr(&format!("error: cannot write {}: {err}\n", path.display()));
            return ExitCode::FAILURE;
        }
    }
    if text.starts_with("error:") {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn compare() -> Result<String, String> {
    if !arke_indexd::client::installed() {
        return Err(
            "the search service isn't installed: there is no MFT listing to compare".into(),
        );
    }
    let defaults = Settings::default();
    let roots = crate::global_search::without_skipped(
        crate::global_search::local_drives(&crate::win::WinShell),
        &defaults.search_skipped_drives,
    );
    if roots.is_empty() {
        return Err("no local fixed drives to index".into());
    }
    let dir = std::env::temp_dir().join(format!("nexus-index-compare-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let result = (|| {
        let mft_file = dir.join("mft.bin");
        let walk_file = dir.join("walk.bin");
        let mft_time = build(&roots, &mft_file, true, &defaults);
        let walk_time = build(&roots, &walk_file, false, &defaults);
        let mft = Index::open(&mft_file).map_err(|e| format!("cannot open the MFT index: {e}"))?;
        let walk =
            Index::open(&walk_file).map_err(|e| format!("cannot open the walk index: {e}"))?;
        Ok(report(&roots, &mft, mft_time, &walk, walk_time))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Builds the index of `roots` into `cache`, through the service when `service`.
fn build(roots: &[PathBuf], cache: &Path, service: bool, defaults: &Settings) -> Duration {
    let options = crate::global_search::local_index_options(
        roots.to_vec(),
        Some(cache.to_path_buf()),
        service.then(|| Arc::new(arke_indexd::client::ServiceJournal::new()) as Arc<dyn Journal>),
        Arc::new(|| true),
        defaults.search_skip_build_dirs,
        defaults.search_excluded.clone(),
    );
    let started = Instant::now();
    let (changed_tx, changed_rx) = flume::unbounded::<()>();
    let svc = IndexService::start(Arc::new(RealFs), options, move || {
        let _ = changed_tx.send(());
    });
    loop {
        let status = svc.status();
        if status.scanning.is_none() && status.count.is_some() {
            break;
        }
        let _ = changed_rx.recv_timeout(Duration::from_millis(500));
    }
    let elapsed = started.elapsed();
    // Unmapped before it is opened again and before the folder is deleted.
    drop(svc);
    elapsed
}

/// Lowercase full paths of every item.
fn paths(index: &Index) -> HashSet<String> {
    (0..u32::try_from(index.len()).unwrap_or(u32::MAX))
        .map(|id| index.path_of(id).to_string_lossy().to_lowercase())
        .collect()
}

/// The folder a path is counted under: the root and [`GROUP_DEPTH`] folders below it.
fn group_of(path: &str) -> String {
    let mut group = PathBuf::new();
    // The drive (`c:`) and the root (`\`) come first.
    for part in Path::new(path).components().take(GROUP_DEPTH + 2) {
        if matches!(
            part,
            Component::Prefix(_) | Component::RootDir | Component::Normal(_)
        ) {
            group.push(part.as_os_str());
        }
    }
    group.to_string_lossy().into_owned()
}

/// Items in `a` and not in `b`, by folder: (folder, count, a few paths), most first.
fn missing(a: &HashSet<String>, b: &HashSet<String>) -> (usize, Vec<(String, usize, Vec<String>)>) {
    let mut groups: HashMap<String, (usize, Vec<String>)> = HashMap::new();
    let mut total = 0;
    for path in a.difference(b) {
        total += 1;
        let entry = groups.entry(group_of(path)).or_default();
        entry.0 += 1;
        if entry.1.len() < SAMPLES {
            entry.1.push(path.clone());
        }
    }
    let mut groups: Vec<_> = groups
        .into_iter()
        .map(|(group, (count, samples))| (group, count, samples))
        .collect();
    groups.sort_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
    (total, groups)
}

fn report(
    roots: &[PathBuf],
    mft: &Index,
    mft_time: Duration,
    walk: &Index,
    walk_time: Duration,
) -> String {
    let mft_paths = paths(mft);
    let walk_paths = paths(walk);
    let mut text = String::new();
    let roots: Vec<String> = roots.iter().map(|r| r.display().to_string()).collect();
    let _ = write!(
        text,
        "Nexus index comparison ({})\nroots: {}\nservice (MFT): {} items, {:.1} s\nwalk: {} \
         items, {:.1} s\n",
        crate::build_info::VERSION,
        roots.join(", "),
        mft.len(),
        mft_time.as_secs_f32(),
        walk.len(),
        walk_time.as_secs_f32(),
    );
    for (title, a, b) in [
        ("only in the walk", &walk_paths, &mft_paths),
        ("only in the service (MFT)", &mft_paths, &walk_paths),
    ] {
        let (total, groups) = missing(a, b);
        let _ = writeln!(text, "\n== {title}: {total} items");
        for (group, count, samples) in groups.iter().take(GROUPS_SHOWN) {
            let _ = writeln!(text, "{count:>8}  {group}");
            for sample in samples {
                let _ = writeln!(text, "            {sample}");
            }
        }
        if groups.len() > GROUPS_SHOWN {
            let _ = writeln!(
                text,
                "          ... {} more folders",
                groups.len() - GROUPS_SHOWN
            );
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_are_counted_by_folder() {
        let set = |list: &[&str]| {
            list.iter()
                .map(|s| (*s).to_string())
                .collect::<HashSet<_>>()
        };
        let walk = set(&[
            r"c:\users\me\appdata\a\1",
            r"c:\users\me\appdata\a\2",
            r"c:\windows\x",
            r"c:\both",
        ]);
        let mft = set(&[r"c:\both", r"c:\other"]);
        let (total, groups) = missing(&walk, &mft);
        assert_eq!(total, 3);
        assert_eq!(groups[0].0, r"c:\users\me\appdata");
        assert_eq!(groups[0].1, 2);
        assert_eq!(groups[1].0, r"c:\windows\x");
        let (total, groups) = missing(&mft, &walk);
        assert_eq!((total, groups[0].0.as_str()), (1, r"c:\other"));
    }
}
