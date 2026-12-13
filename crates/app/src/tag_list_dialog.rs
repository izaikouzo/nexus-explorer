//! Tag list (Nexus M04): every tagged file and folder, all of them or one tag's, opened from the
//! sidebar's Tags row. Opening it first finds items that moved since (also outside the app) by
//! their file identity; those still not found are dimmed, and their tags can be taken off at once.
//! Clicking an item goes to its folder and selects it.

use std::path::PathBuf;

use arke_core::tags::{TagDef, Tagged};
use gpui::{
    App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, KeyBinding, Window, actions,
    div, prelude::*, px,
};
use rust_i18n::t;

use crate::a11y::A11yExt as _;
use crate::net_dialog::button;
use crate::theme::{self, UiFont as _};

actions!(tag_list, [TagListClose]);

const CONTEXT: &str = "TagList";

/// Item rows drawn at most.
const ROWS: usize = 400;

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", TagListClose, Some(CONTEXT))]);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TagListEvent {
    Closed,
    /// Go to this item's folder and select it.
    Reveal(PathBuf),
}

pub(crate) struct TagListDialog {
    defs: Vec<TagDef>,
    items: Vec<Tagged>,
    /// Paths not found when the list was opened.
    lost: Vec<PathBuf>,
    /// The tag shown (`None`: every tagged item).
    filter: Option<u32>,
    focus: FocusHandle,
}

impl EventEmitter<TagListEvent> for TagListDialog {}

impl Focusable for TagListDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TagListDialog {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let lost = crate::tags::relocate(cx);
        let (defs, items) = crate::tags::snapshot(cx);
        Self {
            defs,
            items,
            lost,
            filter: None,
            focus,
        }
    }

    #[allow(clippy::unused_self, reason = "a method like the other dialog actions")]
    fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(TagListEvent::Closed);
    }

    fn pick(&mut self, filter: Option<u32>, cx: &mut Context<Self>) {
        self.filter = filter;
        cx.notify();
    }

    /// Takes the tags off the items that weren't found.
    fn forget_lost(&mut self, cx: &mut Context<Self>) {
        let lost = std::mem::take(&mut self.lost);
        crate::tags::forget(cx, &lost);
        let (defs, items) = crate::tags::snapshot(cx);
        self.defs = defs;
        self.items = items;
        cx.notify();
    }

    fn is_lost(&self, item: &Tagged) -> bool {
        self.lost.iter().any(|p| p == &item.path)
    }

    fn shown(&self) -> Vec<&Tagged> {
        self.items
            .iter()
            .filter(|i| self.filter.is_none_or(|id| i.tags.contains(&id)))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn shown_for_test(&self) -> Vec<PathBuf> {
        self.shown().into_iter().map(|i| i.path.clone()).collect()
    }

    #[cfg(test)]
    pub(crate) fn pick_for_test(&mut self, filter: Option<u32>, cx: &mut Context<Self>) {
        self.pick(filter, cx);
    }

    #[cfg(test)]
    pub(crate) fn reveal_for_test(&mut self, ix: usize, cx: &mut Context<Self>) {
        let path = self.shown()[ix].path.clone();
        cx.emit(TagListEvent::Reveal(path));
    }
}

/// A chip that picks which tag is shown.
fn chip(
    id: (&'static str, usize),
    label: String,
    color: Option<u32>,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .a11y(gpui::Role::RadioButton, label.clone())
        .aria_toggled(crate::a11y::toggled(on))
        .h(theme::h_ctl_sm())
        .px(theme::s_8())
        .flex()
        .items_center()
        .gap(theme::s_4())
        .rounded(theme::r_8())
        .border_1()
        .text_size(theme::fs_12())
        .cursor_pointer()
        .when(on, |d| {
            d.bg(theme::signal_wash())
                .border_color(theme::signal_line())
        })
        .when(!on, |d| {
            d.border_color(theme::line()).hover(|s| s.bg(theme::wash()))
        })
        .children(color.map(|c| {
            div()
                .size(px(8.))
                .rounded(theme::R_FULL)
                .bg(theme::swatch(c))
        }))
        .child(label)
}

impl Render for TagListDialog {
    #[allow(
        clippy::too_many_lines,
        reason = "one element tree, easier to read in one piece"
    )]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = t!("tags.title").into_owned();
        let count = |id: u32| self.items.iter().filter(|i| i.tags.contains(&id)).count();
        let mut chips = vec![
            chip(
                ("tag-chip-all", 0),
                t!("tags.all", count = self.items.len()).into_owned(),
                None,
                self.filter.is_none(),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick(None, cx)))
            .into_any_element(),
        ];
        for (ix, def) in self.defs.iter().enumerate() {
            let n = count(def.id);
            if n == 0 {
                continue;
            }
            let id = def.id;
            chips.push(
                chip(
                    ("tag-chip", ix),
                    format!("{} {n}", def.name),
                    Some(def.color),
                    self.filter == Some(id),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.pick(Some(id), cx)))
                .into_any_element(),
            );
        }
        let shown = self.shown();
        let more = shown.len().saturating_sub(ROWS);
        let rows: Vec<gpui::AnyElement> = shown
            .iter()
            .take(ROWS)
            .enumerate()
            .map(|(ix, item)| {
                let lost = self.is_lost(item);
                let name = item.path.file_name().map_or_else(
                    || item.path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let folder = item
                    .path
                    .parent()
                    .map_or_default(|p| p.display().to_string());
                let colors: Vec<u32> = item
                    .tags
                    .iter()
                    .filter_map(|id| self.defs.iter().find(|d| d.id == *id))
                    .map(|d| d.color)
                    .collect();
                let path = item.path.clone();
                div()
                    .id(("tag-item", ix))
                    .a11y(gpui::Role::ListItem, name.clone())
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .py(theme::s_4())
                    .px(theme::s_8())
                    .rounded(theme::r_8())
                    .text_size(theme::fs_13())
                    .when(!lost, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(theme::wash()))
                            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                cx.emit(TagListEvent::Reveal(path.clone()));
                            }))
                    })
                    .child(div().flex_none().flex().gap(px(3.)).children(
                        colors.into_iter().take(3).map(|c| {
                            div()
                                .size(px(8.))
                                .rounded(theme::R_FULL)
                                .bg(theme::swatch(c))
                        }),
                    ))
                    .child(
                        div()
                            .flex_none()
                            .max_w(theme::scaled_px(260.))
                            .truncate()
                            .when(lost, |d| d.text_color(theme::text_disabled()))
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_muted())
                            .child(folder),
                    )
                    .when(lost, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .px(theme::s_4())
                                .rounded(theme::r_4())
                                .bg(theme::wash())
                                .text_size(theme::fs_12())
                                .text_color(theme::danger())
                                .child(t!("tags.not_found").into_owned()),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        let lost = self.lost.len();
        let panel = div()
            .id("tag-list")
            .a11y(gpui::Role::Dialog, title.clone())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &TagListClose, _, cx| this.close(cx)))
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
                    .id("tag-chips")
                    .a11y(gpui::Role::RadioGroup, t!("tags.title"))
                    .flex()
                    .flex_wrap()
                    .gap(theme::s_8())
                    .children(chips),
            )
            .child(
                div()
                    .id("tag-items")
                    .flex()
                    .flex_col()
                    .max_h(theme::scaled_px(380.))
                    .overflow_y_scroll()
                    .p(theme::s_4())
                    .rounded(theme::r_8())
                    .border_1()
                    .border_color(theme::line())
                    .children(rows)
                    .when(shown.is_empty(), |d| {
                        d.child(
                            div()
                                .py(theme::s_12())
                                .px(theme::s_8())
                                .text_size(theme::fs_12())
                                .text_color(theme::text_muted())
                                .child(t!("tags.empty").into_owned()),
                        )
                    })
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
                    .when(lost > 0, |d| {
                        d.child(
                            button(
                                "tag-forget-lost",
                                t!("tags.forget_lost", count = lost).into_owned(),
                                false,
                            )
                            .on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.forget_lost(cx)),
                            ),
                        )
                    })
                    .child(
                        button("tag-close", t!("props.close").into_owned(), true)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close(cx))),
                    ),
            );
        div()
            .id("tag-list-veil")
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
