//! Files with the same contents (Nexus M06): under one folder, files of the same size are read
//! (first their beginning, then, where that matches too, the whole file) and grouped by a SHA-256
//! of what they hold. Only finds and lists: nothing is moved or deleted. Links and junctions aren't
//! followed, and online-only cloud files aren't read (that would download them). Background
//! thread only.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

/// Files looked at, at most; past that the search stops and says so.
pub(crate) const MAX_FILES: usize = 200_000;
/// Bytes read first from each file of a size two or more files share.
const HEAD: usize = 64 * 1024;

/// Files whose contents are the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Group {
    /// Each file's size in bytes.
    pub(crate) size: u64,
    /// Sorted by path.
    pub(crate) paths: Vec<PathBuf>,
}

impl Group {
    /// Bytes the copies take beyond one of them.
    pub(crate) const fn spare(&self) -> u64 {
        self.size * (self.paths.len() as u64 - 1)
    }
}

/// What a search found.
#[derive(Debug, Default)]
pub(crate) struct Found {
    /// Largest spare space first.
    pub(crate) groups: Vec<Group>,
    /// Files looked at.
    pub(crate) files: usize,
    /// Stopped at [`MAX_FILES`].
    pub(crate) capped: bool,
    /// Files or folders that couldn't be read.
    pub(crate) unreadable: usize,
}

/// Looks under `root` for files with the same contents. `progress` hears how many files have been
/// looked at (now and then); `cancel` stops it, with what was found by then.
pub(crate) fn find(root: &Path, cancel: &AtomicBool, progress: &dyn Fn(usize)) -> Found {
    let mut found = Found::default();
    // 1. Every file, by size.
    let mut by_size: std::collections::HashMap<u64, Vec<PathBuf>> =
        std::collections::HashMap::new();
    let mut dirs = vec![root.to_path_buf()];
    'walk: while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            found.unreadable += 1;
            continue;
        };
        for entry in entries.flatten() {
            if cancel.load(Ordering::Relaxed) {
                break 'walk;
            }
            let Ok(meta) = entry.metadata() else {
                found.unreadable += 1;
                continue;
            };
            if skipped(&meta) {
                continue;
            }
            if meta.is_dir() {
                dirs.push(entry.path());
            } else if meta.is_file() {
                found.files += 1;
                if found.files % 500 == 0 {
                    progress(found.files);
                }
                if meta.len() > 0 {
                    by_size.entry(meta.len()).or_default().push(entry.path());
                }
                if found.files >= MAX_FILES {
                    found.capped = true;
                    break 'walk;
                }
            }
        }
    }
    progress(found.files);
    // 2. Same size: the same beginning. 3. Same beginning of a longer file: the same whole.
    for (size, paths) in by_size.into_iter().filter(|(_, p)| p.len() > 1) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        for same_head in same_digest(&paths, Some(HEAD), &mut found.unreadable) {
            let same = if size as usize <= HEAD {
                vec![same_head]
            } else {
                same_digest(&same_head, None, &mut found.unreadable)
            };
            for mut paths in same {
                paths.sort();
                found.groups.push(Group { size, paths });
            }
        }
    }
    found.groups.sort_by(|a, b| {
        b.spare()
            .cmp(&a.spare())
            .then_with(|| a.paths.cmp(&b.paths))
    });
    found
}

/// Links, junctions and other reparse points (not followed), and online-only cloud files (not
/// downloaded).
fn skipped(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const REPARSE_POINT: u32 = 0x400;
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    meta.file_type().is_symlink()
        || meta.file_attributes()
            & (REPARSE_POINT | OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS)
            != 0
}

/// `paths` grouped by the digest of their first `limit` bytes (all of them for `None`); only
/// groups of two or more.
fn same_digest(
    paths: &[PathBuf],
    limit: Option<usize>,
    unreadable: &mut usize,
) -> Vec<Vec<PathBuf>> {
    let mut by_digest: std::collections::HashMap<[u8; 32], Vec<PathBuf>> =
        std::collections::HashMap::new();
    for path in paths {
        match digest(path, limit) {
            Ok(d) => by_digest.entry(d).or_default().push(path.clone()),
            Err(_) => *unreadable += 1,
        }
    }
    by_digest.into_values().filter(|p| p.len() > 1).collect()
}

fn digest(path: &Path, limit: Option<usize>) -> std::io::Result<[u8; 32]> {
    let file = std::fs::File::open(path)?;
    let mut reader: Box<dyn Read> = match limit {
        Some(n) => Box::new(file.take(n as u64)),
        None => Box::new(file),
    };
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_with_the_same_contents_are_grouped() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        std::fs::create_dir(p("sub")).unwrap();
        std::fs::write(p("a.txt"), "hello").unwrap();
        std::fs::write(p("sub/b.txt"), "hello").unwrap();
        std::fs::write(p("c.txt"), "hellp").unwrap(); // same size, other contents
        std::fs::write(p("empty1"), "").unwrap();
        std::fs::write(p("empty2"), "").unwrap(); // empty files aren't duplicates worth a line
        let big = vec![7u8; 100_000];
        std::fs::write(p("d.bin"), &big).unwrap();
        std::fs::write(p("sub/e.bin"), &big).unwrap();
        let mut tail = big;
        *tail.last_mut().unwrap() = 8; // the same first 64 KB, not the same whole
        std::fs::write(p("f.bin"), &tail).unwrap();

        let calls = std::cell::Cell::new(0);
        let found = find(dir.path(), &AtomicBool::new(false), &|_| {
            calls.set(calls.get() + 1);
        });
        assert_eq!(found.files, 8);
        assert!(!found.capped);
        assert!(calls.get() >= 1, "progress heard at the end");
        assert_eq!(
            found.groups,
            [
                Group {
                    size: 100_000,
                    paths: vec![p("d.bin"), p("sub").join("e.bin")]
                },
                Group {
                    size: 5,
                    paths: vec![p("a.txt"), p("sub").join("b.txt")]
                },
            ]
        );
        assert_eq!(found.groups[0].spare(), 100_000);

        let cancelled = find(dir.path(), &AtomicBool::new(true), &|_| {});
        assert!(
            cancelled.groups.is_empty(),
            "cancelled before anything was read"
        );
    }
}
