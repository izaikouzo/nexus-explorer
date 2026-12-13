//! Operation journal (Nexus M04): a small file for each copy, move or delete while it runs, in
//! `%LOCALAPPDATA%\NEXUS Explorer\op-journal\`, removed when the operation ends, however it ends.
//! A file still there at the next start means Nexus was ended partway (a crash, Task Manager,
//! power loss): the operation shows in the progress center as stopped, with Retry to run it again
//! (Windows asks about items that are already there). Nothing is cleaned up on its own: what was
//! half done is for the user to see.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::App;
use rust_i18n::t;
use serde::{Deserialize, Serialize};

use crate::shell::{FileOp, OpOutcome};

/// The operation, as written to the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Recorded {
    Copy {
        sources: Vec<PathBuf>,
        dest: PathBuf,
    },
    Move {
        sources: Vec<PathBuf>,
        dest: PathBuf,
    },
    Delete {
        paths: Vec<PathBuf>,
        recycle: bool,
    },
}

impl Recorded {
    fn of(op: &FileOp) -> Option<Self> {
        Some(match op {
            FileOp::Copy { sources, dest } => Self::Copy {
                sources: sources.clone(),
                dest: dest.clone(),
            },
            FileOp::Move { sources, dest } => Self::Move {
                sources: sources.clone(),
                dest: dest.clone(),
            },
            FileOp::Delete { paths, recycle } => Self::Delete {
                paths: paths.clone(),
                recycle: *recycle,
            },
            _ => return None,
        })
    }

    fn into_op(self) -> FileOp {
        match self {
            Self::Copy { sources, dest } => FileOp::Copy { sources, dest },
            Self::Move { sources, dest } => FileOp::Move { sources, dest },
            Self::Delete { paths, recycle } => FileOp::Delete { paths, recycle },
        }
    }
}

/// One journal file.
#[derive(Debug, Serialize, Deserialize)]
struct Record {
    /// The Nexus process that ran it.
    pid: u32,
    /// When it started (seconds since 1970).
    started: u64,
    op: Recorded,
}

/// A running operation's journal file; dropping it removes the file.
pub(crate) struct Running {
    path: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.path) {
            log::warn!("op journal: {}: {e}", self.path.display());
        }
    }
}

/// Where the journal is kept; none in tests (they pass a folder of their own).
fn dir() -> Option<PathBuf> {
    if cfg!(test) {
        None
    } else {
        crate::paths::local_file("op-journal")
    }
}

/// Writes `op` to the journal (copies, moves and deletes; other operations are not written).
/// Keep the result while it runs. Background thread.
pub(crate) fn begin(op: &FileOp) -> Option<Running> {
    begin_in(&dir()?, op)
}

fn begin_in(dir: &Path, op: &FileOp) -> Option<Running> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let op = Recorded::of(op)?;
    let pid = std::process::id();
    let record = Record {
        pid,
        started: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        op,
    };
    let path = dir.join(format!(
        "{pid}-{}.json",
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::create_dir_all(dir).and_then(|()| {
        let json = serde_json::to_vec(&record).map_err(std::io::Error::other)?;
        let mut file = std::fs::File::create(&path)?;
        file.write_all(&json)?;
        // On disk before the operation starts, so a power cut can't lose it.
        file.sync_all()
    });
    match written {
        Ok(()) => Some(Running { path }),
        Err(e) => {
            log::warn!("op journal: {}: {e}", path.display());
            let _ = std::fs::remove_file(&path);
            None
        }
    }
}

/// The operations an earlier Nexus left running when it ended, oldest first; their files are
/// removed. Files of a Nexus still running (`alive`) stay. Unreadable files are removed.
fn take_leftovers_in(dir: &Path, alive: impl Fn(u32) -> bool) -> Vec<FileOp> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let record = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok());
        if let Some(r) = &record
            && (r.pid == std::process::id() || alive(r.pid))
        {
            continue;
        }
        if let Some(r) = record {
            found.push((r.started, r.op.into_op()));
        } else {
            log::warn!("op journal: unreadable {}", path.display());
        }
        let _ = std::fs::remove_file(&path);
    }
    found.sort_by_key(|(started, _)| *started);
    found.into_iter().map(|(_, op)| op).collect()
}

/// Whether process `pid` is a Nexus that is still running.
fn alive(pid: u32) -> bool {
    let me = std::env::current_exe().ok();
    crate::instance::process_exe(pid)
        .is_some_and(|exe| me.as_deref().and_then(Path::file_name) == exe.file_name())
}

/// At start: lists the operations an earlier Nexus left half done in the progress center, as
/// stopped, each with Retry (not a permanent delete).
pub(crate) fn report_leftovers(cx: &mut App) {
    let Some(dir) = dir() else {
        return;
    };
    for op in take_leftovers_in(&dir, alive) {
        log::warn!("op journal: {op:?} was cut short");
        let verb = op.verb();
        let (id, _) = crate::op_center::OpCenter::begin(cx, verb, op.subject());
        let why = std::io::Error::other(t!("ops.interrupted").into_owned());
        crate::op_center::OpCenter::finish(cx, id, verb, &Err::<OpOutcome, _>(why));
        // A permanent delete runs only right after its own question, never from a button here.
        if !matches!(op, FileOp::Delete { recycle: false, .. }) {
            crate::op_center::OpCenter::set_retry(cx, id, op);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_operation_is_journaled_until_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let copy = FileOp::Copy {
            sources: vec![PathBuf::from(r"C:\a\x.txt")],
            dest: PathBuf::from(r"D:\b"),
        };
        let running = begin_in(dir.path(), &copy).expect("written");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(
            take_leftovers_in(dir.path(), |_| false).is_empty(),
            "this process's own operation is not a leftover"
        );
        drop(running);
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "removed when it ends"
        );
        let rename = FileOp::Rename {
            path: PathBuf::from(r"C:\a\x.txt"),
            new_name: "y.txt".into(),
        };
        assert!(
            begin_in(dir.path(), &rename).is_none(),
            "only copies, moves and deletes"
        );
    }

    #[test]
    fn an_operation_left_by_an_ended_nexus_is_found_once() {
        let dir = tempfile::tempdir().unwrap();
        let moved = Recorded::Move {
            sources: vec![PathBuf::from(r"C:\a\x.txt")],
            dest: PathBuf::from(r"D:\b"),
        };
        let old = Record {
            pid: std::process::id().wrapping_add(1),
            started: 5,
            op: moved.clone(),
        };
        std::fs::write(
            dir.path().join("old.json"),
            serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.path().join("broken.json"), b"{").unwrap();
        assert!(
            take_leftovers_in(dir.path(), |_| true).is_empty(),
            "that Nexus is still running"
        );
        assert_eq!(
            take_leftovers_in(dir.path(), |_| false),
            vec![moved.into_op()]
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "taken, and the broken file removed"
        );
    }
}
