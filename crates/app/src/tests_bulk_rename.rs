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

    d.update(
        cx,
        crate::bulk_rename_dialog::BulkRenameDialog::apply_for_test,
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while !dir.join("keep_2.txt").exists() || view.update(cx, |v, _| v.notice.is_none()) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the rename ends");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(dialog(&ws, cx).is_none(), "the dialog closes on Apply");
    assert!(!dir.join("a.txt").exists());
    assert_eq!(
        std::fs::read_to_string(dir.join("keep_2.txt")).unwrap(),
        "a.txt"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("keep.txt")).unwrap(),
        "keep.txt",
        "not overwritten"
    );
    assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "b.txt");
}

/// A refused name shows what it would have been (`x:y.txt`), not the old name.
#[gpui::test]
fn a_refused_name_shows_what_it_would_be(cx: &mut TestAppContext) {
    let names = ["a.txt", "b.txt"];
    let (dir, _guard) = sandbox(&names);
    let (ws, _view, cx) = open(cx, &dir, &names);
    cx.simulate_keystrokes("down shift-down ctrl-shift-f2");
    cx.run_until_parked();
    let d = dialog(&ws, cx).expect("dialog open");
    d.update(cx, |d, cx| {
        d.type_for_test("find", "a", cx);
        d.type_for_test("replace", "x:y", cx);
    });
    assert_eq!(
        d.update(cx, |d, _| d.shown_for_test()),
        vec!["x:y.txt".to_string(), "b.txt".to_string()]
    );
    assert!(
        d.update(cx, |d, _| d.pairs_for_test()).is_empty(),
        "nothing to rename"
    );
}

/// R5/R6: the rename history lists the bulk rename, and giving its names back renames the files
/// again (by identity, without overwriting); the undo is listed too, marked as one.
#[gpui::test]
fn rename_history_gives_the_names_back(cx: &mut TestAppContext) {
    if let Some(journal) = crate::rename_history_dialog::journal_dir() {
        let _ = std::fs::remove_dir_all(journal);
    }
    let names = ["a.txt", "b.txt"];
    let (dir, _guard) = sandbox(&names);
    let (ws, view, cx) = open(cx, &dir, &names);
    let wait = |cx: &mut VisualTestContext, what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            cx.run_until_parked();
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    cx.simulate_keystrokes("down shift-down ctrl-shift-f2");
    cx.run_until_parked();
    let d = dialog(&ws, cx).expect("dialog open");
    d.update(cx, |d, cx| d.type_for_test("prefix", "new_", cx));
    d.update(
        cx,
        crate::bulk_rename_dialog::BulkRenameDialog::apply_for_test,
    );
    wait(cx, "the rename ends", &|| {
        dir.join("new_a.txt").exists() && dir.join("new_b.txt").exists()
    });
    let _ = view.update(cx, |v, _| v.notice.take());

    cx.dispatch_action(crate::explorer::ops::RenameHistory);
    cx.run_until_parked();
    let h = ws
        .update(cx, |ws, _| ws.rename_history_for_test())
        .expect("history open");
    let entries = h.update(cx, |h, _| h.entries_for_test());
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert!(entries.iter().all(|e| !e.is_undo));
    let op = entries[0].op.clone();

    h.update(cx, |h, cx| {
        h.pick_op_for_test(&op, cx);
        h.undo_for_test(cx);
    });
    wait(cx, "the undo ends", &|| {
        dir.join("a.txt").exists() && dir.join("b.txt").exists()
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while h.update(cx, |h, _| h.busy_for_test()) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the list is read again");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!dir.join("new_a.txt").exists());
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a.txt");
    let entries = h.update(cx, |h, _| h.entries_for_test());
    assert!(
        entries
            .iter()
            .filter(|e| e.op == op)
            .all(|e| e.state == arke_core::rename_history::EntryState::Undone),
        "{entries:?}"
    );
    assert!(
        entries.iter().any(|e| e.is_undo),
        "the undo is listed: {entries:?}"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(
        ws.update(cx, |ws, _| ws.rename_history_for_test())
            .is_none(),
        "Esc closes it"
    );
}

/// R10: Ctrl+Z undoes a whole bulk rename at once (both names come back, and get selected), and
/// the notice of the rename offers it too.
#[gpui::test]
fn ctrl_z_undoes_the_whole_bulk_rename(cx: &mut TestAppContext) {
    if let Some(journal) = crate::rename_history_dialog::journal_dir() {
        let _ = std::fs::remove_dir_all(journal);
    }
    let names = ["a.txt", "b.txt", "c.txt"];
    let (dir, _guard) = sandbox(&names);
    let (ws, view, cx) = open(cx, &dir, &names);
    let wait = |cx: &mut VisualTestContext, what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            cx.run_until_parked();
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    cx.simulate_keystrokes("down shift-down ctrl-shift-f2");
    cx.run_until_parked();
    let d = dialog(&ws, cx).expect("dialog open");
    d.update(cx, |d, cx| d.type_for_test("prefix", "x_", cx));
    d.update(
        cx,
        crate::bulk_rename_dialog::BulkRenameDialog::apply_for_test,
    );
    wait(cx, "the rename ends", &|| {
        dir.join("x_a.txt").exists() && dir.join("x_b.txt").exists()
    });
    while view.update(cx, |v, _| v.notice.is_none()) {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        view.update(cx, |v, _| v.notice_undo.is_some()),
        "the notice offers Undo"
    );

    cx.simulate_keystrokes("ctrl-z");
    wait(cx, "the undo ends", &|| {
        dir.join("a.txt").exists() && dir.join("b.txt").exists()
    });
    assert!(!dir.join("x_a.txt").exists() && !dir.join("x_b.txt").exists());
    assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "b.txt");
    assert_eq!(
        std::fs::read_to_string(dir.join("c.txt")).unwrap(),
        "c.txt",
        "not touched"
    );
}

/// Tags: the list shows the tagged items, all or one tag's, and clicking one closes it and goes
/// to the item's folder.
#[gpui::test]
fn tag_list_shows_tagged_items_and_reveals_one(cx: &mut TestAppContext) {
    let names = ["a.txt", "b.txt", "c.txt"];
    let (dir, _guard) = sandbox(&names);
    let (ws, view, cx) = open(cx, &dir, &names);
    let (red, blue) = cx.update(|_, cx| {
        let state = crate::tags::menu_state(cx, &[]);
        (state[0].0, state[4].0)
    });
    cx.update(|_, cx| {
        crate::tags::toggle(cx, &[dir.join("a.txt"), dir.join("b.txt")], red);
        crate::tags::toggle(cx, &[dir.join("b.txt")], blue);
    });
    cx.update(|window, cx| ws.update(cx, |ws, cx| ws.open_tag_list(window, cx)));
    cx.run_until_parked();
    let list = ws
        .update(cx, |ws, _| ws.tag_list_for_test())
        .expect("tag list open");
    assert_eq!(
        list.update(cx, |l, _| l.shown_for_test()),
        vec![dir.join("a.txt"), dir.join("b.txt")],
        "c.txt has no tag"
    );
    list.update(cx, |l, cx| l.pick_for_test(Some(blue), cx));
    assert_eq!(
        list.update(cx, |l, _| l.shown_for_test()),
        vec![dir.join("b.txt")]
    );
    list.update(cx, |l, cx| l.reveal_for_test(0, cx));
    cx.run_until_parked();
    assert!(
        ws.update(cx, |ws, _| ws.tag_list_for_test()).is_none(),
        "closed"
    );
    let here = view.update(cx, |v, _| v.model.as_ref().map(|m| m.path.clone()));
    assert_eq!(here.as_deref(), Some(dir.as_path()), "in the item's folder");
}

#[gpui::test]
fn a_tag_follows_its_file_through_a_rename_in_the_app(cx: &mut TestAppContext) {
    let names = ["a.txt", "b.txt"];
    let (dir, _guard) = sandbox(&names);
    let (ws, _view, cx) = open(cx, &dir, &names);
    let red = cx.update(|_, cx| {
        let red = crate::tags::menu_state(cx, &[])[0].0;
        crate::tags::toggle(cx, &[dir.join("a.txt")], red);
        red
    });
    let color = cx.update(|_, cx| crate::tags::colors_of(cx, &dir.join("a.txt")));
    assert_eq!(color.len(), 1, "tagged {red}");

    // a.txt selected, then renamed to z.txt with the bulk rename.
    cx.simulate_keystrokes("down ctrl-shift-f2");
    cx.run_until_parked();
    let d = dialog(&ws, cx).expect("dialog open");
    d.update(cx, |d, cx| {
        d.type_for_test("find", "a", cx);
        d.type_for_test("replace", "z", cx);
    });
    d.update(
        cx,
        crate::bulk_rename_dialog::BulkRenameDialog::apply_for_test,
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while cx.update(|_, cx| crate::tags::colors_of(cx, &dir.join("z.txt")).is_empty()) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the tag moves to z.txt");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(dir.join("z.txt").exists());
    assert_eq!(
        cx.update(|_, cx| crate::tags::colors_of(cx, &dir.join("z.txt"))),
        color
    );
    assert!(
        cx.update(|_, cx| crate::tags::colors_of(cx, &dir.join("a.txt")))
            .is_empty(),
        "not left on the old name"
    );
}

/// Nexus M06: in a Git repository each item shows its state and the bar shows the branch. Skipped
/// where git isn't installed.
#[gpui::test]
fn a_folder_in_a_git_repository_shows_each_items_state(cx: &mut TestAppContext) {
    let names = ["new.txt"];
    let (dir, _guard) = sandbox(&names);
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&dir)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !git(&["init", "-q", "-b", "trunk"]) {
        // git isn't installed: nothing to check.
        return;
    }
    let (_ws, view, cx) = open(cx, &dir, &names);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let state = view.read_with(cx, |v, _| {
            v.git
                .as_ref()
                .and_then(|g| crate::git_status::state_for_child(g, &dir, "new.txt"))
        });
        if state == Some(crate::git_status::FileState::Untracked) {
            break;
        }
        assert!(Instant::now() < deadline, "new.txt shows as untracked");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    let info = view.read_with(cx, crate::explorer::Explorer::info_parts);
    assert!(
        info.iter().any(|p| p.contains("trunk")),
        "the branch is in the bar: {info:?}"
    );
}

/// Nexus M06: the command lists files with the same contents under the folder, and a click goes
/// to one.
#[gpui::test]
fn files_with_the_same_contents_are_listed_and_one_is_revealed(cx: &mut TestAppContext) {
    let names = ["a.txt", "b.txt", "c.txt"];
    let (dir, _guard) = sandbox(&names);
    std::fs::write(dir.join("a.txt"), "same").unwrap();
    std::fs::write(dir.join("b.txt"), "same").unwrap();
    let (ws, _view, cx) = open(cx, &dir, &names);
    cx.dispatch_action(crate::explorer::ops::FindDuplicates);
    cx.run_until_parked();
    let d = ws
        .update(cx, |ws, _| ws.dupes_for_test())
        .expect("dialog open");
    let deadline = Instant::now() + Duration::from_secs(20);
    let groups = loop {
        if let Some(g) = d.read_with(cx, |d, _| d.groups_for_test()) {
            break g;
        }
        assert!(Instant::now() < deadline, "the search ends");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].paths, [dir.join("a.txt"), dir.join("b.txt")]);
    d.update(cx, |d, cx| d.reveal_for_test(0, 1, cx));
    cx.run_until_parked();
    assert!(
        ws.update(cx, |ws, _| ws.dupes_for_test()).is_none(),
        "closed"
    );
}
