//! Rename history dialog (Nexus M04, rules 5 to 7): every bulk rename of the last 30 days, newest
//! first, and its items picked one by one, as the last N, or a whole operation at a time to get
//! their old names back.
//!
//! The list comes from [`arke_core::rename_history::history`] (the journals the runs wrote); the
//! undo is [`arke_core::rename_history::undo`] on a background thread: each file is found by its
//! identity even if it was renamed or moved since, nothing is overwritten, and an item that can't
//! be given its name back stays as it is and shows why. The undo writes a journal of its own, so
//! it is in the list too (marked), and undoing it renames again.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use arke_core::rename_history::{Entry, EntryState, UndoResult};
use gpui::{
    App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyBinding,
    SharedString, Subscription, Window, actions, div, prelude::*,
};
use rust_i18n::t;

use crate::a11y::A11yExt as _;
use crate::net_dialog::{button, field};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{self, UiFont as _};

actions!(rename_history, [RenameHistoryClose]);

const CONTEXT: &str = "RenameHistory";

/// Item rows drawn at most (the operations' counts still cover every item).
const ROWS: usize = 400;

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", RenameHistoryClose, Some(CONTEXT))]);
}

/// Where the journals are: `%LOCALAPPDATA%\Arke\rename-journal`, or a folder of this process
/// under %TEMP% in tests (kept out of the real profile).
pub(crate) fn journal_dir() -> Option<PathBuf> {
    if cfg!(test) {
        Some(std::env::temp_dir().join(format!("nexus-test-rename-journal-{}", std::process::id())))
    } else {
        crate::paths::rename_journal_dir()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RenameHistoryEvent {
    Closed,
}

/// An entry's key: (operation, original name).
type Key = (String, String);

fn key_of(e: &Entry) -> Key {
    (e.op.clone(), e.from.clone())
}

/// Whether an entry still has a name to give back.
const fn undoable(e: &Entry) -> bool {
    matches!(e.state, EntryState::Renamed | EntryState::Stranded)
}

pub(crate) struct RenameHistoryDialog {
    journal: Option<PathBuf>,
    entries: Vec<Entry>,
    picked: HashSet<Key>,
    /// Why the last undo couldn't give an entry its name back.
    refused: HashMap<Key, String>,
    /// How many to pick with "the last N".
    last_n: Entity<TextInput>,
    busy: bool,
    /// What the last undo did.
    message: Option<String>,
    focus: FocusHandle,
    _inputs: Vec<Subscription>,
}

impl EventEmitter<RenameHistoryEvent> for RenameHistoryDialog {}

impl Focusable for RenameHistoryDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl RenameHistoryDialog {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let last_n = cx.new(|cx| {
            let mut input = TextInput::new(String::new(), cx);
            input.set_text("5".to_owned(), cx);
            input
        });
        let inputs = vec![cx.subscribe_in(&last_n, window, Self::on_input)];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            journal: journal_dir(),
            entries: Vec::new(),
            picked: HashSet::new(),
            refused: HashMap::new(),
            last_n,
            busy: false,
            message: None,
            focus,
            _inputs: inputs,
        };
        this.reload();
        this
    }

    fn on_input(
        &mut self,
        _: &Entity<TextInput>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Confirm => self.pick_last(cx),
            InputEvent::Cancel => self.close(cx),
            InputEvent::Changed => cx.notify(),
        }
    }

    /// Reads the journals again (a small folder: at most 200 operations are kept).
    fn reload(&mut self) {
        self.entries = self
            .journal
            .as_deref()
            .and_then(|j| arke_core::rename_history::history(j).ok())
            .unwrap_or_default();
        let live: HashSet<Key> = self
            .entries
            .iter()
            .filter(|e| undoable(e))
            .map(key_of)
            .collect();
        self.picked.retain(|k| live.contains(k));
    }

    fn last_count(&self, cx: &App) -> usize {
        self.last_n
            .read(cx)
            .text()
            .trim()
            .parse::<usize>()
            .unwrap_or(0)
    }

    fn toggle(&mut self, key: Key, cx: &mut Context<Self>) {
        if !self.picked.remove(&key) {
            self.picked.insert(key);
        }
        cx.notify();
    }

    /// Picks every undoable item of operation `op` (or drops them all if they are all picked).
    fn pick_op(&mut self, op: &str, cx: &mut Context<Self>) {
        let keys: Vec<Key> = self
            .entries
            .iter()
            .filter(|e| e.op == op && undoable(e))
            .map(key_of)
            .collect();
        if keys.iter().all(|k| self.picked.contains(k)) {
            for k in &keys {
                self.picked.remove(k);
            }
        } else {
            self.picked.extend(keys);
        }
        cx.notify();
    }

    /// Picks the newest N undoable items (in the list's order) and nothing else.
    fn pick_last(&mut self, cx: &mut Context<Self>) {
        let n = self.last_count(cx);
        self.picked = self
            .entries
            .iter()
            .filter(|e| undoable(e))
            .take(n)
            .map(key_of)
            .collect();
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.picked.clear();
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            cx.emit(RenameHistoryEvent::Closed);
        }
    }

    /// Gives the picked items their old names back on a background thread.
    fn undo(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.picked.is_empty() {
            return;
        }
        let Some(journal) = self.journal.clone() else {
            return;
        };
        let chosen: Vec<Entry> = self
            .entries
            .iter()
            .filter(|e| self.picked.contains(&key_of(e)))
            .cloned()
            .collect();
        self.busy = true;
        self.message = Some(t!("rename_history.running").into_owned());
        cx.notify();
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("rename-undo", move || {
            let result = arke_core::rename_history::undo(
                &chosen,
                &arke_core::rename_exec::RealOps,
                &journal,
            );
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.recv_async().await {
                let _ = this.update(cx, |this, cx| this.undo_done(result, cx));
            }
        })
        .detach();
    }

    fn undo_done(&mut self, result: std::io::Result<Vec<UndoResult>>, cx: &mut Context<Self>) {
        self.busy = false;
        crate::tags::follow(cx);
        self.refused.clear();
        match result {
            Err(e) => {
                self.message =
                    Some(t!("rename_history.failed", error = e.to_string()).into_owned());
            }
            Ok(results) => {
                let mut done = 0;
                for r in &results {
                    match &r.result {
                        Ok(_) => done += 1,
                        Err(why) => {
                            let error = match why {
                                arke_core::rename_history::UndoRefusal::Failed(e) => e.clone(),
                                _ => String::new(),
                            };
                            self.refused.insert(
                                key_of(&r.entry),
                                t!(why.key(), error = error).into_owned(),
                            );
                        }
                    }
                }
                let failed = results.len() - done;
                self.message = Some(if failed == 0 {
                    t!("rename_history.done", count = done).into_owned()
                } else {
                    t!("rename_history.partly", done = done, failed = failed).into_owned()
                });
                self.picked.clear();
            }
        }
        self.reload();
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn entries_for_test(&self) -> Vec<Entry> {
        self.entries.clone()
    }

    #[cfg(test)]
    pub(crate) fn pick_op_for_test(&mut self, op: &str, cx: &mut Context<Self>) {
        self.pick_op(op, cx);
    }

    #[cfg(test)]
    pub(crate) fn undo_for_test(&mut self, cx: &mut Context<Self>) {
        self.undo(cx);
    }

    #[cfg(test)]
    pub(crate) const fn busy_for_test(&self) -> bool {
        self.busy
    }
}

/// `YYYY-MM-DD HH:MM` in local time.
fn local_time(time_ms: u64) -> String {
    let offset = crate::win::clock().utc_offset;
    let secs = i64::try_from(time_ms / 1000).unwrap_or(i64::MAX) + offset;
    let (y, m, d) = arke_core::time::civil_from_days(secs.div_euclid(86_400));
    let in_day = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        in_day / 3600,
        in_day % 3600 / 60
    )
}

/// A small check box (no label: the row is its label).
fn tick(on: bool, enabled: bool) -> gpui::Div {
    div()
        .flex_none()
        .size(theme::icon())
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::r_4())
        .border_1()
        .when(on, |d| {
            d.bg(theme::signal()).border_color(theme::signal()).child(
                gpui::svg()
                    .path(crate::assets::Icon::Check.path())
                    .size(theme::icon_sm())
                    .text_color(theme::on_signal()),
            )
        })
        .when(!on, |d| {
            d.border_color(if enabled {
                theme::line_strong()
            } else {
                theme::line()
            })
        })
}

/// A small pill beside a row (its state, or why it wasn't undone).
fn badge(text: impl Into<SharedString>, bad: bool) -> gpui::Div {
    div()
        .flex_none()
        .px(theme::s_4())
        .rounded(theme::r_4())
        .bg(theme::wash())
        .text_color(if bad {
            theme::danger()
        } else {
            theme::text_muted()
        })
        .child(text.into())
}

impl RenameHistoryDialog {
    #[allow(
        clippy::too_many_lines,
        reason = "one element tree, easier to read in one piece"
    )]
    fn render_list(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut children: Vec<gpui::AnyElement> = Vec::new();
        let mut shown = 0;
        let mut ix = 0;
        while ix < self.entries.len() && shown < ROWS {
            let op = self.entries[ix].op.clone();
            let end = self.entries[ix..]
                .iter()
                .position(|e| e.op != op)
                .map_or(self.entries.len(), |n| ix + n);
            let group = &self.entries[ix..end];
            let first = &group[0];
            let any_undoable = group.iter().any(undoable);
            let all_picked = any_undoable
                && group
                    .iter()
                    .filter(|e| undoable(e))
                    .all(|e| self.picked.contains(&key_of(e)));
            let title = t!(
                "rename_history.op",
                time = local_time(first.time_ms),
                folder = first.dir.display(),
                count = group.len()
            )
            .into_owned();
            let op_click = op;
            children.push(
                div()
                    .id(("history-op", ix))
                    .a11y(gpui::Role::CheckBox, title.clone())
                    .aria_toggled(crate::a11y::toggled(all_picked))
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .pt(theme::s_8())
                    .pb(theme::s_4())
                    .text_size(theme::fs_12())
                    .font_weight(theme::FW_STRONG)
                    .when(any_undoable, |d| {
                        d.cursor_pointer().on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| this.pick_op(&op_click, cx),
                        ))
                    })
                    .child(tick(all_picked, any_undoable))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .when(first.is_undo, |d| {
                        d.child(badge(t!("rename_history.undo_mark").into_owned(), false))
                    })
                    .when(!first.finished, |d| {
                        d.child(badge(t!("rename_history.cut_short").into_owned(), true))
                    })
                    .into_any_element(),
            );
            for e in group {
                if shown >= ROWS {
                    break;
                }
                shown += 1;
                let key = key_of(e);
                let can = undoable(e);
                let on = self.picked.contains(&key);
                let note = self
                    .refused
                    .get(&key)
                    .map(|why| (why.clone(), true))
                    .or_else(|| match e.state {
                        EntryState::Undone => {
                            Some((t!("rename_history.state_undone").into_owned(), false))
                        }
                        EntryState::Failed => {
                            Some((t!("rename_history.state_failed").into_owned(), false))
                        }
                        EntryState::Stranded => Some((
                            t!("rename_history.state_stranded", name = e.now.as_str()).into_owned(),
                            true,
                        )),
                        EntryState::Renamed => None,
                    });
                let row_label = format!("{} → {}", e.from, e.to);
                children.push(
                    div()
                        .id(("history-row", shown))
                        .a11y(gpui::Role::CheckBox, row_label)
                        .aria_toggled(crate::a11y::toggled(on))
                        .flex()
                        .items_center()
                        .gap(theme::s_8())
                        .py(theme::s_4())
                        .pl(theme::s_16())
                        .text_size(theme::fs_12())
                        .when(can, |d| {
                            d.cursor_pointer().on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| this.toggle(key.clone(), cx),
                            ))
                        })
                        .child(tick(on, can))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme::text_muted())
                                .child(e.from.clone()),
                        )
                        .child(div().text_color(theme::text_disabled()).child("→"))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(!can, |d| d.text_color(theme::text_disabled()))
                                .child(e.to.clone()),
                        )
                        .children(note.map(|(n, bad)| badge(n, bad)))
                        .into_any_element(),
                );
            }
            ix = end;
        }
        let more = self.entries.len().saturating_sub(shown);
        div()
            .id("history-list")
            .a11y(gpui::Role::Group, t!("rename_history.title"))
            .flex()
            .flex_col()
            .max_h(theme::scaled_px(360.))
            .overflow_y_scroll()
            .px(theme::s_8())
            .pb(theme::s_4())
            .rounded(theme::r_8())
            .border_1()
            .border_color(theme::line())
            .children(children)
            .when(self.entries.is_empty(), |d| {
                d.child(
                    div()
                        .py(theme::s_12())
                        .text_size(theme::fs_12())
                        .text_color(theme::text_muted())
                        .child(t!("rename_history.empty").into_owned()),
                )
            })
            .when(more > 0, |d| {
                d.child(
                    div()
                        .py(theme::s_4())
                        .text_size(theme::fs_12())
                        .text_color(theme::text_muted())
                        .child(t!("bulk_rename.more", count = more).into_owned()),
                )
            })
    }
}

impl Render for RenameHistoryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = t!("rename_history.title").into_owned();
        let picked = self.picked.len();
        let can_undo = picked > 0 && !self.busy;
        let n = self.last_count(cx);
        let panel = div()
            .id("rename-history")
            .a11y(gpui::Role::Dialog, title.clone())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &RenameHistoryClose, _, cx| this.close(cx)))
            // Clicks on the panel don't close it.
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(theme::scaled_px(680.))
            .p(theme::s_20())
            .flex()
            .flex_col()
            .gap(theme::s_12())
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .ui_font()
            .text_size(theme::fs_14())
            .text_color(theme::text())
            .child(
                div()
                    .text_size(theme::fs_15())
                    .font_weight(theme::FW_STRONG)
                    .child(title),
            )
            .child(
                div()
                    .text_color(theme::text_muted())
                    .child(t!("rename_history.intro").into_owned()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .child(div().w(theme::scaled_px(64.)).child(field(&self.last_n, window, cx)))
                    .child(
                        button(
                            "history-pick-last",
                            t!("rename_history.pick_last", count = n).into_owned(),
                            false,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_last(cx))),
                    )
                    .child(
                        button("history-clear", t!("rename_history.clear").into_owned(), false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear(cx))),
                    ),
            )
            .child(self.render_list(cx))
            .children(self.message.clone().map(|m| {
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(m)
            }))
            .when(crate::a11y::active(), |d| {
                d.child(crate::a11y::end_label_scope())
            })
            .child(
                div()
                    .pt(theme::s_4())
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(theme::s_8())
                    .child(
                        button("history-close", t!("props.close").into_owned(), false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx))),
                    )
                    .child(
                        button(
                            "history-undo",
                            t!("rename_history.undo", count = picked).into_owned(),
                            can_undo,
                        )
                        .when(!can_undo, |d| d.text_color(theme::text_disabled()))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.undo(cx))),
                    ),
            );
        // Backdrop: clicking outside closes.
        div()
            .id("rename-history-veil")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::veil())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close(cx)),
            )
            .child(panel)
    }
}
