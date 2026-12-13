//! File tags in the app (Nexus M04): the tag store as a global, saved to `%APPDATA%\Arke\tags.json`
//! on a background thread after each change. The store itself is [`arke_core::tags`].

use std::path::{Path, PathBuf};

use arke_core::rename_exec::RealOps;
use arke_core::tags::{TagDef, TagStore, Tagged};
use gpui::{App, Global};
use rust_i18n::t;

/// The tags, loaded on first use.
pub(crate) struct Tags {
    pub(crate) store: TagStore,
    /// A [`follow`] is looking for moved items on a background thread.
    following: bool,
    /// Another operation finished while it was: look again once it's done.
    again: bool,
}

impl Global for Tags {}

/// Where the tags are kept; none in tests (they start from the defaults and are never written).
fn file() -> Option<PathBuf> {
    if cfg!(test) {
        None
    } else {
        crate::paths::roaming_file("tags.json")
    }
}

/// The seven starting tags, named in the user's language.
fn defaults() -> TagStore {
    let names = [
        t!("tags.red"),
        t!("tags.orange"),
        t!("tags.yellow"),
        t!("tags.green"),
        t!("tags.blue"),
        t!("tags.purple"),
        t!("tags.gray"),
    ];
    TagStore::with_defaults(names.each_ref().map(|n| &**n))
}

/// Loads the tags if they aren't yet (a small file, read once).
pub(crate) fn ensure(cx: &mut App) {
    if cx.has_global::<Tags>() {
        return;
    }
    let store = match file().map(|f| TagStore::load(&f)) {
        Some(Ok(Some(store))) => store,
        Some(Err(e)) => {
            log::warn!("tags: {e}");
            defaults()
        }
        _ => defaults(),
    };
    cx.set_global(Tags {
        store,
        following: false,
        again: false,
    });
}

/// The colors (0xRRGGBB) of the tags on `path`; none before the tags are loaded.
pub(crate) fn colors_of(cx: &App, path: &Path) -> Vec<u32> {
    cx.try_global::<Tags>()
        .filter(|t| !t.store.items.is_empty())
        .map_or_default(|t| t.store.colors_of(path))
}

/// The tags and whether every one of `paths` has each (for the menu's check marks).
pub(crate) fn menu_state(cx: &mut App, paths: &[PathBuf]) -> Vec<(u32, String, u32, bool)> {
    ensure(cx);
    let store = &cx.global::<Tags>().store;
    store
        .defs
        .iter()
        .map(|d| {
            let all = !paths.is_empty() && paths.iter().all(|p| store.has(p, d.id));
            (d.id, d.name.clone(), d.color, all)
        })
        .collect()
}

/// Puts tag `id` on all of `paths`, or takes it off all of them if they all have it, then saves.
pub(crate) fn toggle(cx: &mut App, paths: &[PathBuf], id: u32) {
    ensure(cx);
    cx.global_mut::<Tags>().store.toggle(paths, id, &RealOps);
    save(cx);
    cx.refresh_windows();
}

/// Whether anything has a tag (the sidebar shows its Tags row only then).
pub(crate) fn any_tagged(cx: &mut App) -> bool {
    ensure(cx);
    !cx.global::<Tags>().store.items.is_empty()
}

/// The tags and the tagged items, by path (for the tag list).
pub(crate) fn snapshot(cx: &mut App) -> (Vec<TagDef>, Vec<Tagged>) {
    ensure(cx);
    let store = &cx.global::<Tags>().store;
    let mut items: Vec<Tagged> = store.items.values().cloned().collect();
    items.sort_by(|a, b| a.path.cmp(&b.path));
    (store.defs.clone(), items)
}

/// Finds the tagged items that moved (also outside the app) by their identity, saves if any did,
/// and returns the paths of those not found.
pub(crate) fn relocate(cx: &mut App) -> Vec<PathBuf> {
    ensure(cx);
    let (moved, lost) = cx.global_mut::<Tags>().store.relocate(&RealOps);
    if moved > 0 {
        save(cx);
        cx.refresh_windows();
    }
    lost
}

/// After a file operation in the app (rename, move, delete, undo): finds the tagged items it moved,
/// a folder's contents included, by their identity on a background thread (a share can be slow to
/// answer), then moves their tags and saves. Deleted items keep their tags until the tag list's
/// "forget" (they may come back from the Recycle Bin). Nothing to do before any tag is set.
pub(crate) fn follow(cx: &mut App) {
    let Some(tags) = cx.try_global::<Tags>() else {
        return;
    };
    if tags.store.items.is_empty() {
        return;
    }
    if tags.following {
        cx.global_mut::<Tags>().again = true;
        return;
    }
    let copy = tags.store.clone();
    cx.global_mut::<Tags>().following = true;
    let (tx, rx) = flume::bounded(1);
    crate::explorer::spawn_thread("tags-follow", move || {
        let _ = tx.send(copy.find_moved(&RealOps).0);
    });
    cx.spawn(async move |cx| {
        let moves = rx.recv_async().await.unwrap_or_default();
        cx.update(|cx| {
            let tags = cx.global_mut::<Tags>();
            tags.following = false;
            let again = std::mem::take(&mut tags.again);
            if tags.store.apply_moved(&moves) > 0 {
                save(cx);
                cx.refresh_windows();
            }
            if again {
                follow(cx);
            }
        });
    })
    .detach();
}

/// Takes every tag off the items at `paths`, then saves.
pub(crate) fn forget(cx: &mut App, paths: &[PathBuf]) {
    ensure(cx);
    cx.global_mut::<Tags>().store.forget(paths);
    save(cx);
    cx.refresh_windows();
}

/// Writes the store on a background thread (a snapshot: later changes save again).
fn save(cx: &App) {
    let Some(path) = file() else {
        return;
    };
    let snapshot = cx.global::<Tags>().store.clone();
    crate::explorer::spawn_thread("tags-save", move || {
        if let Err(e) = snapshot.save(&path) {
            log::warn!("tags save: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[gpui::test]
    fn toggling_a_tag_shows_its_color(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let p = PathBuf::from(r"C:\nowhere\a.txt");
            assert!(colors_of(cx, &p).is_empty(), "before the tags are loaded");
            let state = menu_state(cx, std::slice::from_ref(&p));
            assert_eq!(state.len(), 7, "the seven starting tags");
            let (red, _, _, on) = state[0].clone();
            assert!(!on);
            toggle(cx, std::slice::from_ref(&p), red);
            assert_eq!(colors_of(cx, &p), vec![0xFF453A]);
            assert!(
                menu_state(cx, std::slice::from_ref(&p))[0].3,
                "checked in the menu"
            );
            toggle(cx, std::slice::from_ref(&p), red);
            assert!(colors_of(cx, &p).is_empty(), "the same item takes it off");
        });
    }
}
