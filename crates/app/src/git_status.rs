//! Git state of the items in a folder (Nexus M06), ported from rustyfiles (`rf-win/src/git.rs`,
//! MIT, see THIRD_PARTY_NOTICES.md): the user's own `git status --porcelain=v2` is run, not a
//! linked library, so the answer matches the command line (ignore rules, submodules, sparse
//! checkouts). A repository's own settings that would run a program during `status` (a file
//! monitor, clean filters) are switched off: a downloaded project can't start anything by being
//! browsed. Only the status is read; nothing here changes a repository. Background thread only.

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FileState {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Ignored,
    Conflicted,
}

impl FileState {
    /// Priority when folding several descendants into one folder state.
    const fn rank(self) -> u8 {
        match self {
            Self::Conflicted => 4,
            Self::Modified | Self::Added | Self::Deleted | Self::Renamed => 3,
            Self::Untracked => 2,
            Self::Ignored => 1,
        }
    }

    /// The letter shown after an item's name, as `git status --short` writes it (`?` untracked,
    /// `!` ignored, `U` conflicted).
    pub(crate) const fn letter(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Untracked => "?",
            Self::Ignored => "!",
            Self::Conflicted => "U",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct GitStatus {
    /// Repository root the paths below are relative to.
    pub(crate) root: PathBuf,
    /// Current branch, or `HEAD (abc1234)` when detached.
    pub(crate) branch: String,
    pub(crate) ahead: u32,
    pub(crate) behind: u32,
    /// Repo-relative path -> state. Untracked / ignored folders appear as one entry for the
    /// whole folder (git collapses them), not per file.
    pub(crate) files: HashMap<PathBuf, FileState>,
    /// Derived: repo-relative folder -> aggregated state of tracked-or-untracked descendants
    /// (ignored descendants do not propagate). Built by [`GitStatus::reindex`].
    pub(crate) dirs: HashMap<PathBuf, FileState>,
}

impl GitStatus {
    /// Rebuilds [`dirs`](Self::dirs) from [`files`](Self::files). Call after editing `files`.
    pub(crate) fn reindex(&mut self) {
        let mut dirs: HashMap<PathBuf, FileState> = HashMap::new();
        for (p, &st) in &self.files {
            if st == FileState::Ignored {
                continue;
            }
            // Any change below a folder shows the folder as Modified; Untracked / Conflicted stay.
            let folded = match st {
                FileState::Conflicted => FileState::Conflicted,
                FileState::Untracked => FileState::Untracked,
                _ => FileState::Modified,
            };
            for a in p.ancestors().skip(1) {
                if a.as_os_str().is_empty() {
                    break;
                }
                dirs.entry(a.to_path_buf())
                    .and_modify(|cur| {
                        if folded.rank() > cur.rank()
                            || (folded.rank() == cur.rank() && folded == FileState::Modified)
                        {
                            *cur = folded;
                        }
                    })
                    .or_insert(folded);
            }
        }
        self.dirs = dirs;
    }
}

/// Walks up from `dir` looking for a `.git` entry (directory, or file for worktrees and
/// submodules). Pure filesystem check, cheap enough for every navigation.
pub(crate) fn repo_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|a| a.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Settings in a repository's own `.git/config` that make `git status` run a program: a
/// file monitor, and clean / process filters (status runs them to compare files). A folder
/// someone else made (a downloaded project) could start anything that way just by being
/// browsed; for the status we read they are switched off.
fn neutralize_repo_programs(c: &mut Command, root: &Path) {
    c.args([
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.untrackedCache=false",
    ]);
    let config = std::fs::read_to_string(root.join(".git").join("config")).unwrap_or_default();
    for line in config.lines() {
        let l = line.trim();
        // [filter "lfs"]
        let Some(rest) = l.strip_prefix("[filter") else {
            continue;
        };
        let name = rest.trim().trim_end_matches(']').trim().trim_matches('"');
        if name.is_empty() || name.contains(['\n', '\0']) {
            continue;
        }
        for key in ["clean", "smudge", "process"] {
            c.args(["-c", &format!("filter.{name}.{key}=")]);
        }
        c.args(["-c", &format!("filter.{name}.required=false")]);
    }
}

fn git_cmd(root: &Path) -> Command {
    let mut c = Command::new("git");
    neutralize_repo_programs(&mut c, root);
    c.arg("--no-optional-locks")
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    c
}

/// Runs `git status` for the repository at `repo_root` (use [`repo_root`] to find it).
/// Errors when git is not installed or the command fails.
pub(crate) fn status(repo_root: &Path) -> std::io::Result<GitStatus> {
    let out = git_cmd(repo_root)
        .args([
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=normal",
            "--ignored=traditional",
        ])
        .output()?;
    if !out.status.success() {
        return Err(std::io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ));
    }
    Ok(parse_porcelain_v2(repo_root, &out.stdout))
}

const fn map_xy(kind: char, x: char, y: char) -> FileState {
    if kind == '2' {
        FileState::Renamed
    } else if x == 'D' || y == 'D' {
        FileState::Deleted
    } else if x == 'A' || y == 'A' {
        FileState::Added
    } else {
        FileState::Modified
    }
}

/// Parses `git status --porcelain=v2 --branch -z` output. Tolerant: unknown or malformed
/// records are skipped.
pub(crate) fn parse_porcelain_v2(root: &Path, raw: &[u8]) -> GitStatus {
    let text = String::from_utf8_lossy(raw);
    let mut st = GitStatus {
        root: root.to_path_buf(),
        ..Default::default()
    };
    let mut oid = String::new();
    let mut recs = text.split('\0');
    while let Some(rec) = recs.next() {
        if rec.is_empty() {
            continue;
        }
        if let Some(h) = rec.strip_prefix("# ") {
            if let Some(v) = h.strip_prefix("branch.oid ") {
                oid = v.to_string();
            } else if let Some(v) = h.strip_prefix("branch.head ") {
                st.branch = v.to_string();
            } else if let Some(v) = h.strip_prefix("branch.ab ") {
                for tok in v.split_whitespace() {
                    if let Some(n) = tok.strip_prefix('+') {
                        st.ahead = n.parse().unwrap_or(0);
                    } else if let Some(n) = tok.strip_prefix('-') {
                        st.behind = n.parse().unwrap_or(0);
                    }
                }
            }
            continue;
        }
        let mut chars = rec.chars();
        let kind = chars.next().unwrap_or(' ');
        let (state, path) = match kind {
            '1' => {
                // 1 XY sub mH mI mW hH hI path  (path may contain spaces => splitn(9))
                let f: Vec<&str> = rec.splitn(9, ' ').collect();
                if f.len() < 9 {
                    continue;
                }
                let mut xy = f[1].chars();
                (
                    map_xy('1', xy.next().unwrap_or('.'), xy.next().unwrap_or('.')),
                    f[8],
                )
            }
            '2' => {
                // 2 XY sub mH mI mW hH hI Xscore path \0 origPath
                let f: Vec<&str> = rec.splitn(10, ' ').collect();
                let _orig = recs.next(); // consumed: the old path is not a separate record
                if f.len() < 10 {
                    continue;
                }
                (FileState::Renamed, f[9])
            }
            'u' => {
                // u XY sub m1 m2 m3 mW h1 h2 h3 path
                let f: Vec<&str> = rec.splitn(11, ' ').collect();
                if f.len() < 11 {
                    continue;
                }
                (FileState::Conflicted, f[10])
            }
            '?' => match rec.get(2..) {
                Some(p) => (FileState::Untracked, p),
                None => continue,
            },
            '!' => match rec.get(2..) {
                Some(p) => (FileState::Ignored, p),
                None => continue,
            },
            _ => continue,
        };
        let p = path.trim_end_matches('/');
        if !p.is_empty() {
            st.files.insert(PathBuf::from(p), state);
        }
    }
    if st.branch == "(detached)" {
        let short: String = oid.chars().take(7).collect();
        st.branch = if short.is_empty() {
            "HEAD".into()
        } else {
            format!("HEAD ({short})")
        };
    }
    st.reindex();
    st
}

/// `path` relative to `root`, comparing components case-insensitively (Windows).
fn rel_to(root: &Path, path: &Path) -> Option<PathBuf> {
    let mut rc = root.components();
    let mut pc = path.components();
    loop {
        match (rc.next(), pc.next()) {
            (None, rest) => {
                let mut out = PathBuf::new();
                if let Some(c) = rest {
                    out.push(c.as_os_str());
                }
                out.extend(pc.map(std::path::Component::as_os_str));
                return Some(out);
            }
            (Some(a), Some(b)) if a.as_os_str().eq_ignore_ascii_case(b.as_os_str()) => {}
            _ => return None,
        }
    }
}

/// State of the entry `name` inside the listed folder `dir` (absolute path inside the repo).
/// Files report their own state. Folders report the aggregate of their descendants (any
/// changed descendant -> `Modified`, conflict wins, then `Untracked`); a folder inside an
/// untracked or ignored folder inherits that state. `None` = clean / not in the repo.
pub(crate) fn state_for_child(status: &GitStatus, dir: &Path, name: &str) -> Option<FileState> {
    let child = rel_to(&status.root, dir)?.join(name);
    if let Some(&s) = status.files.get(&child) {
        return Some(s);
    }
    // Inside a collapsed untracked / ignored folder?
    for a in child.ancestors().skip(1) {
        if a.as_os_str().is_empty() {
            break;
        }
        if let Some(&s @ (FileState::Untracked | FileState::Ignored)) = status.files.get(a) {
            return Some(s);
        }
    }
    status.dirs.get(&child).copied()
}

#[cfg(test)]
mod parse_tests {
    use std::path::{Path, PathBuf};

    use super::{FileState, parse_porcelain_v2, state_for_child};

    #[test]
    fn porcelain_v2_records_and_the_branch_are_read() {
        let raw = b"# branch.oid 0123456789abcdef\0# branch.head main\0# branch.ab +2 -1\0\
1 .M N... 100644 100644 100644 aaa bbb src/a b.rs\0\
2 R. N... 100644 100644 100644 aaa bbb R100 new.rs\0old.rs\0\
u UU N... 100644 100644 100644 100644 aaa bbb ccc both.rs\0\
? notes/\0! target/\0";
        let st = parse_porcelain_v2(Path::new(r"C:\repo"), raw);
        assert_eq!((st.branch.as_str(), st.ahead, st.behind), ("main", 2, 1));
        assert_eq!(
            st.files.get(&PathBuf::from("src/a b.rs")),
            Some(&FileState::Modified)
        );
        assert_eq!(
            st.files.get(&PathBuf::from("new.rs")),
            Some(&FileState::Renamed)
        );
        assert!(
            !st.files.contains_key(&PathBuf::from("old.rs")),
            "the old name is not a record"
        );
        assert_eq!(
            st.files.get(&PathBuf::from("both.rs")),
            Some(&FileState::Conflicted)
        );
        assert_eq!(
            state_for_child(&st, Path::new(r"C:\repo\notes\deep"), "x.txt"),
            Some(FileState::Untracked)
        );
        assert_eq!(
            state_for_child(&st, Path::new(r"C:\repo"), "target"),
            Some(FileState::Ignored)
        );
        assert_eq!(
            state_for_child(&st, Path::new(r"C:\repo"), "src"),
            Some(FileState::Modified)
        );
        let detached = parse_porcelain_v2(
            Path::new(r"C:\repo"),
            b"# branch.oid 0123456789abcdef\0# branch.head (detached)\0",
        );
        assert_eq!(detached.branch, "HEAD (0123456)");
    }
}
