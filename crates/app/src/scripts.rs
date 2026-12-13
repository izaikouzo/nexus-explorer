//! User scripts (Nexus M06): programs in the `scripts` folder of Nexus's roaming data
//! (`%APPDATA%\NEXUS Explorer\scripts\`) show under "Scripts" in the
//! right-click menu and run on the selected items. The rules, after Luciole's:
//!
//! - Only that folder, and only what lies directly in it: no links, junctions or other reparse
//!   points, and a script that moved out of it by the time it runs isn't run.
//! - Each selected item's full path is its own argument; no command line is put together from
//!   them (`.bat` and `.cmd` files go through the standard library's escaping, which refuses an
//!   argument it can't pass safely).
//! - A file downloaded from the internet (Mark of the Web, zone 3 or 4) isn't run until the user
//!   unblocks it in its Properties. PowerShell scripts run with the `RemoteSigned` policy, which
//!   says the same.
//! - The folder is in the user's own profile, which only they (and administrators) can write.

use std::path::{Path, PathBuf};

/// Kinds of file that run, by extension.
const KINDS: [&str; 4] = ["ps1", "bat", "cmd", "exe"];
/// Scripts listed at most.
const MAX: usize = 30;

/// A script in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Script {
    /// The file name without its extension.
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

/// Why a script didn't run.
#[derive(Debug)]
pub(crate) enum RunError {
    /// It isn't directly in the scripts folder (any more), or it's a link.
    NotInFolder,
    /// Downloaded from the internet and not unblocked.
    Blocked,
    /// Windows couldn't start it.
    Start(std::io::Error),
}

/// The scripts folder (none in tests).
pub(crate) fn dir() -> Option<PathBuf> {
    if cfg!(test) {
        None
    } else {
        crate::paths::roaming_file("scripts")
    }
}

/// The scripts in the folder, by name.
pub(crate) fn list() -> Vec<Script> {
    dir().map_or_else(Vec::new, |d| list_in(&d))
}

fn list_in(dir: &Path) -> Vec<Script> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<Script> = entries
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.is_file() && !is_reparse(&m)))
        .map(|e| e.path())
        .filter(|p| kind_of(p).is_some())
        .filter_map(|path| {
            let name = path.file_stem()?.to_string_lossy().into_owned();
            Some(Script { name, path })
        })
        .collect();
    found.sort_by_key(|s| s.name.to_lowercase());
    found.truncate(MAX);
    found
}

fn kind_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    KINDS.into_iter().find(|k| *k == ext)
}

fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt as _;
    const REPARSE_POINT: u32 = 0x400;
    meta.file_type().is_symlink() || meta.file_attributes() & REPARSE_POINT != 0
}

/// Whether `path` was downloaded from the internet and not unblocked (its `Zone.Identifier`
/// stream names zone 3, internet, or 4, restricted).
fn downloaded(path: &Path) -> bool {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    std::fs::read_to_string(&stream).is_ok_and(|text| {
        text.lines()
            .filter_map(|l| l.trim().strip_prefix("ZoneId="))
            .any(|zone| matches!(zone.trim(), "3" | "4"))
    })
}

/// Runs `script` on `targets` (each its own argument) in the folder `cwd`, without waiting.
pub(crate) fn run(script: &Path, targets: &[PathBuf], cwd: &Path) -> Result<(), RunError> {
    let folder = dir().ok_or(RunError::NotInFolder)?;
    run_in(&folder, script, targets, cwd)
}

fn run_in(folder: &Path, script: &Path, targets: &[PathBuf], cwd: &Path) -> Result<(), RunError> {
    let meta = std::fs::symlink_metadata(script).map_err(|_err| RunError::NotInFolder)?;
    let inside = script
        .parent()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .zip(std::fs::canonicalize(folder).ok())
        .is_some_and(|(a, b)| a == b);
    if !inside || !meta.is_file() || is_reparse(&meta) {
        return Err(RunError::NotInFolder);
    }
    if downloaded(script) {
        return Err(RunError::Blocked);
    }
    let mut command = match kind_of(script) {
        Some("ps1") => {
            let mut c = std::process::Command::new("powershell.exe");
            c.args(["-NoProfile", "-ExecutionPolicy", "RemoteSigned", "-File"])
                .arg(script);
            c
        }
        Some(_) => std::process::Command::new(script),
        None => return Err(RunError::NotInFolder),
    };
    command.args(targets).current_dir(cwd);
    command.spawn().map(drop).map_err(RunError::Start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_scripts_directly_in_the_folder_are_listed_and_run() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        std::fs::write(
            p("b tool.cmd"),
            "@echo off\r\necho %1> \"%~dp0out.txt\"\r\n",
        )
        .unwrap();
        std::fs::write(p("A.ps1"), "").unwrap();
        std::fs::write(p("notes.txt"), "").unwrap();
        std::fs::create_dir(p("sub")).unwrap();
        std::fs::write(p("sub").join("deep.cmd"), "").unwrap();
        let names: Vec<String> = list_in(dir.path()).into_iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            ["A", "b tool"],
            "by name, scripts only, not in subfolders"
        );

        // Run with an argument holding a space: it arrives as one argument.
        let target = p("x y.txt");
        run_in(
            dir.path(),
            &p("b tool.cmd"),
            std::slice::from_ref(&target),
            dir.path(),
        )
        .unwrap();
        let out = p("out.txt");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !out.exists() {
            assert!(std::time::Instant::now() < deadline, "the script ran");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
        let written = std::fs::read_to_string(&out).unwrap();
        assert!(written.contains("x y.txt"), "{written}");

        assert!(matches!(
            run_in(dir.path(), &p("sub").join("deep.cmd"), &[], dir.path()),
            Err(RunError::NotInFolder)
        ));
        // Marked as downloaded from the internet: not run.
        let mut zone = p("A.ps1").into_os_string();
        zone.push(":Zone.Identifier");
        std::fs::write(&zone, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(matches!(
            run_in(dir.path(), &p("A.ps1"), &[], dir.path()),
            Err(RunError::Blocked)
        ));
    }
}
