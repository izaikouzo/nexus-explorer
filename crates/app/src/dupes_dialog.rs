//! Files with the same contents (Nexus M06), from the command palette: searches the folder shown
//! and everything in it ([`crate::dupes`]), then lists each group, largest spare space first.
//! Clicking a file goes to its folder and selects it. Only a list: nothing is deleted from here.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, KeyBinding, Window, actions,
    div, prelude::*,
};
use rust_i18n::t;

use crate::a11y::A11yExt as _;
use crate::dupes::Found;
use crate::net_dialog::button;
use crate::theme::{self, UiFont as _};

actions!(dupes, [DupesClose]);

const CONTEXT: &str = "Dupes";

/// File rows drawn at most.
const ROWS: usize = 400;

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", DupesClose, Some(CONTEXT))]);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DupesEvent {
    Closed,
    /// Go to this file's folder and select it.
    Reveal(PathBuf),
}

enum Message {
    Looked(usize),
    Done(Found),
}

pub(crate) struct DupesDialog {
    root: PathBuf,
    /// Files looked at so far, while searching.
    looked: usize,
    found: Option<Found>,
    /// Set when the dialog closes: the search stops.
    cancel: Arc<AtomicBool>,
    focus: FocusHandle,
}

impl EventEmitter<DupesEvent> for DupesDialog {}

impl Focusable for DupesDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for DupesDialog {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl DupesDialog {
    pub(crate) fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = flume::unbounded();
        let (dir, stop) = (root.clone(), Arc::clone(&cancel));
        crate::explorer::spawn_thread("dupes", move || {
            let looked = tx.clone();
            let found = crate::dupes::find(&dir, &stop, &move |n| {
                let _ = looked.send(Message::Looked(n));
            });
            let _ = tx.send(Message::Done(found));
        });
        cx.spawn(async move |this, cx| {
            while let Ok(message) = rx.recv_async().await {
                let done = matches!(message, Message::Done(_));
                let alive = this
                    .update(cx, |this, cx| {
                        match message {
                            Message::Looked(n) => this.looked = n,
                            Message::Done(found) => this.found = Some(found),
                        }
                        cx.notify();
                    })
                    .is_ok();
                if done || !alive {
                    break;
                }
            }
        })
        .detach();
        Self {
            root,
            looked: 0,
            found: None,
            cancel,
            focus,
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        cx.emit(DupesEvent::Closed);
    }

    /// `path` from the folder searched (the whole path if it's elsewhere).
    fn shown_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .map_or_else(|_| path.display().to_string(), |p| p.display().to_string())
    }

    #[cfg(test)]
    pub(crate) fn groups_for_test(&self) -> Option<Vec<crate::dupes::Group>> {
        self.found.as_ref().map(|f| f.groups.clone())
    }

    #[cfg(test)]
    pub(crate) fn reveal_for_test(&mut self, group: usize, ix: usize, cx: &mut Context<Self>) {
        if let Some(path) = self
            .found
            .as_ref()
            .and_then(|f| f.groups.get(group))
            .and_then(|g| g.paths.get(ix))
        {
            cx.emit(DupesEvent::Reveal(path.clone()));
        }
    }
}

impl Render for DupesDialog {
    #[allow(
        clippy::too_many_lines,
        reason = "one element tree, easier to read in one piece"
    )]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = t!("dupes.title").into_owned();
        let format_size = arke_core::format::format_size;
        let status = match &self.found {
            None => t!("dupes.searching", count = self.looked).into_owned(),
            Some(f) if f.groups.is_empty() => t!("dupes.none", count = f.files).into_owned(),
            Some(f) => {
                let files: usize = f.groups.iter().map(|g| g.paths.len()).sum();
                let spare: u64 = f.groups.iter().map(crate::dupes::Group::spare).sum();
                t!(
                    "dupes.summary",
                    groups = f.groups.len(),
                    files = files,
                    size = format_size(spare),
                    count = f.files
                )
                .into_owned()
            }
        };
        let mut notes = Vec::new();
        if let Some(f) = &self.found {
            if f.capped {
                notes.push(t!("dupes.capped", count = crate::dupes::MAX_FILES).into_owned());
            }
            if f.unreadable > 0 {
                notes.push(t!("dupes.unreadable", count = f.unreadable).into_owned());
            }
        }
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        let mut drawn = 0;
        let mut more = 0;
        for (g, group) in self.found.iter().flat_map(|f| f.groups.iter()).enumerate() {
            if drawn >= ROWS {
                more += group.paths.len();
                continue;
            }
            rows.push(
                div()
                    .pt(theme::s_8())
                    .px(theme::s_8())
                    .text_size(theme::fs_12())
                    .font_weight(theme::FW_STRONG)
                    .text_color(theme::text_muted())
                    .child(
                        t!(
                            "dupes.group",
                            size = format_size(group.size),
                            count = group.paths.len()
                        )
                        .into_owned(),
                    )
                    .into_any_element(),
            );
            for (ix, path) in group.paths.iter().enumerate() {
                drawn += 1;
                let shown = self.shown_path(path);
                let path = path.clone();
                rows.push(
                    div()
                        .id(("dupe", g * 100_000 + ix))
                        .a11y(gpui::Role::ListItem, shown.clone())
                        .py(theme::s_4())
                        .px(theme::s_8())
                        .rounded(theme::r_8())
                        .text_size(theme::fs_13())
                        .truncate()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::wash()))
                        .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                            cx.emit(DupesEvent::Reveal(path.clone()));
                        }))
                        .child(shown)
                        .into_any_element(),
                );
            }
        }
        let panel = div()
            .id("dupes")
            .a11y(gpui::Role::Dialog, title.clone())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &DupesClose, _, cx| this.close(cx)))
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
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .truncate()
                    .child(self.root.display().to_string()),
            )
            .child(div().text_size(theme::fs_13()).child(status))
            .children(notes.into_iter().map(|n| {
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(n)
            }))
            .when(!rows.is_empty(), |d| {
                d.child(
                    div()
                        .id("dupe-items")
                        .flex()
                        .flex_col()
                        .max_h(theme::scaled_px(380.))
                        .overflow_y_scroll()
                        .p(theme::s_4())
                        .rounded(theme::r_8())
                        .border_1()
                        .border_color(theme::line())
                        .children(rows)
                        .when(more > 0, |d| {
                            d.child(
                                div()
                                    .py(theme::s_4())
                                    .px(theme::s_8())
                                    .text_size(theme::fs_12())
                                    .text_color(theme::text_muted())
                                    .child(t!("bulk_rename.more", count = more).into_owned()),
                            )
                        }),
                )
            })
            .when(crate::a11y::active(), |d| {
                d.child(crate::a11y::end_label_scope())
            })
            .child(
                div().pt(theme::s_4()).flex().justify_end().child(
                    button("dupes-close", t!("props.close").into_owned(), true)
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx))),
                ),
            );
        div()
            .id("dupes-veil")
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
