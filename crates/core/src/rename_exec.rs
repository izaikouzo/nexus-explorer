//! Runs a bulk rename on disk (Nexus M04): no-replace renames, temporary names for swaps and
//! chains, and a journal written before and during the run.
//!
//! - Every rename is a no-replace rename ([`RenameOps::rename_no_replace`]; on Windows
//!   `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`). A name that appeared after the preview
//!   makes that one step fail: nothing is ever overwritten (rule 1).
//! - The order comes from [`crate::bulk_rename::plan`]: swaps and chains go through temporary
//!   names in the same folder (rule 3). A temporary name that can't take its final name is put back
//!   to the original name; if even that fails it stays, and the journal says where.
//! - Before the first rename the whole plan, with each file's identity ([`FileKey`]: volume serial
//!   and 128-bit file ID), is written to the journal; every step then appends its result (rules
//!   4 and 7). One JSON object per line, one file per operation, in the journal folder.
//!
//! The journal is what undo reads later (by file identity, so a file moved since can still be
//! found where the file system supports IDs).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::bulk_rename::{Step, plan};

/// A file's identity on its volume: the volume serial number and the 128-bit file ID. Stays the
/// same across renames and moves within the volume. Not every file system has one (FAT and
/// exFAT don't give stable IDs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileKey {
    /// Volume serial number.
    pub volume: u64,
    /// File ID (`FILE_ID_128`, as a number). Written as hex text: JSON numbers (and serde's
    /// buffering of tagged enums) don't carry 128 bits.
    #[serde(with = "hex_u128")]
    pub id: u128,
}

mod hex_u128 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(v: &u128, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{v:032x}"))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u128, D::Error> {
        let text = String::deserialize(d)?;
        u128::from_str_radix(&text, 16).map_err(serde::de::Error::custom)
    }
}

/// The file system calls a bulk rename needs, so tests can stand in for the disk.
pub trait RenameOps {
    /// Renames `from` to `to`, failing (`AlreadyExists`) if `to` exists. Never replaces.
    fn rename_no_replace(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// The file's identity, if the file system has one.
    fn key(&self, path: &Path) -> Option<FileKey>;
    /// Whether something exists at `path`.
    fn exists(&self, path: &Path) -> bool;
    /// Where the file with this identity is now, on the volume of `hint` (any path on it).
    /// `None` if it can't be found (or the file system can't look files up by ID).
    fn locate(&self, key: FileKey, hint: &Path) -> Option<PathBuf> {
        let _ = (key, hint);
        None
    }
}

/// The real disk.
pub struct RealOps;

impl RenameOps for RealOps {
    fn rename_no_replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        #[cfg(windows)]
        {
            win::move_no_replace(from, to)
        }
        #[cfg(not(windows))]
        {
            if to.symlink_metadata().is_ok() {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            std::fs::rename(from, to)
        }
    }

    fn key(&self, path: &Path) -> Option<FileKey> {
        #[cfg(windows)]
        {
            win::file_key(path)
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            None
        }
    }

    fn exists(&self, path: &Path) -> bool {
        path.symlink_metadata().is_ok()
    }

    fn locate(&self, key: FileKey, hint: &Path) -> Option<PathBuf> {
        #[cfg(windows)]
        {
            win::locate(key, hint)
        }
        #[cfg(not(windows))]
        {
            let _ = (key, hint);
            None
        }
    }
}

#[cfg(windows)]
mod win {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, ExtendedFileIdType, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_128,
        FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_ID_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FileIdInfo, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFileInformationByHandleEx,
        GetFinalPathNameByHandleW, MOVE_FILE_FLAGS, MoveFileExW, OPEN_EXISTING, OpenFileById,
    };
    use windows::core::PCWSTR;

    use super::FileKey;

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    pub(super) fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (wide(from), wide(to));
        // No MOVEFILE_REPLACE_EXISTING: an existing `to` makes the call fail.
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe {
            MoveFileExW(
                PCWSTR(from.as_ptr()),
                PCWSTR(to.as_ptr()),
                MOVE_FILE_FLAGS(0),
            )
        }?;
        Ok(())
    }

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is owned and closed exactly once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    fn open_any(path: &Path) -> Option<Handle> {
        let name = wide(path);
        // Opened for attributes only (access 0), sharing everything, folders too.
        // SAFETY: `name` is NUL-terminated and outlives the call.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                None,
            )
        }
        .ok()?;
        Some(Handle(handle))
    }

    fn id_info(handle: &Handle) -> Option<FILE_ID_INFO> {
        let mut info = FILE_ID_INFO::default();
        // SAFETY: `info` is a FILE_ID_INFO of the size passed, valid for the call.
        unsafe {
            GetFileInformationByHandleEx(
                handle.0,
                FileIdInfo,
                (&raw mut info).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            )
        }
        .ok()?;
        Some(info)
    }

    /// The file with this identity, opened through any handle on its volume, by its final path.
    pub(super) fn locate(key: FileKey, hint: &Path) -> Option<std::path::PathBuf> {
        let root = hint.ancestors().last()?;
        let volume = open_any(root)?;
        if id_info(&volume)?.VolumeSerialNumber != key.volume {
            return None;
        }
        let desc = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: ExtendedFileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 {
                ExtendedFileId: FILE_ID_128 {
                    Identifier: key.id.to_le_bytes(),
                },
            },
        };
        // SAFETY: `desc` is a valid descriptor for the call; the volume handle is open.
        let file = unsafe {
            OpenFileById(
                volume.0,
                &raw const desc,
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                FILE_FLAG_BACKUP_SEMANTICS,
            )
        }
        .ok()?;
        let file = Handle(file);
        let mut buf = vec![0u16; 1024];
        loop {
            // SAFETY: `buf` is a valid writable buffer of its length.
            let n = unsafe {
                GetFinalPathNameByHandleW(file.0, &mut buf, GETFINALPATHNAMEBYHANDLE_FLAGS(0))
            } as usize;
            if n == 0 {
                return None;
            }
            if n < buf.len() {
                let text = String::from_utf16(&buf[..n]).ok()?;
                // "\\?\C:\x" -> "C:\x"; "\\?\UNC\server\share" -> "\\server\share".
                let plain = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
                    format!(r"\\{rest}")
                } else {
                    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
                };
                return Some(in_spelling_of(std::path::PathBuf::from(plain), hint));
            }
            buf.resize(n + 1, 0);
        }
    }

    /// `found` (a final path, as the file system spells it) written with `hint`'s folders where
    /// they are the same folders. The final path has the long names and the stored letter case,
    /// while the app keeps paths as it was given them, such as a temp folder under a short
    /// (8.3) name or a folder typed in another case; a file found again must compare equal to
    /// those paths (its tags are keyed by them).
    fn in_spelling_of(found: std::path::PathBuf, hint: &Path) -> std::path::PathBuf {
        let hint_dirs: Vec<(FileKey, &Path)> = hint
            .ancestors()
            .skip(1)
            .filter(|d| !d.as_os_str().is_empty())
            .filter_map(|d| Some((file_key(d)?, d)))
            .collect();
        for dir in found.ancestors().skip(1) {
            let Some(key) = file_key(dir) else {
                continue;
            };
            if let Some((_, same)) = hint_dirs.iter().find(|(k, _)| *k == key)
                && let Ok(rest) = found.strip_prefix(dir)
            {
                return same.join(rest);
            }
        }
        found
    }

    pub(super) fn file_key(path: &Path) -> Option<FileKey> {
        let handle = open_any(path)?;
        let info = id_info(&handle)?;
        let id = u128::from_le_bytes(info.FileId.Identifier);
        // FAT and exFAT have no stable IDs; a zero ID is no identity at all.
        (id != 0).then_some(FileKey {
            volume: info.VolumeSerialNumber,
            id,
        })
    }
}

/// One item of the plan: its name before and after, and its identity before the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalItem {
    /// Name before.
    pub from: String,
    /// Name after.
    pub to: String,
    /// Identity before the run (none on file systems without IDs).
    pub key: Option<FileKey>,
}

/// One line of the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum JournalLine {
    /// Written before anything is renamed.
    Plan {
        /// Operation id (also the file name).
        op: String,
        /// Milliseconds since 1970 (UTC).
        time_ms: u64,
        /// The folder.
        dir: PathBuf,
        /// The items, in the dialog's order.
        items: Vec<JournalItem>,
        /// The renames in the order they run (names only, temporary names included).
        steps: Vec<(String, String)>,
    },
    /// Step `i` of the plan is done.
    Done {
        /// Index into `steps`.
        i: usize,
    },
    /// Step `i` failed; `error` is the system's message.
    Failed {
        /// Index into `steps`.
        i: usize,
        /// What the system said.
        error: String,
    },
    /// A temporary name was put back to the item's original name after its last step failed.
    PutBack {
        /// The temporary name.
        from: String,
        /// The original name.
        to: String,
        /// Whether that worked.
        ok: bool,
    },
    /// The run ended (written last; missing means the run was cut short).
    Finished,
}

/// What a run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Operation id (the journal file is `<op>.jsonl`).
    pub op: String,
    /// Items that reached their new name: (old path, new path).
    pub renamed: Vec<(PathBuf, PathBuf)>,
    /// Items that kept their old name, or are left under a temporary name: (old path, path now,
    /// error).
    pub failed: Vec<(PathBuf, PathBuf, String)>,
}

/// Where the journal of one operation goes.
pub fn journal_path(journal_dir: &Path, op: &str) -> PathBuf {
    journal_dir.join(format!("{op}.jsonl"))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A new operation id: time and process, unique enough within one PC.
fn new_op_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SEQ: AtomicU32 = AtomicU32::new(0);
    format!(
        "{:012x}-{:x}-{:x}",
        now_ms(),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

struct Writer(File);

impl Writer {
    fn line(&mut self, line: &JournalLine) -> io::Result<()> {
        let mut text = serde_json::to_string(line).map_err(io::Error::other)?;
        text.push('\n');
        self.0.write_all(text.as_bytes())?;
        // On disk before the next rename, so a crash never loses a step that happened.
        self.0.sync_data()
    }
}

/// Renames `pairs` (old name, new name) inside `dir`. Unchanged pairs are skipped. The journal
/// goes to `journal_dir` (created if missing); if it can't be written, nothing is renamed.
pub fn run(
    dir: &Path,
    pairs: &[(String, String)],
    ops: &dyn RenameOps,
    journal_dir: &Path,
) -> io::Result<Outcome> {
    let op = new_op_id();
    let items: Vec<JournalItem> = pairs
        .iter()
        .filter(|(a, b)| a != b)
        .map(|(a, b)| JournalItem {
            from: a.clone(),
            to: b.clone(),
            key: ops.key(&dir.join(a)),
        })
        .collect();
    let changed: Vec<(String, String)> = items
        .iter()
        .map(|it| (it.from.clone(), it.to.clone()))
        .collect();
    // Temporary names that exist nowhere in the folder (unique per item through `i`).
    let steps: Vec<Step> = plan(&changed, |i| {
        let mut n = 0u32;
        loop {
            let name = format!("~nexus-rename-{op}-{i}-{n}.tmp");
            if !ops.exists(&dir.join(&name)) {
                return name;
            }
            n += 1;
        }
    });

    std::fs::create_dir_all(journal_dir)?;
    let mut journal = Writer(
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(journal_path(journal_dir, &op))?,
    );
    journal.line(&JournalLine::Plan {
        op: op.clone(),
        time_ms: now_ms(),
        dir: dir.to_path_buf(),
        items: items.clone(),
        steps: steps
            .iter()
            .map(|s| (s.from.clone(), s.to.clone()))
            .collect(),
    })?;

    // Where each item is now (by its original name), as the steps go.
    let mut at: std::collections::HashMap<String, String> = items
        .iter()
        .map(|it| (it.from.clone(), it.from.clone()))
        .collect();
    let mut errors: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for (i, step) in steps.iter().enumerate() {
        // The item this step moves: the one whose current name is `from`.
        let Some(owner) = at
            .iter()
            .find(|(_, now)| **now == step.from)
            .map(|(orig, _)| orig.clone())
        else {
            continue; // an earlier step of this item failed; its later steps don't run
        };
        if errors.contains_key(&owner) {
            continue;
        }
        match ops.rename_no_replace(&dir.join(&step.from), &dir.join(&step.to)) {
            Ok(()) => {
                journal.line(&JournalLine::Done { i })?;
                at.insert(owner, step.to.clone());
            }
            Err(e) => {
                journal.line(&JournalLine::Failed {
                    i,
                    error: e.to_string(),
                })?;
                errors.insert(owner.clone(), e.to_string());
                // A failed move-in leaves the item under its temporary name: put it back to its
                // original name (if that is free now; never over another file).
                if step.from != owner {
                    let ok = ops
                        .rename_no_replace(&dir.join(&step.from), &dir.join(&owner))
                        .is_ok();
                    journal.line(&JournalLine::PutBack {
                        from: step.from.clone(),
                        to: owner.clone(),
                        ok,
                    })?;
                    if ok {
                        at.insert(owner.clone(), owner);
                    }
                }
            }
        }
    }
    journal.line(&JournalLine::Finished)?;

    let mut outcome = Outcome {
        op,
        renamed: Vec::new(),
        failed: Vec::new(),
    };
    for it in &items {
        let now = &at[&it.from];
        match errors.get(&it.from) {
            None => outcome.renamed.push((dir.join(&it.from), dir.join(&it.to))),
            Some(e) => outcome
                .failed
                .push((dir.join(&it.from), dir.join(now), e.clone())),
        }
    }
    Ok(outcome)
}

/// Reads one operation's journal back.
pub fn read_journal(path: &Path) -> io::Result<Vec<JournalLine>> {
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str, body: &str) {
        std::fs::write(dir.join(name), body).unwrap();
    }
    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap()
    }
    fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
        p.iter()
            .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
            .collect()
    }
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    /// R3: a swap (a↔b) and a chain (x→y→z) end with every file under its new name, contents
    /// following the files, and no temporary name left.
    #[test]
    fn swaps_and_chains_end_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, jdir) = (tmp.path().join("d"), tmp.path().join("j"));
        std::fs::create_dir(&dir).unwrap();
        for (n, b) in [
            ("a.txt", "A"),
            ("b.txt", "B"),
            ("x.txt", "X"),
            ("y.txt", "Y"),
        ] {
            touch(&dir, n, b);
        }
        let out = run(
            &dir,
            &pairs(&[
                ("a.txt", "b.txt"),
                ("b.txt", "a.txt"),
                ("x.txt", "y.txt"),
                ("y.txt", "z.txt"),
            ]),
            &RealOps,
            &jdir,
        )
        .unwrap();
        assert!(out.failed.is_empty(), "{:?}", out.failed);
        assert_eq!(out.renamed.len(), 4);
        assert_eq!(names(&dir), ["a.txt", "b.txt", "y.txt", "z.txt"]);
        assert_eq!(read(&dir, "b.txt"), "A");
        assert_eq!(read(&dir, "a.txt"), "B");
        assert_eq!(read(&dir, "y.txt"), "X");
        assert_eq!(read(&dir, "z.txt"), "Y");
    }

    /// R1: a name that appeared after the preview is never overwritten; that item keeps its old
    /// name and is reported, the rest go ahead.
    #[test]
    fn a_name_taken_after_the_preview_is_not_overwritten() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, jdir) = (tmp.path().join("d"), tmp.path().join("j"));
        std::fs::create_dir(&dir).unwrap();
        touch(&dir, "1.txt", "one");
        touch(&dir, "2.txt", "two");
        touch(&dir, "報告.txt", "someone else's"); // appeared after the preview
        let out = run(
            &dir,
            &pairs(&[("1.txt", "報告.txt"), ("2.txt", "二.txt")]),
            &RealOps,
            &jdir,
        )
        .unwrap();
        assert_eq!(read(&dir, "報告.txt"), "someone else's");
        assert_eq!(read(&dir, "1.txt"), "one");
        assert_eq!(read(&dir, "二.txt"), "two");
        assert_eq!(out.renamed, [(dir.join("2.txt"), dir.join("二.txt"))]);
        assert_eq!(out.failed.len(), 1);
        assert_eq!(out.failed[0].0, dir.join("1.txt"));
        assert_eq!(
            out.failed[0].1,
            dir.join("1.txt"),
            "still under its old name"
        );
    }

    /// R3 with a failure: in a swap where the other file's name gets taken in between, the item
    /// whose move-in fails is put back to its old name, not left under a temporary name.
    #[test]
    fn a_failed_move_in_is_put_back() {
        struct Blocking<'a>(&'a Path);
        impl RenameOps for Blocking<'_> {
            fn rename_no_replace(&self, from: &Path, to: &Path) -> io::Result<()> {
                // Refuse the final move into "b.txt" (as if another program took it).
                if to == self.0.join("b.txt") && from.to_string_lossy().contains("~nexus-rename-") {
                    return Err(io::Error::from(io::ErrorKind::AlreadyExists));
                }
                RealOps.rename_no_replace(from, to)
            }
            fn key(&self, path: &Path) -> Option<FileKey> {
                RealOps.key(path)
            }
            fn exists(&self, path: &Path) -> bool {
                RealOps.exists(path)
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let (dir, jdir) = (tmp.path().join("d"), tmp.path().join("j"));
        std::fs::create_dir(&dir).unwrap();
        touch(&dir, "a.txt", "A");
        touch(&dir, "b.txt", "B");
        let out = run(
            &dir,
            &pairs(&[("a.txt", "b.txt"), ("b.txt", "a.txt")]),
            &Blocking(&dir),
            &jdir,
        )
        .unwrap();
        // a could not take "b.txt", so it went back to "a.txt"; then b could not take "a.txt" (A is
        // back) and could not go back to "b.txt" either (still refused), so it stays under its
        // temporary name. Nothing lost, nothing overwritten, and the outcome says where B is.
        assert_eq!(read(&dir, "a.txt"), "A");
        let all = names(&dir);
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(out.failed.len(), 2);
        assert!(out.renamed.is_empty());
        let (_, b_now, _) = out
            .failed
            .iter()
            .find(|f| f.0 == dir.join("b.txt"))
            .unwrap();
        assert_eq!(std::fs::read_to_string(b_now).unwrap(), "B");
        // The journal records the failure and the attempt to put it back.
        let lines = read_journal(&journal_path(&jdir, &out.op)).unwrap();
        assert!(
            lines
                .iter()
                .any(|l| matches!(l, JournalLine::Failed { .. }))
        );
        assert!(
            lines
                .iter()
                .any(|l| matches!(l, JournalLine::PutBack { .. }))
        );
    }

    /// R5 / rule 7: the plan (with file identities where the disk has them) is on disk before
    /// the renames, every step is recorded, and the run ends with `Finished`.
    #[test]
    fn the_journal_records_plan_steps_and_end() {
        let tmp = tempfile::tempdir().unwrap();
        let (dir, jdir) = (tmp.path().join("d"), tmp.path().join("j"));
        std::fs::create_dir(&dir).unwrap();
        touch(&dir, "a.txt", "A");
        touch(&dir, "keep.txt", "K");
        let out = run(
            &dir,
            &pairs(&[("a.txt", "あ.txt"), ("keep.txt", "keep.txt")]),
            &RealOps,
            &jdir,
        )
        .unwrap();
        let lines = read_journal(&journal_path(&jdir, &out.op)).unwrap();
        let JournalLine::Plan {
            op,
            dir: d,
            items,
            steps,
            ..
        } = &lines[0]
        else {
            panic!("first line is the plan: {lines:?}");
        };
        assert_eq!(op, &out.op);
        assert_eq!(d, &dir);
        assert_eq!(items.len(), 1, "unchanged names are left out");
        assert_eq!(items[0].from, "a.txt");
        assert_eq!(items[0].to, "あ.txt");
        if cfg!(windows) {
            assert!(items[0].key.is_some(), "NTFS gives a file identity");
        }
        assert_eq!(steps, &[("a.txt".to_string(), "あ.txt".to_string())]);
        assert_eq!(lines[1], JournalLine::Done { i: 0 });
        assert_eq!(lines.last(), Some(&JournalLine::Finished));
    }

    /// The identity stays the same across a rename (what undo relies on).
    /// A file identity survives the journal's round trip (128-bit IDs included).
    #[test]
    fn a_file_key_round_trips_through_the_journal() {
        let line = JournalLine::Plan {
            op: "x".into(),
            time_ms: 1,
            dir: PathBuf::from(r"C:\d"),
            items: vec![JournalItem {
                from: "a".into(),
                to: "b".into(),
                key: Some(FileKey {
                    volume: 0xABCD,
                    id: u128::MAX - 7,
                }),
            }],
            steps: vec![("a".into(), "b".into())],
        };
        let text = serde_json::to_string(&line).unwrap();
        assert_eq!(serde_json::from_str::<JournalLine>(&text).unwrap(), line);
    }

    #[cfg(windows)]
    #[test]
    fn the_file_key_follows_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        touch(tmp.path(), "a.txt", "A");
        let before = RealOps.key(&tmp.path().join("a.txt")).unwrap();
        RealOps
            .rename_no_replace(&tmp.path().join("a.txt"), &tmp.path().join("b.txt"))
            .unwrap();
        assert_eq!(RealOps.key(&tmp.path().join("b.txt")), Some(before));
        assert!(RealOps.key(&tmp.path().join("a.txt")).is_none());
    }

    /// A file found again by its identity keeps the folders as the app spelled them (here in
    /// another letter case; on CI the temp folder is under an 8.3 name), not as the file system
    /// stores them, so it compares equal to the paths tags are kept under.
    #[cfg(windows)]
    #[test]
    fn a_located_file_keeps_the_spelling_of_its_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let stored = tmp.path().join("Folder");
        std::fs::create_dir(&stored).unwrap();
        std::fs::create_dir(tmp.path().join("Other")).unwrap();
        touch(&stored, "a.txt", "A");
        let key = RealOps.key(&stored.join("a.txt")).unwrap();
        let spelled = tmp.path().join("FOLDER");

        RealOps
            .rename_no_replace(&stored.join("a.txt"), &stored.join("z.txt"))
            .unwrap();
        let hint = spelled.join("a.txt");
        assert_eq!(RealOps.locate(key, &hint), Some(spelled.join("z.txt")));

        std::fs::rename(stored.join("z.txt"), tmp.path().join("Other").join("z.txt")).unwrap();
        assert_eq!(
            RealOps.locate(key, &hint),
            Some(tmp.path().join("Other").join("z.txt")),
            "moved: the folders they share keep the hint's spelling"
        );
    }
}
