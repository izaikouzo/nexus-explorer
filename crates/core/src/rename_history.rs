//! Rename history and undo from the journal (Nexus M04, rules 5 to 7).
//!
//! [`history`] reads every operation journal written by [`crate::rename_exec::run`] and lists
//! each renamed item with where the journal says it is now: under its new name, still under its
//! old name (the step failed), or left under a temporary name (the run was cut short). It also
//! marks the items undone since.
//!
//! [`undo`] restores the original names of the entries picked (one item, the last N, or a whole
//! operation: the caller picks). Each file is found by its identity first ([`FileKey`]; on NTFS a
//! file renamed or moved since is still found, rule 6), and its original name is given back in
//! the folder it is in now (a later move is not undone). The renames go through
//! [`crate::rename_exec::run`] again, so they never overwrite, swaps work, and the undo has its
//! own journal. A name that is taken, or a file that can't be found or isn't the same file any
//! more, is not touched and comes back with its reason (rule 6 and R8).

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::rename_exec::{FileKey, JournalLine, RenameOps, journal_path, read_journal, run};

/// Where an item of an operation is now, by its journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryState {
    /// Under its new name.
    Renamed,
    /// Still under its old name (its rename failed).
    Failed,
    /// Under a temporary name: the run was cut short, or putting it back failed.
    Stranded,
    /// Its original name was given back since.
    Undone,
}

/// One item of one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Operation id.
    pub op: String,
    /// When the operation ran (milliseconds since 1970, UTC).
    pub time_ms: u64,
    /// The folder at the time.
    pub dir: PathBuf,
    /// Name before.
    pub from: String,
    /// Name the operation gave.
    pub to: String,
    /// Name in `dir` by the journal (`to`, `from`, or a temporary name).
    pub now: String,
    /// Identity, where the file system has one.
    pub key: Option<FileKey>,
    /// See [`EntryState`].
    pub state: EntryState,
    /// The run reached its end (`false`: cut short, e.g. a crash).
    pub finished: bool,
    /// The operation is itself an undo of an earlier one (undoing it renames again).
    pub is_undo: bool,
}

/// Written to an operation's journal when some of its items get their original name back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct UndoneLine {
    /// Always "undone".
    t: String,
    /// Original names of the items given back.
    items: Vec<String>,
    /// The undo's own operation id.
    by: String,
}

fn entries_of(lines: &[JournalLine], undone: &[String], undos: &[String]) -> Vec<Entry> {
    let Some(JournalLine::Plan {
        op,
        time_ms,
        dir,
        items,
        steps,
    }) = lines.first()
    else {
        return Vec::new();
    };
    // Replay the steps: where each item (by original name) is now.
    let mut at: HashMap<String, String> = items
        .iter()
        .map(|it| (it.from.clone(), it.from.clone()))
        .collect();
    let mut finished = false;
    for line in &lines[1..] {
        match line {
            JournalLine::Done { i } => {
                if let Some((from, to)) = steps.get(*i)
                    && let Some(now) = at.values_mut().find(|now| *now == from)
                {
                    now.clone_from(to);
                }
            }
            JournalLine::PutBack { from, to, ok: true } => {
                if let Some(now) = at.values_mut().find(|now| *now == from) {
                    now.clone_from(to);
                }
            }
            JournalLine::Finished => finished = true,
            _ => {}
        }
    }
    items
        .iter()
        .map(|it| {
            let now = at[&it.from].clone();
            let state = if undone.contains(&it.from) {
                EntryState::Undone
            } else if now == it.to {
                EntryState::Renamed
            } else if now == it.from {
                EntryState::Failed
            } else {
                EntryState::Stranded
            };
            Entry {
                op: op.clone(),
                time_ms: *time_ms,
                dir: dir.clone(),
                from: it.from.clone(),
                to: it.to.clone(),
                now,
                key: it.key,
                state,
                finished,
                is_undo: undos.contains(op),
            }
        })
        .collect()
}

/// Reads one journal: its lines, the items undone since, and the ids of the undo operations that
/// did it (from the extra "undone" lines).
fn read_one(path: &Path) -> io::Result<(Vec<JournalLine>, Vec<String>, Vec<String>)> {
    let lines = read_journal(path)?;
    let text = std::fs::read_to_string(path)?;
    let marks: Vec<UndoneLine> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<UndoneLine>(l).ok())
        .filter(|u| u.t == "undone")
        .collect();
    let by = marks.iter().map(|u| u.by.clone()).collect();
    let undone = marks.into_iter().flat_map(|u| u.items).collect();
    Ok((lines, undone, by))
}

/// Every item of every operation in `journal_dir`, newest operation first (and, within one, in
/// the dialog's order). A missing folder is an empty history.
pub fn history(journal_dir: &Path) -> io::Result<Vec<Entry>> {
    let Ok(read) = std::fs::read_dir(journal_dir) else {
        return Ok(Vec::new());
    };
    let mut read_all = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "jsonl")
            && let Ok(one) = read_one(&path)
        {
            read_all.push(one);
        }
    }
    let undos: Vec<String> = read_all.iter().flat_map(|(_, _, by)| by.clone()).collect();
    let mut all = Vec::new();
    for (lines, undone, _) in &read_all {
        all.extend(entries_of(lines, undone, &undos));
    }
    all.sort_by(|a, b| b.time_ms.cmp(&a.time_ms).then_with(|| b.op.cmp(&a.op)));
    Ok(all)
}

/// Why an entry could not get its original name back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoRefusal {
    /// Already undone, or never renamed (nothing to give back).
    NothingToUndo,
    /// The file isn't where the journal says and can't be found by its identity.
    NotFound,
    /// Something else is there now (a different file under that name).
    NotSameFile,
    /// The original name is taken in the folder the file is in now.
    NameTaken,
    /// The rename back failed (the system's message).
    Failed(String),
}

impl UndoRefusal {
    /// Translation key of the reason.
    pub const fn key(&self) -> &'static str {
        match self {
            Self::NothingToUndo => "rename_history.nothing",
            Self::NotFound => "rename_history.not_found",
            Self::NotSameFile => "rename_history.not_same",
            Self::NameTaken => "rename_history.name_taken",
            Self::Failed(_) => "rename_history.failed",
        }
    }
}

/// What an undo did, per entry (same order as asked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoResult {
    /// The entry.
    pub entry: Entry,
    /// Where the file is now, with its original name; or why not.
    pub result: Result<PathBuf, UndoRefusal>,
}

/// Where the entry's file is now: by identity first, else by the journal's name.
fn locate(entry: &Entry, ops: &dyn RenameOps) -> Result<PathBuf, UndoRefusal> {
    let by_name = entry.dir.join(&entry.now);
    match entry.key {
        Some(key) => {
            if ops.key(&by_name) == Some(key) {
                return Ok(by_name);
            }
            if let Some(found) = ops.locate(key, &entry.dir) {
                return Ok(found);
            }
            if ops.exists(&by_name) {
                Err(UndoRefusal::NotSameFile)
            } else {
                Err(UndoRefusal::NotFound)
            }
        }
        None => {
            if ops.exists(&by_name) {
                Ok(by_name)
            } else {
                Err(UndoRefusal::NotFound)
            }
        }
    }
}

/// Gives the picked entries their original names back. See the module doc. Entries of several
/// operations and folders may be mixed; each folder is one run (one undo journal).
pub fn undo(
    entries: &[Entry],
    ops: &dyn RenameOps,
    journal_dir: &Path,
) -> io::Result<Vec<UndoResult>> {
    let mut results: Vec<UndoResult> = entries
        .iter()
        .map(|e| UndoResult {
            entry: e.clone(),
            result: Err(UndoRefusal::NothingToUndo),
        })
        .collect();
    // Folder now -> (index, name now, original name)
    let mut by_folder: HashMap<PathBuf, Vec<(usize, String, String)>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        if !matches!(e.state, EntryState::Renamed | EntryState::Stranded) {
            continue;
        }
        match locate(e, ops) {
            Ok(path) => {
                let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
                    results[i].result = Err(UndoRefusal::NotFound);
                    continue;
                };
                by_folder.entry(folder.to_path_buf()).or_default().push((
                    i,
                    name.to_string_lossy().into_owned(),
                    e.from.clone(),
                ));
            }
            Err(r) => results[i].result = Err(r),
        }
    }
    let mut undone_by_op: HashMap<String, (Vec<String>, String)> = HashMap::new();
    for (folder, items) in by_folder {
        let names_now: Vec<String> = items.iter().map(|(_, now, _)| now.to_lowercase()).collect();
        // A taken original name (by something that is not part of this undo) is refused up
        // front, with a clearer reason than the run's failure.
        let mut pairs = Vec::new();
        let mut kept = Vec::new();
        for (i, now, orig) in items {
            let target = folder.join(&orig);
            let freed = names_now.contains(&orig.to_lowercase());
            if !freed && now.to_lowercase() != orig.to_lowercase() && ops.exists(&target) {
                results[i].result = Err(UndoRefusal::NameTaken);
            } else {
                pairs.push((now, orig.clone()));
                kept.push((i, orig));
            }
        }
        if pairs.is_empty() {
            continue;
        }
        let outcome = run(&folder, &pairs, ops, journal_dir)?;
        for (i, orig) in kept {
            let path = folder.join(&orig);
            let failed = outcome
                .failed
                .iter()
                .find(|f| f.0 == folder.join(pairs_now(&pairs, &orig)));
            results[i].result = if let Some((_, _, e)) = failed {
                Err(UndoRefusal::Failed(e.clone()))
            } else {
                let e = &entries[i];
                let slot = undone_by_op
                    .entry(e.op.clone())
                    .or_insert_with(|| (Vec::new(), outcome.op.clone()));
                slot.0.push(e.from.clone());
                Ok(path)
            };
        }
    }
    // Mark the undone items in their operations' journals.
    for (op, (items, by)) in undone_by_op {
        let line = UndoneLine {
            t: "undone".into(),
            items,
            by,
        };
        let mut text = serde_json::to_string(&line).map_err(io::Error::other)?;
        text.push('\n');
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(journal_path(journal_dir, &op))?;
        file.write_all(text.as_bytes())?;
        file.sync_data()?;
    }
    Ok(results)
}

/// The name now of the pair whose original name is `orig`.
fn pairs_now(pairs: &[(String, String)], orig: &str) -> String {
    pairs
        .iter()
        .find(|(_, o)| o == orig)
        .map_or_else(String::new, |(now, _)| now.clone())
}

/// Keeps the newest `keep` operation journals that are younger than `max_age`; deletes the rest.
/// Returns how many were deleted.
pub fn prune(journal_dir: &Path, keep: usize, max_age: Duration) -> io::Result<usize> {
    let Ok(read) = std::fs::read_dir(journal_dir) else {
        return Ok(0);
    };
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let mut ops: Vec<(u64, PathBuf)> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .map(|p| {
            let time = read_journal(&p)
                .ok()
                .and_then(|l| match l.first() {
                    Some(JournalLine::Plan { time_ms, .. }) => Some(*time_ms),
                    _ => None,
                })
                .unwrap_or(0);
            (time, p)
        })
        .collect();
    ops.sort_by_key(|a| std::cmp::Reverse(a.0));
    let max_age_ms = max_age.as_millis() as u64;
    let mut deleted = 0;
    for (n, (time, path)) in ops.iter().enumerate() {
        if n >= keep || now_ms.saturating_sub(*time) > max_age_ms {
            std::fs::remove_file(path)?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rename_exec::RealOps;

    fn touch(dir: &Path, name: &str, body: &str) {
        std::fs::write(dir.join(name), body).unwrap();
    }
    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }
    fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
        p.iter()
            .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
            .collect()
    }
    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, jdir) = (tmp.path().join("d"), tmp.path().join("j"));
        std::fs::create_dir(&dir).unwrap();
        (tmp, dir, jdir)
    }

    /// R6: one item, then the rest of the operation; the history shows what is undone.
    #[test]
    fn one_item_then_the_rest() {
        let (_tmp, dir, jdir) = setup();
        for (n, b) in [("1.txt", "one"), ("2.txt", "two"), ("3.txt", "three")] {
            touch(&dir, n, b);
        }
        run(
            &dir,
            &pairs(&[
                ("1.txt", "一.txt"),
                ("2.txt", "二.txt"),
                ("3.txt", "三.txt"),
            ]),
            &RealOps,
            &jdir,
        )
        .unwrap();
        let h = history(&jdir).unwrap();
        assert_eq!(h.len(), 3);
        assert!(
            h.iter()
                .all(|e| e.state == EntryState::Renamed && e.finished)
        );

        let two: Vec<Entry> = h.iter().filter(|e| e.from == "2.txt").cloned().collect();
        let r = undo(&two, &RealOps, &jdir).unwrap();
        assert_eq!(r[0].result, Ok(dir.join("2.txt")));
        assert_eq!(read(&dir.join("2.txt")), "two");

        // The original operation's entries: 2 is undone, 1 and 3 still renamed. (The undo is an
        // operation of its own in the history too.)
        let h = history(&jdir).unwrap();
        let first_op = &h.iter().find(|e| e.from == "1.txt").unwrap().op;
        let of_op: Vec<&Entry> = h.iter().filter(|e| &e.op == first_op).collect();
        let state = |n: &str| of_op.iter().find(|e| e.from == n).unwrap().state;
        assert_eq!(state("2.txt"), EntryState::Undone);
        assert_eq!(state("1.txt"), EntryState::Renamed);
        assert!(of_op.iter().all(|e| !e.is_undo));
        assert!(
            h.iter()
                .any(|e| e.is_undo && e.from == "二.txt" && e.to == "2.txt"),
            "the undo is marked as one"
        );

        let rest: Vec<Entry> = of_op.iter().map(|e| (*e).clone()).collect();
        let r = undo(&rest, &RealOps, &jdir).unwrap();
        let by = |n: &str| r.iter().find(|x| x.entry.from == n).unwrap().result.clone();
        assert_eq!(by("1.txt"), Ok(dir.join("1.txt")));
        assert_eq!(by("3.txt"), Ok(dir.join("3.txt")));
        assert_eq!(
            by("2.txt"),
            Err(UndoRefusal::NothingToUndo),
            "already undone"
        );
        assert_eq!(read(&dir.join("1.txt")), "one");
        assert_eq!(read(&dir.join("3.txt")), "three");
    }

    /// R7: a file moved to another folder after the rename gets its name back where it is now
    /// (found by its identity; NTFS).
    #[cfg(windows)]
    #[test]
    fn a_file_moved_since_is_found_by_its_identity() {
        let (tmp, dir, jdir) = setup();
        touch(&dir, "a.txt", "A");
        run(&dir, &pairs(&[("a.txt", "報告.txt")]), &RealOps, &jdir).unwrap();
        let other = tmp.path().join("other");
        std::fs::create_dir(&other).unwrap();
        std::fs::rename(dir.join("報告.txt"), other.join("報告.txt")).unwrap();

        let h = history(&jdir).unwrap();
        let r = undo(&h, &RealOps, &jdir).unwrap();
        assert_eq!(r[0].result, Ok(other.join("a.txt")));
        assert_eq!(read(&other.join("a.txt")), "A");
    }

    /// R8: when the original name is taken, nothing is overwritten and the reason is given.
    #[test]
    fn a_taken_original_name_is_refused() {
        let (_tmp, dir, jdir) = setup();
        touch(&dir, "a.txt", "A");
        run(&dir, &pairs(&[("a.txt", "b.txt")]), &RealOps, &jdir).unwrap();
        touch(&dir, "a.txt", "new file");
        let h = history(&jdir).unwrap();
        let r = undo(&h, &RealOps, &jdir).unwrap();
        assert_eq!(r[0].result, Err(UndoRefusal::NameTaken));
        assert_eq!(read(&dir.join("a.txt")), "new file");
        assert_eq!(read(&dir.join("b.txt")), "A");
    }

    /// R8: a different file now under the new name is not touched.
    #[test]
    fn a_different_file_under_the_name_is_not_touched() {
        let (_tmp, dir, jdir) = setup();
        touch(&dir, "a.txt", "A");
        run(&dir, &pairs(&[("a.txt", "b.txt")]), &RealOps, &jdir).unwrap();
        std::fs::remove_file(dir.join("b.txt")).unwrap();
        touch(&dir, "b.txt", "someone else");
        let h = history(&jdir).unwrap();
        let r = undo(&h, &RealOps, &jdir).unwrap();
        let expected = if cfg!(windows) {
            UndoRefusal::NotSameFile
        } else {
            // Without file identities the name is all there is.
            return;
        };
        assert_eq!(r[0].result, Err(expected));
        assert_eq!(read(&dir.join("b.txt")), "someone else");
        assert!(!dir.join("a.txt").exists());
    }

    /// R3 for undo: undoing a swap swaps back.
    #[test]
    fn undoing_a_swap_swaps_back() {
        let (_tmp, dir, jdir) = setup();
        touch(&dir, "a.txt", "A");
        touch(&dir, "b.txt", "B");
        run(
            &dir,
            &pairs(&[("a.txt", "b.txt"), ("b.txt", "a.txt")]),
            &RealOps,
            &jdir,
        )
        .unwrap();
        assert_eq!(read(&dir.join("a.txt")), "B");
        let h = history(&jdir).unwrap();
        let r = undo(&h, &RealOps, &jdir).unwrap();
        assert!(r.iter().all(|x| x.result.is_ok()), "{r:?}");
        assert_eq!(read(&dir.join("a.txt")), "A");
        assert_eq!(read(&dir.join("b.txt")), "B");
    }

    /// R9: a run cut short (no `Finished`, an item under its temporary name) shows in the history
    /// as stranded, and undo gives it its original name back.
    #[test]
    fn a_run_cut_short_can_be_put_back() {
        let (_tmp, dir, jdir) = setup();
        touch(&dir, "a.txt", "A");
        touch(&dir, "b.txt", "B");
        let out = run(
            &dir,
            &pairs(&[("a.txt", "b.txt"), ("b.txt", "a.txt")]),
            &RealOps,
            &jdir,
        )
        .unwrap();
        // Rewind to "crashed after the two moves out": files under their temporary names, and a
        // journal that stops there.
        let path = journal_path(&jdir, &out.op);
        let lines = read_journal(&path).unwrap();
        let JournalLine::Plan { steps, .. } = &lines[0] else {
            panic!()
        };
        std::fs::rename(dir.join("b.txt"), dir.join(&steps[0].1)).unwrap();
        std::fs::rename(dir.join("a.txt"), dir.join(&steps[1].1)).unwrap();
        let keep: Vec<String> = lines[..3]
            .iter()
            .map(|l| serde_json::to_string(l).unwrap())
            .collect();
        std::fs::write(&path, keep.join("\n") + "\n").unwrap();

        let h = history(&jdir).unwrap();
        assert!(
            h.iter()
                .all(|e| e.state == EntryState::Stranded && !e.finished),
            "{h:?}"
        );
        let r = undo(&h, &RealOps, &jdir).unwrap();
        assert!(r.iter().all(|x| x.result.is_ok()), "{r:?}");
        assert_eq!(read(&dir.join("a.txt")), "A");
        assert_eq!(read(&dir.join("b.txt")), "B");
    }

    /// Rule 5 support: the newest operation comes first, so "the last N" is the first N entries.
    #[test]
    fn newest_first_and_pruning() {
        let (_tmp, dir, jdir) = setup();
        touch(&dir, "a", "");
        touch(&dir, "b", "");
        run(&dir, &pairs(&[("a", "a1")]), &RealOps, &jdir).unwrap();
        std::thread::sleep(Duration::from_millis(5));
        run(&dir, &pairs(&[("b", "b1")]), &RealOps, &jdir).unwrap();
        let h = history(&jdir).unwrap();
        assert_eq!(h[0].from, "b");
        assert_eq!(h[1].from, "a");
        assert_eq!(prune(&jdir, 1, Duration::from_secs(3600)).unwrap(), 1);
        let h = history(&jdir).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].from, "b");
        assert_eq!(
            prune(&jdir, 10, Duration::ZERO).unwrap(),
            1,
            "older than max age"
        );
    }
}
