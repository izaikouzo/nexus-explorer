//! Nexus: limits what the service sends to what the connected user could list themselves.
//!
//! The service reads the MFT and the change journal as SYSTEM, so it sees every folder on the
//! volume, including ones the user can't open (another program's data, a folder only an
//! administrator may read). Nexus walking the drive as the user never sees inside those, and
//! neither may the service on the user's behalf: a folder whose contents the user can't list is
//! sent by name only, as a walk finds it.
//!
//! Whether the user may list a folder is the same check Windows makes: `AccessCheck` of the
//! folder's security descriptor against the user's token (an identification token from the pipe:
//! the service never acts with the user's rights) for `FILE_LIST_DIRECTORY`. Folders sharing a
//! security id in the MFT share one descriptor on NTFS, so the listing checks each id once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{
    AccessCheck, DACL_SECURITY_INFORMATION, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION,
    GetFileSecurityW, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET, PSECURITY_DESCRIPTOR,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_LIST_DIRECTORY,
};
use windows::core::{BOOL, PCWSTR};

use crate::sec::OwnedHandle;

/// Folders checked by path (journal changes) at most remembered; then the memory starts over.
const PATHS_MAX: usize = 50_000;

/// The connected user's token and what was already decided for it.
pub(crate) struct Access {
    /// An impersonation token of the user (identification level is enough for `AccessCheck`).
    token: OwnedHandle,
    /// MFT security id to whether the user may list a folder with it.
    by_id: Mutex<HashMap<u32, bool>>,
    /// Folder path (lowercase) to whether the user may list it, for changes.
    by_path: Mutex<HashMap<PathBuf, bool>>,
    /// Checks that failed because the descriptor couldn't be read (counted as not allowed).
    unreadable: std::sync::atomic::AtomicUsize,
}

impl Access {
    /// `token`: an impersonation token of the user, opened with `TOKEN_QUERY`.
    pub(crate) fn new(token: OwnedHandle) -> Self {
        Self {
            token,
            by_id: Mutex::new(HashMap::new()),
            by_path: Mutex::new(HashMap::new()),
            unreadable: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// How many folders' descriptors couldn't be read so far (each counted as not allowed).
    pub(crate) fn unreadable(&self) -> usize {
        self.unreadable.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether the user may list folder `dir`, whose MFT security id is `security_id` (0 when
    /// unknown: checked by path).
    pub(crate) fn can_list(&self, dir: &Path, security_id: u32) -> bool {
        if security_id == 0 {
            return self.can_list_path(dir);
        }
        if let Some(&known) = self.by_id.lock().get(&security_id) {
            return known;
        }
        // Remembered for the id only when the descriptor was read: one folder that couldn't be
        // read (a path that changed meanwhile) must not close every folder sharing its
        // descriptor (it closed System32's subfolders, M08).
        let Some(allowed) = self.check(dir) else {
            return false;
        };
        self.by_id.lock().insert(security_id, allowed);
        allowed
    }

    /// Whether the user may list every folder from below the volume root down to `dir`, so a
    /// change at `dir` is one a walk could have seen. The root itself always can be.
    pub(crate) fn can_reach(&self, dir: &Path) -> bool {
        let mut folders: Vec<&Path> = dir.ancestors().collect();
        // The root (`C:\`) and anything above it.
        folders.retain(|f| f.parent().is_some());
        folders
            .iter()
            .rev()
            .all(|folder| self.can_list_path(folder))
    }

    fn can_list_path(&self, dir: &Path) -> bool {
        let key = PathBuf::from(dir.to_string_lossy().to_lowercase());
        if let Some(&known) = self.by_path.lock().get(&key) {
            return known;
        }
        let allowed = self.check(dir).unwrap_or(false);
        let mut by_path = self.by_path.lock();
        if by_path.len() >= PATHS_MAX {
            by_path.clear();
        }
        by_path.insert(key, allowed);
        allowed
    }
}

impl Access {
    /// Whether the user may list `dir`; `None` when its descriptor can't be read (counted, and
    /// taken as no by the callers).
    fn check(&self, dir: &Path) -> Option<bool> {
        let Some(sd) = file_security(dir) else {
            self.unreadable
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return None;
        };
        Some(may_list(self.token.0, &sd))
    }
}

/// `AccessCheck` of security descriptor `sd` for `token`. Anything that can't be checked counts
/// as not allowed: sending less is the safe side, and the folder's name is still sent.
fn may_list(token: HANDLE, sd: &[u64]) -> bool {
    let mapping = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ.0,
        GenericWrite: FILE_GENERIC_WRITE.0,
        GenericExecute: FILE_GENERIC_EXECUTE.0,
        GenericAll: FILE_ALL_ACCESS.0,
    };
    // Room for a few privileges, as u32s so it is aligned for a PRIVILEGE_SET; AccessCheck
    // fails when it is too small, which counts as no.
    let mut privileges = [0u32; 64];
    let mut privileges_len = u32::try_from(std::mem::size_of_val(&privileges)).unwrap_or(0);
    let mut granted = 0u32;
    let mut status = BOOL(0);
    // SAFETY: sd is a valid self-relative descriptor that outlives the call; token is the
    // client's impersonation token; every out pointer is valid for the call, and `privileges`
    // is `privileges_len` bytes, aligned as a PRIVILEGE_SET needs.
    let checked = unsafe {
        AccessCheck(
            PSECURITY_DESCRIPTOR(sd.as_ptr().cast_mut().cast()),
            token,
            FILE_LIST_DIRECTORY.0,
            &raw const mapping,
            Some(privileges.as_mut_ptr().cast::<PRIVILEGE_SET>()),
            &raw mut privileges_len,
            &raw mut granted,
            &raw mut status,
        )
    };
    checked.is_ok() && status.as_bool() && granted & FILE_LIST_DIRECTORY.0 != 0
}

/// `path`'s owner, group and DACL as a self-relative descriptor, in a buffer of `u64`s so it is
/// aligned for any reading of it.
fn file_security(path: &Path) -> Option<Vec<u64>> {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let what =
        OWNER_SECURITY_INFORMATION.0 | GROUP_SECURITY_INFORMATION.0 | DACL_SECURITY_INFORMATION.0;
    let mut needed = 0u32;
    // SAFETY: wide is NUL-terminated; no buffer is passed, only the size is asked for.
    let _ = unsafe { GetFileSecurityW(PCWSTR(wide.as_ptr()), what, None, 0, &raw mut needed) };
    if needed == 0 || needed > 64 * 1024 {
        return None;
    }
    let mut buf = vec![0u64; usize::try_from(needed).ok()?.div_ceil(8)];
    let len = u32::try_from(buf.len() * 8).ok()?;
    // SAFETY: wide is NUL-terminated; buf is writable for `len` bytes.
    let read = unsafe {
        GetFileSecurityW(
            PCWSTR(wide.as_ptr()),
            what,
            Some(PSECURITY_DESCRIPTOR(buf.as_mut_ptr().cast())),
            len,
            &raw mut needed,
        )
    };
    read.as_bool().then_some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sec::SecurityDescriptor;
    use windows::Win32::Security::{
        DuplicateToken, SecurityIdentification, SetFileSecurityW, TOKEN_DUPLICATE, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// This process's user as the service sees a client: an identification token.
    fn my_access() -> Access {
        let mut process = HANDLE::default();
        // SAFETY: the current process pseudo handle; process receives a token closed below.
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY,
                &raw mut process,
            )
        }
        .unwrap();
        let process = OwnedHandle(process);
        let mut token = HANDLE::default();
        // SAFETY: process is a valid primary token with TOKEN_DUPLICATE.
        unsafe { DuplicateToken(process.0, SecurityIdentification, &raw mut token) }.unwrap();
        Access::new(OwnedHandle(token))
    }

    #[test]
    fn a_folder_only_system_may_open_is_not_listed_for_the_user() {
        let tmp = tempfile::Builder::new()
            .prefix("nexus-access-")
            .tempdir()
            .unwrap();
        let open = tmp.path().join("open");
        let closed = tmp.path().join("closed");
        std::fs::create_dir_all(open.join("inside")).unwrap();
        std::fs::create_dir_all(closed.join("inside")).unwrap();
        // Only SYSTEM, nothing inherited. The owner (this user) can still read the descriptor
        // and change it back, so the folder can be removed afterwards.
        let sd = SecurityDescriptor::from_sddl("D:P(A;OICI;FA;;;SY)").unwrap();
        let wide: Vec<u16> = closed
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: wide is NUL-terminated; sd is a valid descriptor.
        let set =
            unsafe { SetFileSecurityW(PCWSTR(wide.as_ptr()), DACL_SECURITY_INFORMATION, sd.0) };
        assert!(set.as_bool());

        let access = my_access();
        assert!(access.can_list(&open, 0));
        assert!(!access.can_list(&closed, 0));
        // Remembered by security id: the second folder with the same id isn't asked again.
        assert!(access.can_list(&open, 7));
        assert!(
            access.can_list(&closed, 7),
            "id 7 was decided by the open folder"
        );
        assert!(access.can_reach(&open.join("inside")));
        assert!(!access.can_reach(&closed.join("inside")));
        assert!(!access.can_list(&tmp.path().join("missing"), 0));
        // A folder that can't be read decides nothing for its id.
        assert!(!access.can_list(&tmp.path().join("missing"), 9));
        assert!(access.can_list(&open, 9));

        let back = SecurityDescriptor::from_sddl("D:(A;OICI;FA;;;WD)").unwrap();
        // SAFETY: as above.
        let _ =
            unsafe { SetFileSecurityW(PCWSTR(wide.as_ptr()), DACL_SECURITY_INFORMATION, back.0) };
    }
}
