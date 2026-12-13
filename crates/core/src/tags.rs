//! File tags (Nexus M04): colored labels on files and folders, kept in a JSON file of their own.
//!
//! Ported from rustyfiles (`rf-core/src/tags.rs`, MIT), which keys each tagged item by its path.
//! Nexus also keeps the item's file identity ([`FileKey`]), so a tag stays on a file that was
//! renamed or moved outside the app: [`TagStore::relocate`] finds it again by its identity (NTFS
//! and other file systems with stable IDs; elsewhere the path is all there is).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::rename_exec::{FileKey, RenameOps};

/// A tag: its name and color.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDef {
    /// Stays the same when the tag is renamed or recolored; never reused within a store.
    pub id: u32,
    /// What the user calls it.
    pub name: String,
    /// 0xRRGGBB
    pub color: u32,
}

/// A tagged file or folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tagged {
    /// Where it was last seen, in its own letter case.
    pub path: PathBuf,
    /// Its tags, in the order they were given.
    pub tags: Vec<u32>,
    /// Its identity when it was tagged, if the file system has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<FileKey>,
}

/// The colors of the starting tags, in order: red, orange, yellow, green, blue, purple, gray (the
/// app names them in the user's language).
pub const DEFAULT_COLORS: [u32; 7] = [
    0xFF453A, 0xFF9F0A, 0xFFD60A, 0x30D158, 0x0A84FF, 0xBF5AF2, 0x8E8E93,
];

/// Every tag and every tagged item: what `tags.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TagStore {
    /// The tags, in the order the menus show them.
    pub defs: Vec<TagDef>,
    /// Keyed by [`key`] of the path (lower case, no trailing separator).
    pub items: BTreeMap<String, Tagged>,
    /// The id the next new tag gets.
    pub next_id: u32,
}

impl Default for TagStore {
    /// No tags at all (see [`TagStore::with_defaults`] for a first start).
    fn default() -> Self {
        Self {
            defs: Vec::new(),
            items: BTreeMap::new(),
            next_id: 1,
        }
    }
}

/// The lookup key of a path: lower case (Windows names ignore case), without a trailing
/// separator except on a drive's root.
fn key(p: &Path) -> String {
    let s = p.to_string_lossy().to_lowercase();
    if s.len() > 3 {
        s.trim_end_matches(['\\', '/']).to_string()
    } else {
        s
    }
}

impl TagStore {
    /// The seven starting tags ([`DEFAULT_COLORS`]) under the given names.
    pub fn with_defaults(names: [&str; 7]) -> Self {
        let mut store = Self::default();
        for (name, color) in names.into_iter().zip(DEFAULT_COLORS) {
            store.add(name, color);
        }
        store
    }

    /// The tag with this id, if it still exists.
    pub fn def(&self, id: u32) -> Option<&TagDef> {
        self.defs.iter().find(|d| d.id == id)
    }

    /// Adds a tag and returns its id.
    pub fn add(&mut self, name: &str, color: u32) -> u32 {
        let id = self
            .next_id
            .max(self.defs.iter().map(|d| d.id + 1).max().unwrap_or(1));
        self.next_id = id + 1;
        self.defs.push(TagDef {
            id,
            name: name.trim().to_string(),
            color: color & 0x00ff_ffff,
        });
        id
    }

    /// Gives a tag a new name (its items keep it).
    pub fn rename(&mut self, id: u32, name: &str) {
        if let Some(d) = self.defs.iter_mut().find(|d| d.id == id) {
            d.name = name.trim().to_string();
        }
    }

    /// Gives a tag a new color (0xRRGGBB).
    pub fn recolor(&mut self, id: u32, color: u32) {
        if let Some(d) = self.defs.iter_mut().find(|d| d.id == id) {
            d.color = color & 0x00ff_ffff;
        }
    }

    /// Deletes a tag and takes it off every item.
    pub fn remove(&mut self, id: u32) {
        self.defs.retain(|d| d.id != id);
        for v in self.items.values_mut() {
            v.tags.retain(|t| *t != id);
        }
        self.items.retain(|_, v| !v.tags.is_empty());
    }

    /// The ids of the tags on `p` (any letter case), in the order they were given.
    pub fn tags_of(&self, p: &Path) -> &[u32] {
        self.items.get(&key(p)).map_or(&[], |v| v.tags.as_slice())
    }

    /// Whether `p` has tag `id`.
    pub fn has(&self, p: &Path, id: u32) -> bool {
        self.tags_of(p).contains(&id)
    }

    /// The colors (0xRRGGBB) of the tags on `p` that still exist, in their order.
    pub fn colors_of(&self, p: &Path) -> Vec<u32> {
        self.tags_of(p)
            .iter()
            .filter_map(|id| self.def(*id))
            .map(|d| d.color)
            .collect()
    }

    /// Adds tag `id` to every path, or takes it off all of them when they all have it already
    /// (one menu item that toggles). `ops` gives each newly tagged item its identity.
    pub fn toggle(&mut self, paths: &[PathBuf], id: u32, ops: &dyn RenameOps) {
        if self.def(id).is_none() {
            return;
        }
        let all = !paths.is_empty() && paths.iter().all(|p| self.has(p, id));
        for p in paths {
            let k = key(p);
            if all {
                if let Some(v) = self.items.get_mut(&k) {
                    v.tags.retain(|t| *t != id);
                    if v.tags.is_empty() {
                        self.items.remove(&k);
                    }
                }
                continue;
            }
            let v = self.items.entry(k).or_insert_with(|| Tagged {
                path: p.clone(),
                tags: Vec::new(),
                key: None,
            });
            if !v.tags.contains(&id) {
                v.tags.push(id);
            }
            if v.key.is_none() {
                v.key = ops.key(p);
            }
        }
    }

    /// The tagged items directly in `dir` (not deeper): for a list's tag dots. `dir` in any
    /// letter case, with or without a trailing separator.
    pub fn tagged_in(&self, dir: &Path) -> impl Iterator<Item = &Tagged> + '_ {
        let mut prefix = key(dir);
        if !prefix.ends_with('\\') && !prefix.ends_with('/') {
            prefix.push('\\');
        }
        let n = prefix.len();
        self.items
            .range(prefix.clone()..)
            .take_while(move |(k, _)| k.starts_with(&prefix))
            .filter(move |(k, _)| !k[n..].contains(['\\', '/']))
            .map(|(_, v)| v)
    }

    /// Every item with tag `id`, by path.
    pub fn with_tag(&self, id: u32) -> Vec<&Tagged> {
        let mut out: Vec<&Tagged> = self
            .items
            .values()
            .filter(|v| v.tags.contains(&id))
            .collect();
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    /// Keeps the tags of an item that was renamed or moved inside the app.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        if let Some(mut v) = self.items.remove(&key(from)) {
            v.path = to.to_path_buf();
            self.items.insert(key(to), v);
        }
    }

    /// Finds the items that are no longer at their path by their identity, and moves their tags
    /// to where they are now. Returns how many moved, and the paths of those not found (gone, or
    /// on a file system without stable IDs). An item whose path now holds another file is
    /// looked for the same way.
    pub fn relocate(&mut self, ops: &dyn RenameOps) -> (usize, Vec<PathBuf>) {
        let (moves, lost) = self.find_moved(ops);
        (self.apply_moved(&moves), lost)
    }

    /// The looking-up half of [`Self::relocate`], which only reads the store, so it can run on a
    /// copy away from the UI: each moved item as (old path, new path), and the paths not found.
    pub fn find_moved(&self, ops: &dyn RenameOps) -> (Vec<(PathBuf, PathBuf)>, Vec<PathBuf>) {
        let mut moves = Vec::new();
        let mut lost = Vec::new();
        for v in self.items.values() {
            let here = ops.exists(&v.path)
                && match v.key {
                    Some(want) => ops.key(&v.path).is_none_or(|now| now == want),
                    None => true,
                };
            if here {
                continue;
            }
            // A file sent to the Recycle Bin keeps its identity, but it's gone, not moved.
            let found = v.key.and_then(|want| ops.locate(want, &v.path));
            match found.filter(|now| !in_recycle_bin(now)) {
                Some(now) => moves.push((v.path.clone(), now)),
                None => lost.push(v.path.clone()),
            }
        }
        (moves, lost)
    }

    /// The changing half of [`Self::relocate`]: moves the tags of each (old path, new path) found
    /// by [`Self::find_moved`]. Items no longer in the store are skipped. Returns how many moved.
    pub fn apply_moved(&mut self, moves: &[(PathBuf, PathBuf)]) -> usize {
        let mut count = 0;
        for (from, now) in moves {
            if let Some(mut v) = self.items.remove(&key(from)) {
                count += 1;
                v.path.clone_from(now);
                let to = key(&v.path);
                // Two items can't share a path: keep both sets of tags on it.
                match self.items.get_mut(&to) {
                    Some(there) => {
                        for t in v.tags {
                            if !there.tags.contains(&t) {
                                there.tags.push(t);
                            }
                        }
                    }
                    None => {
                        self.items.insert(to, v);
                    }
                }
            }
        }
        count
    }

    /// Takes all tags off the items at `paths` (e.g. ones that are gone for good).
    pub fn forget(&mut self, paths: &[PathBuf]) {
        for p in paths {
            self.items.remove(&key(p));
        }
    }

    /// Reads the store from `path`: `None` if there is no file yet. An unreadable file is moved
    /// aside (`.bad`) rather than overwritten by the next save, and an empty store comes back.
    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if let Ok(store) = serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(Some(store))
        } else {
            let _ = std::fs::rename(path, path.with_extension("json.bad"));
            Ok(Some(Self::default()))
        }
    }

    /// Writes the store to `path` through a temporary file, so a crash leaves the old one.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, path)
    }
}

/// Whether `p` lies inside a Recycle Bin folder (`$Recycle.Bin` on any drive).
fn in_recycle_bin(p: &Path) -> bool {
    p.components().any(|c| {
        c.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("$recycle.bin")
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;

    /// Paths on a pretend volume, each file with an identity that moves with it.
    #[derive(Default)]
    struct Disk {
        files: RefCell<HashMap<String, (PathBuf, u128)>>,
    }

    impl Disk {
        fn add(&self, p: &str, id: u128) {
            self.files
                .borrow_mut()
                .insert(key(Path::new(p)), (PathBuf::from(p), id));
        }
        fn mv(&self, from: &str, to: &str) {
            let (_, id) = self
                .files
                .borrow_mut()
                .remove(&key(Path::new(from)))
                .unwrap();
            self.add(to, id);
        }
    }

    impl RenameOps for Disk {
        fn rename_no_replace(&self, _: &Path, _: &Path) -> io::Result<()> {
            unreachable!()
        }
        fn key(&self, p: &Path) -> Option<FileKey> {
            self.files
                .borrow()
                .get(&key(p))
                .map(|(_, id)| FileKey { volume: 1, id: *id })
        }
        fn exists(&self, p: &Path) -> bool {
            self.files.borrow().contains_key(&key(p))
        }
        fn locate(&self, want: FileKey, _: &Path) -> Option<PathBuf> {
            self.files
                .borrow()
                .values()
                .find(|(_, id)| *id == want.id)
                .map(|(p, _)| p.clone())
        }
    }

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn store() -> TagStore {
        TagStore::with_defaults(["Red", "Orange", "Yellow", "Green", "Blue", "Purple", "Gray"])
    }

    #[test]
    fn starts_with_seven_colored_tags() {
        let s = store();
        assert_eq!(s.defs.len(), 7);
        assert_eq!(s.def(1).unwrap().name, "Red");
        assert_eq!(s.def(7).unwrap().color, 0x8E8E93);
        assert!(TagStore::default().defs.is_empty());
    }

    #[test]
    fn toggle_adds_to_all_or_takes_off_all() {
        let disk = Disk::default();
        disk.add(r"C:\A.txt", 1);
        disk.add(r"C:\b.txt", 2);
        let mut s = store();
        s.toggle(&[p(r"C:\A.txt")], 1, &disk);
        assert!(s.has(Path::new(r"c:\a.TXT"), 1), "any letter case");
        assert_eq!(s.items[&key(Path::new(r"C:\A.txt"))].key.unwrap().id, 1);
        s.toggle(&[p(r"C:\A.txt"), p(r"C:\b.txt")], 1, &disk);
        assert!(
            s.has(Path::new(r"C:\b.txt"), 1),
            "b lacked it: added to both"
        );
        s.toggle(&[p(r"C:\A.txt"), p(r"C:\b.txt")], 1, &disk);
        assert!(s.items.is_empty(), "all had it: taken off all");
        s.toggle(&[p(r"C:\A.txt")], 99, &disk);
        assert!(s.items.is_empty(), "no such tag");
    }

    #[test]
    fn colors_and_the_items_of_one_folder() {
        let disk = Disk::default();
        let mut s = store();
        s.toggle(
            &[
                p(r"C:\Work\a.txt"),
                p(r"C:\Work\Sub\deep.txt"),
                p(r"C:\Workshop\b.txt"),
                p(r"C:\work\Z.txt"),
            ],
            1,
            &disk,
        );
        s.toggle(&[p(r"C:\Work\a.txt")], 5, &disk);
        assert_eq!(
            s.colors_of(Path::new(r"C:\Work\a.txt")),
            vec![0xFF453A, 0x0A84FF]
        );
        let names: Vec<String> = s
            .tagged_in(Path::new(r"c:\WORK\"))
            .map(|t| t.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            ["a.txt", "Z.txt"],
            "not a subfolder's, not Workshop's"
        );
        assert_eq!(s.with_tag(5).len(), 1);
        s.remove(1);
        assert_eq!(s.colors_of(Path::new(r"C:\Work\a.txt")), vec![0x0A84FF]);
        assert_eq!(s.items.len(), 1, "items left with no tag are dropped");
    }

    #[test]
    fn a_file_moved_outside_the_app_keeps_its_tags() {
        let disk = Disk::default();
        disk.add(r"C:\Work\report.docx", 7);
        disk.add(r"C:\Work\gone.txt", 8);
        let mut s = store();
        s.toggle(
            &[p(r"C:\Work\report.docx"), p(r"C:\Work\gone.txt")],
            3,
            &disk,
        );
        disk.mv(r"C:\Work\report.docx", r"C:\Archive\report-2026.docx");
        disk.files
            .borrow_mut()
            .remove(&key(Path::new(r"C:\Work\gone.txt")));
        let (moved, lost) = s.relocate(&disk);
        assert_eq!(moved, 1);
        assert_eq!(lost, vec![p(r"C:\Work\gone.txt")]);
        assert!(s.has(Path::new(r"C:\Archive\report-2026.docx"), 3));
        assert!(!s.has(Path::new(r"C:\Work\report.docx"), 3));
        s.forget(&lost);
        assert_eq!(s.items.len(), 1);
    }

    #[test]
    fn a_file_in_the_recycle_bin_is_lost_until_it_is_restored() {
        let disk = Disk::default();
        disk.add(r"E:\Work\a.txt", 9);
        let mut s = store();
        s.toggle(&[p(r"E:\Work\a.txt")], 2, &disk);
        disk.mv(r"E:\Work\a.txt", r"E:\$RECYCLE.BIN\S-1-5-21-1\$RN6Y87I.txt");
        let (moved, lost) = s.relocate(&disk);
        assert_eq!((moved, lost), (0, vec![p(r"E:\Work\a.txt")]));
        assert!(
            s.has(Path::new(r"E:\Work\a.txt"), 2),
            "kept under its old path"
        );
        disk.mv(r"E:\$RECYCLE.BIN\S-1-5-21-1\$RN6Y87I.txt", r"E:\Work\a.txt");
        assert_eq!(s.relocate(&disk), (0, vec![]), "restored: here again");
    }

    #[test]
    fn moves_found_on_a_copy_apply_to_the_store_as_it_is_now() {
        let disk = Disk::default();
        disk.add(r"C:\a.txt", 1);
        disk.add(r"C:\b.txt", 2);
        let mut s = store();
        s.toggle(&[p(r"C:\a.txt"), p(r"C:\b.txt")], 1, &disk);
        disk.mv(r"C:\a.txt", r"C:\Sub\a.txt");
        disk.mv(r"C:\b.txt", r"C:\Sub\b.txt");
        let (moves, lost) = s.clone().find_moved(&disk);
        assert_eq!(moves.len(), 2);
        assert!(lost.is_empty());
        s.toggle(&[p(r"C:\b.txt")], 1, &disk);
        assert_eq!(
            s.apply_moved(&moves),
            1,
            "b.txt lost its tag meanwhile: skipped"
        );
        assert!(s.has(Path::new(r"C:\Sub\a.txt"), 1));
        assert!(!s.has(Path::new(r"C:\Sub\b.txt"), 1));
    }

    #[test]
    fn another_file_under_the_old_name_is_not_the_tagged_one() {
        let disk = Disk::default();
        disk.add(r"C:\a.txt", 1);
        let mut s = store();
        s.toggle(&[p(r"C:\a.txt")], 2, &disk);
        disk.mv(r"C:\a.txt", r"C:\old\a.txt");
        disk.add(r"C:\a.txt", 50);
        let (moved, _) = s.relocate(&disk);
        assert_eq!(moved, 1);
        assert!(
            s.has(Path::new(r"C:\old\a.txt"), 2),
            "the tag followed the file"
        );
        assert!(!s.has(Path::new(r"C:\a.txt"), 2), "not on the newcomer");
    }

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tags.json");
        assert_eq!(TagStore::load(&file).unwrap(), None, "nothing yet");
        let disk = Disk::default();
        disk.add(r"C:\a.txt", u128::MAX);
        let mut s = store();
        s.toggle(&[p(r"C:\a.txt")], 4, &disk);
        s.save(&file).unwrap();
        let back = TagStore::load(&file).unwrap().unwrap();
        assert_eq!(back, s, "identities of 128 bits survive");
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(TagStore::load(&file).unwrap(), Some(TagStore::default()));
        assert!(
            file.with_extension("json.bad").exists(),
            "the unreadable file is kept aside"
        );
    }
}
