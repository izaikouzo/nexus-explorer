//! Bulk rename dialog (Nexus M04): Find & replace, a numbered pattern, case, or text before and
//! after, with every new name shown before anything changes.
//!
//! The names come from [`arke_core::bulk_rename::compute`] (pure, so the list is a dry run, rule
//! 2): a taken name is numbered (`_2`, rule 1) and marked, an invalid one keeps its old name and
//! shows why. Apply hands the changed pairs back to the workspace, which has the pane run them
//! ([`arke_core::rename_exec::run`]: no-replace renames, temporary names for swaps, a journal).
//! The layout follows rustyfiles' bulk rename (four tabs over a before/after list); the parts are
//! Arke's.

use std::path::PathBuf;

use arke_core::bulk_rename::{
    CaseKind, Mode, Planned, RenameError, RenameItem, RenameSpec, attempted, compute,
};
use gpui::{
    App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyBinding,
    SharedString, Subscription, Window, actions, div, prelude::*,
};
use rust_i18n::t;

use crate::a11y::A11yExt as _;
use crate::net_dialog::{button, field, label};
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{self, UiFont as _};

actions!(bulk_rename, [BulkRenameCancel]);

const CONTEXT: &str = "BulkRename";

/// Preview rows drawn at most (the counts above still cover every item).
const PREVIEW_ROWS: usize = 500;

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", BulkRenameCancel, Some(CONTEXT))]);
}

/// What the pane asks to rename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BulkRenameAsk {
    /// The folder.
    pub(crate) dir: PathBuf,
    /// The items, in the list's order.
    pub(crate) items: Vec<RenameItem>,
    /// Every other name in the folder (hidden ones included).
    pub(crate) existing: Vec<String>,
    /// Today as `YYYY-MM-DD` (local).
    pub(crate) today: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BulkRenameEvent {
    /// Rename these (old name, new name) in `dir`.
    Apply {
        dir: PathBuf,
        pairs: Vec<(String, String)>,
    },
    /// Cancelled or closed.
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Find,
    Pattern,
    Case,
    Affix,
}

pub(crate) struct BulkRenameDialog {
    ask: BulkRenameAsk,
    tab: Tab,
    find: Entity<TextInput>,
    replace: Entity<TextInput>,
    pattern: Entity<TextInput>,
    start: Entity<TextInput>,
    step: Entity<TextInput>,
    prefix: Entity<TextInput>,
    suffix: Entity<TextInput>,
    regex: bool,
    ignore_case: bool,
    include_ext: bool,
    case: CaseKind,
    preview: Vec<Result<Planned, RenameError>>,
    /// The name each item would get before it is checked (shown for a refused one).
    attempted: Vec<Option<String>>,
    focus: FocusHandle,
    _inputs: Vec<Subscription>,
}

impl EventEmitter<BulkRenameEvent> for BulkRenameDialog {}

impl Focusable for BulkRenameDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BulkRenameDialog {
    pub(crate) fn new(ask: BulkRenameAsk, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = |placeholder: String, text: &str, cx: &mut Context<Self>| {
            let text = text.to_owned();
            cx.new(|cx| {
                let mut input = TextInput::new(placeholder, cx);
                if !text.is_empty() {
                    input.set_text(text, cx);
                }
                input
            })
        };
        // The placeholders are examples: the labels above the fields already name them.
        let find = input(t!("bulk_rename.find_hint").into_owned(), "", cx);
        let replace = input(t!("bulk_rename.replace_hint").into_owned(), "", cx);
        let pattern = input(t!("bulk_rename.pattern").into_owned(), "{name}_{n:03}", cx);
        let start = input(String::new(), "1", cx);
        let step = input(String::new(), "1", cx);
        let prefix = input(t!("bulk_rename.prefix_hint").into_owned(), "", cx);
        let suffix = input(t!("bulk_rename.suffix_hint").into_owned(), "", cx);
        let inputs = [&find, &replace, &pattern, &start, &step, &prefix, &suffix]
            .into_iter()
            .map(|i| cx.subscribe_in(i, window, Self::on_input))
            .collect();
        window.focus(&find.focus_handle(cx), cx);
        let mut this = Self {
            ask,
            tab: Tab::Find,
            find,
            replace,
            pattern,
            start,
            step,
            prefix,
            suffix,
            regex: false,
            ignore_case: true,
            include_ext: false,
            case: CaseKind::Lower,
            preview: Vec::new(),
            attempted: Vec::new(),
            focus: cx.focus_handle(),
            _inputs: inputs,
        };
        this.recompute(cx);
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
            InputEvent::Confirm => self.apply(cx),
            InputEvent::Cancel => self.cancel(cx),
            InputEvent::Changed => self.recompute(cx),
        }
    }

    fn spec(&self, cx: &App) -> RenameSpec {
        let text = |i: &Entity<TextInput>| i.read(cx).text().to_owned();
        let number = |i: &Entity<TextInput>| i.read(cx).text().trim().parse::<i64>().unwrap_or(1);
        let mode = match self.tab {
            Tab::Find => Mode::FindReplace {
                find: text(&self.find),
                replace: text(&self.replace),
                case_insensitive: self.ignore_case,
                regex: self.regex,
            },
            Tab::Pattern => Mode::Pattern {
                pattern: text(&self.pattern),
                start: number(&self.start),
                step: number(&self.step),
            },
            Tab::Case => Mode::Case(self.case),
            Tab::Affix => Mode::PrefixSuffix {
                prefix: text(&self.prefix),
                suffix: text(&self.suffix),
            },
        };
        RenameSpec {
            mode,
            include_ext: self.include_ext,
            existing: self.ask.existing.clone(),
            today: self.ask.today.clone(),
        }
    }

    fn recompute(&mut self, cx: &mut Context<Self>) {
        let spec = self.spec(cx);
        self.preview = compute(&self.ask.items, &spec);
        self.attempted = attempted(&self.ask.items, &spec);
        cx.notify();
    }

    /// The pairs that change (refused items keep their name).
    fn pairs(&self) -> Vec<(String, String)> {
        self.ask
            .items
            .iter()
            .zip(&self.preview)
            .filter_map(|(item, r)| match r {
                Ok(p) if p.name != item.name => Some((item.name.clone(), p.name.clone())),
                _ => None,
            })
            .collect()
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let pairs = self.pairs();
        if pairs.is_empty() {
            return;
        }
        cx.emit(BulkRenameEvent::Apply {
            dir: self.ask.dir.clone(),
            pairs,
        });
    }

    #[allow(clippy::unused_self, reason = "a method like the other dialog actions")]
    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(BulkRenameEvent::Closed);
    }

    fn set_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        let first = match tab {
            Tab::Find => Some(&self.find),
            Tab::Pattern => Some(&self.pattern),
            Tab::Case => None,
            Tab::Affix => Some(&self.prefix),
        };
        match first {
            Some(input) => window.focus(&input.focus_handle(cx), cx),
            None => window.focus(&self.focus, cx),
        }
        self.recompute(cx);
    }

    #[cfg(test)]
    pub(crate) fn type_for_test(&mut self, which: &str, text: &str, cx: &mut Context<Self>) {
        let (input, tab) = match which {
            "find" => (&self.find, Tab::Find),
            "replace" => (&self.replace, Tab::Find),
            "pattern" => (&self.pattern, Tab::Pattern),
            "prefix" => (&self.prefix, Tab::Affix),
            "suffix" => (&self.suffix, Tab::Affix),
            _ => panic!("no input {which}"),
        };
        // Typing into a field means its tab is the one in use.
        self.tab = tab;
        input.update(cx, |i, cx| i.set_text(text.to_owned(), cx));
        self.recompute(cx);
    }

    #[cfg(test)]
    pub(crate) fn pairs_for_test(&self) -> Vec<(String, String)> {
        self.pairs()
    }

    #[cfg(test)]
    pub(crate) fn shown_for_test(&self) -> Vec<String> {
        self.ask
            .items
            .iter()
            .zip(&self.preview)
            .enumerate()
            .map(|(ix, (item, r))| match r {
                Ok(p) => p.name.clone(),
                Err(_) => self
                    .attempted
                    .get(ix)
                    .cloned()
                    .flatten()
                    .unwrap_or_else(|| item.name.clone()),
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn apply_for_test(&mut self, cx: &mut Context<Self>) {
        self.apply(cx);
    }
}

/// One choice in a row (tabs, case kinds), like the network dialog's chips.
fn chip(
    id: impl Into<gpui::ElementId>,
    text: impl Into<SharedString>,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    let text = text.into();
    div()
        .id(id)
        .a11y(gpui::Role::RadioButton, text.clone())
        .aria_toggled(crate::a11y::toggled(on))
        .h(theme::s_24())
        .px(theme::s_8())
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::r_4())
        .cursor_pointer()
        .text_size(theme::fs_12())
        .when(on, |d| {
            d.bg(theme::signal())
                .text_color(theme::on_signal())
                .font_weight(theme::FW_STRONG)
        })
        .when(!on, |d| {
            d.text_color(theme::text_muted())
                .hover(|s| s.bg(theme::wash_strong()))
        })
        .child(text)
}

/// A check box with its label.
fn check(id: &'static str, text: String, on: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .a11y(gpui::Role::CheckBox, text.clone())
        .aria_toggled(crate::a11y::toggled(on))
        .flex()
        .items_center()
        .gap(theme::s_8())
        .cursor_pointer()
        .text_size(theme::fs_12())
        .child(
            div()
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
                .when(!on, |d| d.border_color(theme::line_strong())),
        )
        .child(text)
}

impl BulkRenameDialog {
    fn render_fields(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let labeled = |text: String, input: &Entity<TextInput>| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(theme::s_4())
                .child(label(text))
                .child(field(input, window, cx))
        };
        let row = div().flex().gap(theme::s_12());
        match self.tab {
            Tab::Find => div()
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .child(
                    row.child(labeled(t!("bulk_rename.find").into_owned(), &self.find))
                        .child(labeled(
                            t!("bulk_rename.replace").into_owned(),
                            &self.replace,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(theme::s_16())
                        .child(
                            check(
                                "bulk-regex",
                                t!("bulk_rename.regex").into_owned(),
                                self.regex,
                            )
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| {
                                    this.regex = !this.regex;
                                    this.recompute(cx);
                                },
                            )),
                        )
                        .child(
                            check(
                                "bulk-ignore-case",
                                t!("bulk_rename.ignore_case").into_owned(),
                                self.ignore_case,
                            )
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| {
                                    this.ignore_case = !this.ignore_case;
                                    this.recompute(cx);
                                },
                            )),
                        ),
                ),
            Tab::Pattern => div()
                .flex()
                .flex_col()
                .gap(theme::s_8())
                .child(labeled(
                    t!("bulk_rename.pattern").into_owned(),
                    &self.pattern,
                ))
                .child(
                    div()
                        .text_size(theme::fs_12())
                        .text_color(theme::text_muted())
                        .child(t!("bulk_rename.pattern_help").into_owned()),
                )
                .child(
                    row.child(labeled(t!("bulk_rename.start").into_owned(), &self.start))
                        .child(labeled(t!("bulk_rename.step").into_owned(), &self.step)),
                ),
            Tab::Case => {
                let kinds = [
                    (CaseKind::Lower, "bulk-lower", t!("bulk_rename.lower")),
                    (CaseKind::Upper, "bulk-upper", t!("bulk_rename.upper")),
                    (CaseKind::Title, "bulk-title", t!("bulk_rename.title_case")),
                ];
                div().child(
                    div()
                        .id("bulk-case-kinds")
                        .flex()
                        .gap(theme::s_8())
                        .a11y(gpui::Role::RadioGroup, t!("bulk_rename.tab_case"))
                        .children(kinds.into_iter().map(|(kind, id, text)| {
                            chip(id, text.into_owned(), self.case == kind).on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.case = kind;
                                    this.recompute(cx);
                                },
                            ))
                        })),
                )
            }
            Tab::Affix => div().child(
                row.child(labeled(t!("bulk_rename.prefix").into_owned(), &self.prefix))
                    .child(labeled(t!("bulk_rename.suffix").into_owned(), &self.suffix)),
            ),
        }
    }

    fn render_preview(&self) -> gpui::Stateful<gpui::Div> {
        let rows = self
            .ask
            .items
            .iter()
            .zip(&self.preview)
            .take(PREVIEW_ROWS)
            .enumerate()
            .map(|(ix, (item, r))| {
                // A refused name shows what it would have been, so what is wrong can be seen.
                let tried = self
                    .attempted
                    .get(ix)
                    .cloned()
                    .flatten()
                    .filter(|n| !n.is_empty() && n != &item.name);
                let (new, note, bad, same) = match r {
                    Ok(p) => (
                        p.name.clone(),
                        p.numbered.then(|| t!("bulk_rename.numbered").into_owned()),
                        false,
                        p.name == item.name,
                    ),
                    Err(e) => {
                        let mut why = t!(e.key()).into_owned();
                        if let RenameError::BadRegex(detail) = e
                            && !detail.is_empty()
                        {
                            why = format!("{why} ({detail})");
                        }
                        (
                            tried.unwrap_or_else(|| item.name.clone()),
                            Some(why),
                            true,
                            false,
                        )
                    }
                };
                div()
                    .id(("bulk-row", ix))
                    .flex()
                    .items_center()
                    .gap(theme::s_8())
                    .py(theme::s_4())
                    .text_size(theme::fs_12())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme::text_muted())
                            .child(item.name.clone()),
                    )
                    .child(div().text_color(theme::text_disabled()).child("→"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(same, |d| d.text_color(theme::text_disabled()))
                            .when(bad, |d| d.text_color(theme::danger()))
                            .child(new),
                    )
                    .children(note.map(|n| {
                        div()
                            .flex_none()
                            .px(theme::s_4())
                            .rounded(theme::r_4())
                            .bg(theme::wash())
                            .when(bad, |d| d.text_color(theme::danger()))
                            .child(n)
                    }))
            });
        let more = self.ask.items.len().saturating_sub(PREVIEW_ROWS);
        div()
            .id("bulk-preview")
            .a11y(gpui::Role::Group, t!("bulk_rename.preview"))
            .flex()
            .flex_col()
            .max_h(theme::scaled_px(300.))
            .overflow_y_scroll()
            .px(theme::s_8())
            .rounded(theme::r_8())
            .border_1()
            .border_color(theme::line())
            .children(rows)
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

impl Render for BulkRenameDialog {
    #[allow(
        clippy::too_many_lines,
        reason = "one element tree, easier to read in one piece"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = t!("bulk_rename.title").into_owned();
        let changes = self.pairs().len();
        let numbered = self
            .preview
            .iter()
            .filter(|r| matches!(r, Ok(p) if p.numbered))
            .count();
        let refused = self.preview.iter().filter(|r| r.is_err()).count();
        let tabs = [
            (Tab::Find, "bulk-tab-find", t!("bulk_rename.tab_find")),
            (
                Tab::Pattern,
                "bulk-tab-pattern",
                t!("bulk_rename.tab_pattern"),
            ),
            (Tab::Case, "bulk-tab-case", t!("bulk_rename.tab_case")),
            (Tab::Affix, "bulk-tab-affix", t!("bulk_rename.tab_affix")),
        ];
        let panel = div()
            .id("bulk-rename")
            .a11y(gpui::Role::Dialog, title.clone())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &BulkRenameCancel, _, cx| this.cancel(cx)))
            // Clicks on the panel don't close it.
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(theme::scaled_px(640.))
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
                div().text_color(theme::text_muted()).child(
                    t!(
                        "bulk_rename.intro",
                        count = self.ask.items.len(),
                        folder = self.ask.dir.display()
                    )
                    .into_owned(),
                ),
            )
            .child(
                div()
                    .id("bulk-tabs")
                    .flex()
                    .gap(theme::s_8())
                    .a11y(gpui::Role::TabList, t!("bulk_rename.title"))
                    .children(tabs.into_iter().map(|(tab, id, text)| {
                        chip(id, text.into_owned(), self.tab == tab).on_click(cx.listener(
                            move |this, _: &ClickEvent, window, cx| this.set_tab(tab, window, cx),
                        ))
                    })),
            )
            .child(self.render_fields(window, cx))
            .child(
                check(
                    "bulk-include-ext",
                    t!("bulk_rename.include_ext").into_owned(),
                    self.include_ext,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.include_ext = !this.include_ext;
                    this.recompute(cx);
                })),
            )
            .child(
                div()
                    .text_size(theme::fs_12())
                    .text_color(theme::text_muted())
                    .child(
                        t!(
                            "bulk_rename.summary",
                            changes = changes,
                            numbered = numbered,
                            refused = refused
                        )
                        .into_owned(),
                    ),
            )
            .child(self.render_preview())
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
                        button("bulk-rename-cancel", t!("confirm.cancel").into_owned(), false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx))),
                    )
                    .child(
                        button("bulk-rename-apply", t!("bulk_rename.apply").into_owned(), changes > 0)
                            .when(changes == 0, |d| d.text_color(theme::text_disabled()))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.apply(cx))),
                    ),
            );
        // Backdrop: clicking outside cancels.
        div()
            .id("bulk-rename-veil")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::veil())
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.cancel(cx)),
            )
            .child(panel)
    }
}
