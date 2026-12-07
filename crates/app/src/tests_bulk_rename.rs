//! GPUI tests for the bulk rename dialog (Nexus M04): it opens for the selection, previews the new
//! names (a taken name is numbered), and Apply renames on disk without overwriting.

use super::*;

/// A real folder under %TEMP% (the rename runs on disk) with `names`, each holding its own name.
/// The guard deletes the folder when dropped.
fn sandbox(names: &[&str]) -> (PathBuf, tempfile::TempDir) {
    let guard = tempfile::Builder::new()
        .prefix("nexus-bulk-rename-")
        .tempdir()
        .unwrap();
    let dir = guard.path().to_path_buf();
    for name in names {
        std::fs::write(dir.join(name), name).unwrap();
    }
    (dir, guard)
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
    names: &[&str],
) -> (
    Entity<Workspace>,
    Entity<Explorer>,
    &'a mut VisualTestContext,
) {
    let fs = FakeFs::new();
    fs.insert_dir(dir, names.iter().map(|n| file(n, 1)).collect());
    let shown = dir.to_string_lossy().into_owned();
    let (ws, cx) = setup_workspace(cx, fs, &shown);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(&shown));
    (ws, view, cx)
}

fn dialog(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<crate::bulk_rename_dialog::BulkRenameDialog>> {
    ws.update(cx, |ws, _| ws.bulk_rename_for_test())
}

#[gpui::test]
fn bulk_rename_previews_then_renames_without_overwriting(cx: &mut TestAppContext) {
    let names = ["a.txt", "b.txt", "keep.txt"];
    let (dir, _guard) = sandbox(&names);
    let (ws, view, cx) = open(cx, &dir, &names);

    // a.txt and b.txt selected, then Ctrl+Shift+F2.
    cx.simulate_keystrokes("down shift-down ctrl-shift-f2");
    cx.run_until_parked();
    let d = dialog(&ws, cx).expect("dialog open");

    // "a" -> "keep": a.txt would become keep.txt, which is taken, so it is numbered; b.txt has no
    // "a" and stays as it is. Nothing is renamed yet.
    d.update(cx, |d, cx| {
        d.type_for_test("find", "a", cx);
        d.type_for_test("replace", "keep", cx);
    });
    assert_eq!(
        d.update(cx, |d, _| d.pairs_for_test()),
        vec![("a.txt".to_string(), "keep_2.txt".to_string())]
    );
    assert!(dir.join("a.txt").exists(), "a dry run until Apply");

    d.update(cx, |d, cx| d.apply_for_test(cx));
    let deadline = Instant::now() + Duration::from_secs(20);
    while !dir.join("keep_2.txt").exists() || view.update(cx, |v, _| v.notice.is_none()) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the rename ends");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(dialog(&ws, cx).is_none(), "the dialog closes on Apply");
    assert!(!dir.join("a.txt").exists());
    assert_eq!(std::fs::read_to_string(dir.join("keep_2.txt")).unwrap(), "a.txt");
    assert_eq!(std::fs::read_to_string(dir.join("keep.txt")).unwrap(), "keep.txt", "not overwritten");
    assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "b.txt");
}
