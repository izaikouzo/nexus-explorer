//! Design tokens.
//!
//! Two color layers:
//! - **Raw** ([`Palette`]): a few solid colors per theme. Switching theme only swaps this layer.
//! - **Semantic** (the functions below): the only layer components may use. Text, lines and washes are
//!   ink at some opacity, with opacities tuned per theme for contrast targets (noted on [`LIGHT`] / [`DARK`]).
//!
//! Lengths always come from the scales (`S_*` spacing, `H_*` heights, `FS_*` font sizes, `R_*` radii).
//! Literal colors or ad hoc radii outside `theme.rs` are rejected by `tests::ui_code_uses_theme_tokens`.
//!
//! The accent (signal color) is configurable ([`set_accent`]). Any color keeps its hue and chroma and only
//! lightness is adjusted so it stays legible in both light and dark themes ([`accent_for`]).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

use arke_core::filetype::FileKind;
use gpui::{BoxShadow, FontWeight, Hsla, Pixels, Rgba, point, px};

use crate::assets::Icon;

// --- Type ---

/// Default UI font.
pub(crate) const DEFAULT_UI_FONT: &str = "Segoe UI Variable Text";

/// User-selected UI font (`None` if unchanged).
static FONT: parking_lot::RwLock<Option<gpui::SharedString>> = parking_lot::RwLock::new(None);

/// UI font.
pub(crate) fn ui_font() -> gpui::SharedString {
    FONT.read()
        .clone()
        .unwrap_or_else(|| DEFAULT_UI_FONT.into())
}

/// Sets the UI font (empty string means default). Returns whether it changed.
pub(crate) fn set_font(name: &str) -> bool {
    let wanted =
        (!name.trim().is_empty()).then(|| gpui::SharedString::from(name.trim().to_owned()));
    let mut font = FONT.write();
    if *font == wanted {
        return false;
    }
    *font = wanted;
    drop(font);
    LOOK.fetch_add(1, Ordering::Relaxed);
    true
}

/// Sets the UI font on an element; children inherit it. Characters it lacks fall back to
/// DirectWrite's choice for the UI language (see `win::text_locale`).
pub(crate) trait UiFont: gpui::Styled + Sized {
    #[must_use]
    fn ui_font(mut self) -> Self {
        self.text_style().font_family = Some(ui_font());
        self
    }
}

impl<T: gpui::Styled> UiFont for T {}

/// The UI font at `weight`, for measuring text before layout (the breadcrumbs decide what to
/// collapse from it).
pub(crate) fn ui_font_at(weight: FontWeight) -> gpui::Font {
    gpui::Font {
        family: ui_font(),
        features: gpui::FontFeatures::default(),
        fallbacks: None,
        weight,
        style: gpui::FontStyle::Normal,
    }
}

/// Background image under the list and its opacity (0-1).
static BACKDROP: parking_lot::RwLock<Option<(std::path::PathBuf, f32)>> =
    parking_lot::RwLock::new(None);

pub(crate) fn backdrop() -> Option<(std::path::PathBuf, f32)> {
    BACKDROP.read().clone()
}

/// Sets the background image (`None` for none). Returns whether it changed.
pub(crate) fn set_backdrop(image: Option<(std::path::PathBuf, f32)>) -> bool {
    let mut backdrop = BACKDROP.write();
    if *backdrop == image {
        return false;
    }
    *backdrop = image;
    drop(backdrop);
    LOOK.fetch_add(1, Ordering::Relaxed);
    true
}
pub(crate) const FW_STRONG: FontWeight = FontWeight::SEMIBOLD;

// --- Interface scale ---

/// Interface scale in percent (80..=150), applied on top of the Windows DPI scale.
static SCALE_PCT: AtomicU32 = AtomicU32::new(100);

pub(crate) const SCALES: [u32; 6] = [80, 90, 100, 110, 125, 150];

/// Sets the interface scale (percent). Returns whether it changed; every window repaints.
pub(crate) fn set_scale(pct: u32) -> bool {
    let pct = pct.clamp(SCALES[0], SCALES[SCALES.len() - 1]);
    if SCALE_PCT.swap(pct, Ordering::Relaxed) == pct {
        return false;
    }
    LOOK.fetch_add(1, Ordering::Relaxed);
    true
}

pub(crate) fn scale_pct() -> u32 {
    SCALE_PCT.load(Ordering::Relaxed)
}

/// A size in logical pixels at 100%, multiplied by the interface scale.
pub(crate) fn scaled_px(base: f32) -> Pixels {
    px(base * scale_pct() as f32 / 100.)
}

macro_rules! scaled {
    ($name:ident, $base:expr) => {
        #[inline]
        pub(crate) fn $name() -> Pixels {
            scaled_px($base)
        }
    };
}

// Keyboard shortcut badges only (`Ctrl T`, `Esc`); everything else reads at 12 px or more.
scaled!(fs_11, 11.);
// Secondary text: dates, types, sizes, captions, hints.
scaled!(fs_12, 12.);
scaled!(fs_13, 13.);
// Body: list names, menu items, sidebar items, section headings (WinUI's body size).
scaled!(fs_14, 14.);
scaled!(fs_15, 15.);
scaled!(fs_20, 20.);
// Page titles (Home, Settings), semibold.
scaled!(fs_24, 24.);

// --- Spacing and heights (multiples of 4) ---

scaled!(s_2, 2.);
scaled!(s_4, 4.);
scaled!(s_6, 6.);
scaled!(s_8, 8.);
scaled!(s_12, 12.);
scaled!(s_16, 16.);
scaled!(s_20, 20.);
scaled!(s_24, 24.);
// Max tooltip width; longer text wraps.
scaled!(tooltip_max_w, 360.);
scaled!(s_32, 32.);

// List row height (standard density).
scaled!(h_row, 32.);
// List row height in compact density: File Explorer's compact view (21 px at 100%, #438). The
// row is the pointer target, as in Explorer; the rename box shrinks to fit it (`LH_TIGHT`).
scaled!(h_row_compact, 21.);
// Rows a little tighter than standard: split panes (half width), pinned tabs and the column
// view's parent column, outside compact density.
scaled!(h_row_tight, 28.);
// List row height (comfortable).
scaled!(h_row_comfortable, 40.);

/// Sidebar rows (folders, places, tabs, the Shelf, Home and Settings): compact rows in compact
/// density (#438), the standard height otherwise. Section headings keep [`h_row`].
pub(crate) fn h_row_side() -> Pixels {
    by_room(24., 32., 32.)
}

/// The strip between two sidebar sections, a hairline across its middle: a little more room
/// between the groups as the density opens up.
pub(crate) fn side_rule_h() -> Pixels {
    by_room(5., 9., 13.)
}
// Controls: buttons, inputs.
scaled!(h_ctl, 32.);
// Small controls: context bar actions.
scaled!(h_ctl_sm, 26.);
// Controls inside popovers: segments, filter buttons, menu rows.
scaled!(h_ctl_md, 30.);
// Frame top bar.
scaled!(h_bar, 48.);
// Context bar.
scaled!(h_ctx, 44.);
// Column header row.
scaled!(h_header, 30.);

// Sidebar width, including the left margin.
pub(crate) const SIDEBAR_W_BASE: f32 = 248.;
pub(crate) const SIDEBAR_MIN: f32 = 180.;
pub(crate) const SIDEBAR_MAX: f32 = 420.;

static SIDEBAR_BASE: AtomicU32 = AtomicU32::new(0);

/// Sets the dragged sidebar width (at 100%); 0 is the default. Returns whether it changed.
pub(crate) fn set_sidebar_base(base: f32) -> bool {
    let bits = if base <= 0. {
        0
    } else {
        base.clamp(SIDEBAR_MIN, SIDEBAR_MAX).to_bits()
    };
    if SIDEBAR_BASE.swap(bits, Ordering::Relaxed) == bits {
        return false;
    }
    LOOK.fetch_add(1, Ordering::Relaxed);
    true
}

/// The dragged sidebar width at 100% (0 when it is the default).
pub(crate) fn sidebar_base() -> f32 {
    f32::from_bits(SIDEBAR_BASE.load(Ordering::Relaxed))
}

/// Full sidebar width, including the left margin.
pub(crate) fn sidebar_full_width() -> Pixels {
    let bits = SIDEBAR_BASE.load(Ordering::Relaxed);
    scaled_px(if bits == 0 {
        SIDEBAR_W_BASE
    } else {
        f32::from_bits(bits)
    })
}
// Width of the collapsed sidebar: a column of icons (#91).
scaled!(rail_w, 52.);

// --- Gaps around the paper (#429) ---

/// How much room the frame leaves around the paper: 0 compact, 1 standard, 2 comfortable. Follows
/// the density setting.
static ROOM: AtomicU32 = AtomicU32::new(1);

/// Sets the room around the paper from the density setting. Returns whether it changed; windows
/// must repaint if so.
pub(crate) fn set_density(density: crate::settings::Density) -> bool {
    use crate::settings::Density;
    let room = match density {
        Density::Compact => 0,
        Density::Standard => 1,
        Density::Comfortable => 2,
    };
    if ROOM.swap(room, Ordering::Relaxed) == room {
        return false;
    }
    LOOK.fetch_add(1, Ordering::Relaxed);
    true
}

/// The value (at 100%) for the current density.
fn by_room(compact: f32, standard: f32, comfortable: f32) -> Pixels {
    scaled_px(match ROOM.load(Ordering::Relaxed) {
        0 => compact,
        2 => comfortable,
        _ => standard,
    })
}

/// Space between the paper and the window's right and bottom edges, between the two papers of a
/// split tab and before its shared preview. About what Edge leaves around its page; the same
/// when maximized or snapped, as in Edge.
pub(crate) fn paper_gap() -> Pixels {
    by_room(2., 4., 8.)
}

/// The paper's corner radius. It shrinks with [`paper_gap`] so the paper's corner keeps close to
/// the window's own (8 px) corner; a large radius in a thin gap looks loose.
pub(crate) fn r_paper() -> Pixels {
    by_room(6., 8., 12.)
}

// --- The file list's insets (#448) ---

/// Space between the paper's left edge (the sidebar or the split divider) and the list's rows,
/// their highlight and the column header: about File Explorer's (15 px at standard spacing), so a
/// marquee started beside the sidebar starts in empty space rather than on a file.
pub(crate) fn list_inset() -> Pixels {
    by_room(12., 16., 20.)
}

/// How far a list row's highlight (selection, hover, cursor ring, drop target) stays inside the
/// row at its top and bottom, so neighbouring highlighted rows show a gap, as in File Explorer
/// (2 px there). The whole row is still the pointer target. A compact row (21 px) keeps 1 px: 2 px
/// would leave a 17 px highlight, shorter than the name's line.
pub(crate) fn row_wash_inset() -> Pixels {
    by_room(1., 2., 2.)
}

/// Corner radius of a list row's highlight. A compact row's highlight (19 px) takes a smaller one
/// so its sides keep some straight edge, as a standard row's do.
pub(crate) fn r_row() -> Pixels {
    by_room(6., 8., 8.)
}

static SIDEBAR_COLLAPSED: AtomicBool = AtomicBool::new(false);

/// Collapses or expands the sidebar. Returns whether it changed; windows must repaint if so.
pub(crate) fn set_sidebar_collapsed(collapsed: bool) -> bool {
    let changed = SIDEBAR_COLLAPSED.swap(collapsed, Ordering::Relaxed) != collapsed;
    if changed {
        LOOK.fetch_add(1, Ordering::Relaxed);
    }
    changed
}

pub(crate) fn sidebar_collapsed() -> bool {
    SIDEBAR_COLLAPSED.load(Ordering::Relaxed)
}

/// The sidebar's width now: full, or the column of icons.
pub(crate) fn sidebar_width() -> Pixels {
    if sidebar_collapsed() {
        rail_w()
    } else {
        sidebar_full_width()
    }
}
// Search options panel below the filter box (scope, filters, contents): wide enough for every
// control on one line in each language.
scaled!(search_panel_w, 456.);
// Widest value shown on a filter button (a long hand-typed term is cut off).
scaled!(filter_value_max_w, 180.);
// Narrowest filter menu in the search panel.
scaled!(filter_menu_w, 208.);
// The Name column's automatic width, until the user sizes it: what the other columns leave in
// the pane, but at least `col_name()` and at most `col_name_max()` (see `explorer_layout.rs`).
scaled!(col_name, 240.);
scaled!(col_name_max, 480.);
scaled!(col_modified, 140.);
scaled!(col_type, 130.);
scaled!(col_size, 84.);
scaled!(col_extension, 72.);
scaled!(col_attributes, 64.);
scaled!(col_link_target, 240.);
scaled!(col_location, 260.);
/// One icon size of the grid: cell size, the area a thumbnail fills, and the kind icon drawn when
/// there is no thumbnail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tile {
    pub(crate) w: Pixels,
    pub(crate) h: Pixels,
    pub(crate) image: Pixels,
    pub(crate) icon: Pixels,
}

// Height is the image area plus two lines of 12 px file name plus padding (52); both lines must
// fit. Width leaves the name 28 px more than the image, with a floor so short names still fit.
/// Small icons.
pub(crate) const TILE_SMALL: Tile = Tile {
    w: px(84.),
    h: px(100.),
    image: px(48.),
    icon: px(40.),
};
/// Medium icons.
pub(crate) const TILE_MEDIUM: Tile = Tile {
    w: px(96.),
    h: px(116.),
    image: px(64.),
    icon: px(48.),
};
/// Large icons (the default).
pub(crate) const TILE_LARGE: Tile = Tile {
    w: px(116.),
    h: px(140.),
    image: px(88.),
    icon: px(64.),
};
/// Extra large icons.
pub(crate) const TILE_XL: Tile = Tile {
    w: px(220.),
    h: px(244.),
    image: px(192.),
    icon: px(128.),
};
/// The largest icons, past extra large (slider or Ctrl+wheel only).
pub(crate) const TILE_LARGEST: Tile = Tile {
    w: px(284.),
    h: px(308.),
    image: px(256.),
    icon: px(160.),
};
// Details view tree: indent per nesting level and the expand chevron's box.
scaled!(tree_indent, 18.);
scaled!(tree_chevron, 16.);
// Quick Look card: the largest it grows on big screens, and the smallest gap it keeps to the
// window edges (it otherwise takes a share of the window, see `explorer_preview.rs`).
scaled!(ql_max_w, 1280.);
scaled!(ql_max_h, 960.);
scaled!(ql_margin, 24.);
// Comfortable reading width for documents (Quick Look's Markdown).
scaled!(read_w, 760.);
// Quick Look's empty states: the kind icon, large.
scaled!(icon_hero, 96.);
// Title icons (the preview pane's folder name, Quick Look's title bar).
scaled!(icon_lg, 20.);
// Icons.
scaled!(icon, 16.);
scaled!(icon_sm, 12.);

// --- Radii: outer - padding = inner ---

// Badges, kbd, thumbnails.
scaled!(r_4, 4.);
// Buttons, rows, inputs, menu items.
scaled!(r_8, 8.);
// Cards, menus, dialogs.
scaled!(r_12, 12.);
/// Pills, progress bars.
pub(crate) const R_FULL: Pixels = px(999.);
/// Line height (relative to the font size) for text in a box shorter than the default line
/// (1.618): the rename box in a compact row. Still above the UI fonts' ascent plus descent
/// (about 1.33 for Segoe UI and the CJK fallbacks), so nothing is cut off.
pub(crate) const LH_TIGHT: f32 = 1.35;

// --- Raw layer ---

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    ground: Rgba,
    surface: Rgba,
    overlay: Rgba,
    ink: Rgba,
    signal: Rgba,
    danger: Rgba,
    /// Error InfoBar background (WinUI's critical severity fill): soft, so text stays in `ink`
    /// and only the icon carries the danger color.
    danger_surface: Rgba,
    /// Green check for cloud files available on this device (green, as in Windows Explorer).
    synced: Rgba,
    /// Folder compare: an item only one side has (blue, like an added line in a diff).
    diff_unique: Rgba,
    /// Folder compare: an item both sides have in different versions (amber).
    diff_changed: Rgba,
    on_signal: Rgba,
    veil: Rgba,
    /// Fraction of the signal color mixed into the frame.
    frame_tint: f32,
    a_muted: f32,
    a_subtle: f32,
    a_disabled: f32,
    a_line: f32,
    a_line_strong: f32,
    a_wash: f32,
    a_wash_strong: f32,
    a_signal_wash: f32,
    /// OKLCH lightness and chroma for file type colors.
    kind_l: f32,
    kind_c: f32,
}

const fn hex(v: u32) -> Rgba {
    Rgba {
        r: ((v >> 16) & 0xff) as f32 / 255.,
        g: ((v >> 8) & 0xff) as f32 / 255.,
        b: (v & 0xff) as f32 / 255.,
        a: 1.,
    }
}

/// Light. Contrast on surface/ground: muted 8.4/7.8, subtle 5.0/4.8, signal 5.0/4.7.
pub(crate) const LIGHT: Palette = Palette {
    ground: hex(0xf3f3f3),
    surface: hex(0xfbfbfb),
    overlay: hex(0xffffff),
    ink: hex(0x1b1b1b),
    // A clean orange (Tailwind orange-700) rather than the old brick #b9491f, which read brown
    // next to the gray frame.
    signal: hex(0xc2410c),
    danger: hex(0xc4314b),
    danger_surface: hex(0xfde7e9),
    synced: hex(0x107c10),
    diff_unique: hex(0x0a5aa4),
    diff_changed: hex(0x875000),
    on_signal: hex(0xffffff),
    veil: hex(0x141414),
    frame_tint: 0.,
    a_muted: 0.78,
    a_subtle: 0.63,
    a_disabled: 0.36,
    a_line: 0.10,
    a_line_strong: 0.22,
    a_wash: 0.045,
    a_wash_strong: 0.08,
    a_signal_wash: 0.12,
    kind_l: 0.60,
    kind_c: 0.15,
};

/// Dark: a near-black ground with small steps up for paper and floating layers, and text well
/// below white (like Linear), so the window stays calm and only what matters is bright. The text
/// roles still meet their targets. Contrast on surface/ground: muted 7.2/7.6, subtle 4.6/4.8,
/// signal 7.8/8.4.
pub(crate) const DARK: Palette = Palette {
    ground: hex(0x101012),
    surface: hex(0x18191b),
    // Floating layers sit clearly above the paper.
    overlay: hex(0x222326),
    ink: hex(0xcdd0d5),
    // Tailwind orange-400: saturated orange, not salmon.
    signal: hex(0xfb923c),
    danger: hex(0xf07a8c),
    danger_surface: hex(0x331e20),
    synced: hex(0x6ccb5f),
    diff_unique: hex(0x60cdff),
    diff_changed: hex(0xf2c661),
    on_signal: hex(0x1a0f0a),
    veil: hex(0x000000),
    frame_tint: 0.,
    a_muted: 0.77,
    a_subtle: 0.58,
    a_disabled: 0.34,
    a_line: 0.08,
    a_line_strong: 0.16,
    a_wash: 0.045,
    a_wash_strong: 0.08,
    // The signal is bright, so its wash stays low (text on it stays above 9.5:1).
    a_signal_wash: 0.10,
    kind_l: 0.74,
    kind_c: 0.12,
};

/// Dark, gray: the dark theme of Arke 0.4 and earlier, a softer gray with white text, kept for
/// those who prefer it. Contrast on surface/ground: muted 7.6/8.1, subtle 4.8/5.0, signal 6.6/7.5.
pub(crate) const GRAY: Palette = Palette {
    ground: hex(0x1c1c1c),
    surface: hex(0x272727),
    // Floating layers sit clearly above the paper (#272727); at #2c2c2c menus melted into it.
    overlay: hex(0x353535),
    ink: hex(0xf3f3f3),
    danger_surface: hex(0x442726),
    a_muted: 0.70,
    a_subtle: 0.52,
    a_disabled: 0.32,
    a_line: 0.09,
    a_line_strong: 0.20,
    a_wash: 0.05,
    a_wash_strong: 0.09,
    a_signal_wash: 0.15,
    ..DARK
};

// --- Color schemes (Nexus) ---
//
// Named color schemes, each with a light and a dark palette; the light/dark theme setting picks
// which. Worked out from each scheme's own colors with the same contrast targets as Arke's
// palettes (`text_roles_meet_contrast_targets`): where a scheme's text or accent was too faint,
// only its lightness moved (same hue).

const NORD_LIGHT: Palette = Palette {
    ground: hex(0xe5e9f0),
    surface: hex(0xeceff4),
    overlay: hex(0xf8f9fb),
    ink: hex(0x272c38),
    signal: hex(0x476993),
    danger: hex(0xa64b55),
    danger_surface: hex(0xe4dbe1),
    synced: hex(0x738c5c),
    diff_unique: hex(0x40628b),
    diff_changed: hex(0x914d38),
    on_signal: hex(0xffffff),
    a_muted: 0.83,
    a_subtle: 0.68,
    a_signal_wash: 0.12,
    ..LIGHT
};
const NORD_DARK: Palette = Palette {
    ground: hex(0x272c36),
    surface: hex(0x2e3440),
    overlay: hex(0x3b4252),
    ink: hex(0xfbfdff),
    signal: hex(0x88c0d0),
    danger: hex(0xe38189),
    danger_surface: hex(0x443d49),
    synced: hex(0xa3be8c),
    diff_unique: hex(0x95b5d6),
    diff_changed: hex(0xebcb8b),
    on_signal: hex(0x051215),
    a_muted: 0.77,
    a_subtle: 0.58,
    a_signal_wash: 0.1,
    ..DARK
};
const DRACULA_LIGHT: Palette = Palette {
    ground: hex(0xf5efd8),
    surface: hex(0xfffbeb),
    overlay: hex(0xffffff),
    ink: hex(0x1f1f1f),
    signal: hex(0x644ac9),
    danger: hex(0xc73627),
    danger_surface: hex(0xf8e3d3),
    synced: hex(0x14710a),
    diff_unique: hex(0x036a96),
    diff_changed: hex(0x7b6503),
    on_signal: hex(0xffffff),
    a_muted: 0.78,
    a_subtle: 0.63,
    a_signal_wash: 0.12,
    ..LIGHT
};
const DRACULA_DARK: Palette = Palette {
    ground: hex(0x21222c),
    surface: hex(0x282a36),
    overlay: hex(0x343746),
    ink: hex(0xf8f8f2),
    signal: hex(0xbd93f9),
    danger: hex(0xfa5f5d),
    danger_surface: hex(0x41303b),
    synced: hex(0x50fa7b),
    diff_unique: hex(0x8be9fd),
    diff_changed: hex(0xf1fa8c),
    on_signal: hex(0x110d17),
    a_muted: 0.77,
    a_subtle: 0.58,
    a_signal_wash: 0.1,
    ..DARK
};
const SOLARIZED_LIGHT: Palette = Palette {
    ground: hex(0xeee8d5),
    surface: hex(0xfdf6e3),
    overlay: hex(0xfffdf6),
    ink: hex(0x04333f),
    signal: hex(0x006baa),
    danger: hex(0xcc1d20),
    danger_surface: hex(0xf7dccc),
    synced: hex(0x7a8c0a),
    diff_unique: hex(0x1368a1),
    diff_changed: hex(0x7d6013),
    on_signal: hex(0xffffff),
    a_muted: 0.84,
    a_subtle: 0.68,
    a_signal_wash: 0.12,
    ..LIGHT
};
const SOLARIZED_DARK: Palette = Palette {
    ground: hex(0x00212b),
    surface: hex(0x002b36),
    overlay: hex(0x073642),
    ink: hex(0xeee8d5),
    signal: hex(0x3496de),
    danger: hex(0xfb524a),
    danger_surface: hex(0x1e3038),
    synced: hex(0x859900),
    diff_unique: hex(0x3fb1a7),
    diff_changed: hex(0xc2951f),
    on_signal: hex(0x081018),
    a_muted: 0.77,
    a_subtle: 0.58,
    a_signal_wash: 0.1,
    ..DARK
};
const GRUVBOX_LIGHT: Palette = Palette {
    ground: hex(0xebdbb2),
    surface: hex(0xfbf1c7),
    overlay: hex(0xfffaeb),
    ink: hex(0x2d2927),
    signal: hex(0xa73d12),
    danger: hex(0x9d0006),
    danger_surface: hex(0xf0d4b0),
    synced: hex(0x79740e),
    diff_unique: hex(0x076678),
    diff_changed: hex(0x865713),
    on_signal: hex(0xffffff),
    a_muted: 0.86,
    a_subtle: 0.7,
    a_signal_wash: 0.12,
    ..LIGHT
};
const GRUVBOX_DARK: Palette = Palette {
    ground: hex(0x1d2021),
    surface: hex(0x282828),
    overlay: hex(0x3c3836),
    ink: hex(0xf7e7bd),
    signal: hex(0xfabd2f),
    danger: hex(0xf95844),
    danger_surface: hex(0x412e2b),
    synced: hex(0xb8bb26),
    diff_unique: hex(0x86a89b),
    diff_changed: hex(0xfe8019),
    on_signal: hex(0x140f06),
    a_muted: 0.77,
    a_subtle: 0.58,
    a_signal_wash: 0.1,
    ..DARK
};
const TOKYO_NIGHT_LIGHT: Palette = Palette {
    ground: hex(0xd0d5e3),
    surface: hex(0xe1e2e7),
    overlay: hex(0xf2f3f7),
    ink: hex(0x1a1f3a),
    signal: hex(0x0958b7),
    danger: hex(0xb70645),
    danger_surface: hex(0xdcc8d4),
    synced: hex(0x587539),
    diff_unique: hex(0x0b5f7e),
    diff_changed: hex(0x715224),
    on_signal: hex(0xffffff),
    a_muted: 0.83,
    a_subtle: 0.67,
    a_signal_wash: 0.12,
    ..LIGHT
};
const TOKYO_NIGHT_DARK: Palette = Palette {
    ground: hex(0x16161e),
    surface: hex(0x1a1b26),
    overlay: hex(0x24283b),
    ink: hex(0xd0d9fe),
    signal: hex(0x7aa2f7),
    danger: hex(0xf7768e),
    danger_surface: hex(0x352632),
    synced: hex(0x9ece6a),
    diff_unique: hex(0x7dcfff),
    diff_changed: hex(0xe0af68),
    on_signal: hex(0x0b0f18),
    a_muted: 0.77,
    a_subtle: 0.58,
    a_signal_wash: 0.1,
    ..DARK
};

/// Setting values of the schemes, in the order the settings page shows them; `scheme.<id>` is
/// each one's label. "arke" is Arke's own palettes (its dark side follows the dark shade).
/// "custom" is the user's own colors ([`set_custom`]), one set whatever the light/dark setting.
pub(crate) const SCHEMES: [&str; 7] = [
    "arke",
    "nord",
    "dracula",
    "solarized",
    "gruvbox",
    "tokyo_night",
    "custom",
];

/// Index of "custom" in [`SCHEMES`].
const CUSTOM_IX: usize = 6;

/// Light and dark palettes of every scheme but Arke's, in [`SCHEMES`] order.
const SCHEME_PALETTES: [(&Palette, &Palette); 5] = [
    (&NORD_LIGHT, &NORD_DARK),
    (&DRACULA_LIGHT, &DRACULA_DARK),
    (&SOLARIZED_LIGHT, &SOLARIZED_DARK),
    (&GRUVBOX_LIGHT, &GRUVBOX_DARK),
    (&TOKYO_NIGHT_LIGHT, &TOKYO_NIGHT_DARK),
];

/// Index of the scheme in use in [`SCHEMES`] (0: Arke's).
static SCHEME: AtomicU32 = AtomicU32::new(0);

/// Picks the color scheme by its setting value (unknown: Arke's). Returns whether it changed; set
/// it before the dark shade, accent and tint, which are worked out against its palettes.
pub(crate) fn set_scheme(id: &str) -> bool {
    let ix = SCHEMES.iter().position(|s| *s == id).unwrap_or(0) as u32;
    let changed = SCHEME.swap(ix, Ordering::Relaxed) != ix;
    if changed {
        LOOK.fetch_add(1, Ordering::Relaxed);
    }
    changed
}

/// The light and dark palettes of scheme `ix` (`None`: Arke's, or custom colors not set yet).
/// The custom scheme has one palette for both.
fn scheme_at(ix: usize) -> Option<(&'static Palette, &'static Palette)> {
    if ix == CUSTOM_IX {
        return custom_palette().map(|p| (p, p));
    }
    ix.checked_sub(1)
        .and_then(|i| SCHEME_PALETTES.get(i))
        .copied()
}

// --- Custom colors (Nexus) ---

/// The custom palette built by [`set_custom`] (null: none yet). Each change leaks the previous
/// one (a few hundred bytes, only when the user changes a color), so a `&'static` can be handed
/// out like the built-in palettes.
static CUSTOM: AtomicPtr<Palette> = AtomicPtr::new(std::ptr::null_mut());
/// The six colors [`CUSTOM`] was built from (0xRRGGBB, `NO_ACCENT`: from the base palette).
static CUSTOM_COLORS: [AtomicU32; 6] = [const { AtomicU32::new(NO_ACCENT) }; 6];

fn custom_palette() -> Option<&'static Palette> {
    let ptr = CUSTOM.load(Ordering::Acquire);
    // SAFETY: only ever set to a leaked `Box<Palette>`, never freed.
    (!ptr.is_null()).then(|| unsafe { &*ptr })
}

/// Builds the custom palette from up to six colors: frame (sidebar, top bar), paper (the list),
/// menus and dialogs, text, accent, warnings. A missing one comes from Arke's light or dark
/// palette, whichever the paper is closer to. The colors are used as given; only the text
/// strengths, the wash under selected rows and the warning fill are worked out from them, so the
/// secondary text reaches the usual targets where the text color allows. Returns whether it
/// changed.
pub(crate) fn set_custom(colors: [Option<u32>; 6]) -> bool {
    let values = colors.map(|c| c.map_or(NO_ACCENT, |v| v & 0x00ff_ffff));
    let same = !CUSTOM.load(Ordering::Acquire).is_null()
        && CUSTOM_COLORS
            .iter()
            .zip(values)
            .all(|(slot, v)| slot.load(Ordering::Relaxed) == v);
    if same {
        return false;
    }
    let palette = Box::leak(Box::new(custom_from(colors)));
    for (slot, v) in CUSTOM_COLORS.iter().zip(values) {
        slot.store(v, Ordering::Relaxed);
    }
    CUSTOM.store(palette, Ordering::Release);
    LOOK.fetch_add(1, Ordering::Relaxed);
    true
}

/// The palette for [`set_custom`]'s colors.
fn custom_from(colors: [Option<u32>; 6]) -> Palette {
    let [frame, paper, menu, text, accent, danger] = colors.map(|c| c.map(hex));
    let dark = paper.is_some_and(|c| luminance(c) < 0.2);
    let base = if dark { DARK } else { LIGHT };
    let mut p = Palette {
        ground: frame.unwrap_or(base.ground),
        surface: paper.unwrap_or(base.surface),
        overlay: menu.unwrap_or(base.overlay),
        ink: text.unwrap_or(base.ink),
        signal: accent.unwrap_or(base.signal),
        danger: danger.unwrap_or(base.danger),
        ..base
    };
    p.danger_surface = mix(p.surface, p.danger, 0.12);
    let white = hex(0xffffff);
    let (_, _, h) = to_oklch(p.signal);
    let deep = in_gamut(0.17, 0.02, h);
    p.on_signal = if contrast(white, p.signal) >= contrast(deep, p.signal) {
        white
    } else {
        deep
    };
    // The least ink that reaches `target` on both backgrounds, never below the base strength.
    let least = |start: f32, target: f32, p: &Palette| {
        let mut a = start;
        while a < 1.
            && [p.surface, p.ground]
                .iter()
                .any(|&bg| contrast(alpha(p.ink, a), bg) < target)
        {
            a = (a + 0.01).min(1.);
        }
        a
    };
    p.a_muted = least(base.a_muted, 7.0, &p);
    p.a_subtle = least(base.a_subtle, 4.5, &p).min(p.a_muted);
    let mut wash = base.a_signal_wash;
    while wash > 0.04 && contrast(p.ink, mix(p.surface, p.signal, wash)) < 9.5 {
        wash -= 0.005;
    }
    p.a_signal_wash = wash;
    p
}

/// Under the custom scheme, whether its colors read as dark (they decide light or dark then).
pub(crate) fn custom_is_dark() -> Option<bool> {
    (SCHEME.load(Ordering::Relaxed) as usize == CUSTOM_IX)
        .then(custom_palette)
        .flatten()
        .map(|p| luminance(p.surface) < 0.2)
}

/// The six colors on screen now (frame, paper, menus, text, accent, warnings), to start the
/// custom scheme from.
pub(crate) fn current_colors() -> [u32; 6] {
    let p = p();
    [p.ground, p.surface, p.overlay, p.ink, signal(), p.danger].map(pack)
}

/// A color as given (0xRRGGBB), for the custom colors' swatches in Settings.
pub(crate) const fn swatch(rgb: u32) -> Rgba {
    hex(rgb & 0x00ff_ffff)
}

/// Contrast of `rgb` against the paper on screen now, for the custom colors' readability hint.
pub(crate) fn contrast_on_paper(rgb: u32) -> f32 {
    contrast(hex(rgb & 0x00ff_ffff), p().surface)
}

// --- Text strength (Nexus) ---

/// How much secondary text moves toward full ink, 0 to 1, as `f32` bits ([`set_text_strength`]).
static TEXT_LIFT: AtomicU32 = AtomicU32::new(0);

/// Darker (or, on dark themes, brighter) secondary text: `percent` 0 is as designed, 100 is as
/// strong as the main text. Disabled text moves half as far so it still reads as disabled.
/// Returns whether it changed.
pub(crate) fn set_text_strength(percent: u8) -> bool {
    let lift = (f32::from(percent.min(100)) / 100.).to_bits();
    let changed = TEXT_LIFT.swap(lift, Ordering::Relaxed) != lift;
    if changed {
        LOOK.fetch_add(1, Ordering::Relaxed);
    }
    changed
}

/// `a` lifted toward 1 by the text strength (times `share`).
fn lifted(a: f32, share: f32) -> f32 {
    let lift = f32::from_bits(TEXT_LIFT.load(Ordering::Relaxed)) * share;
    a + (1. - a) * lift
}

/// The scheme in use, unless it is Arke's.
fn scheme_palettes() -> Option<(&'static Palette, &'static Palette)> {
    scheme_at(SCHEME.load(Ordering::Relaxed) as usize)
}

/// A scheme other than Arke's is in use: its colors are painted as they are, without Mica.
pub(crate) fn scheme_active() -> bool {
    scheme_palettes().is_some()
}

fn light_palette() -> &'static Palette {
    scheme_palettes().map_or(&LIGHT, |(light, _)| light)
}

/// A mini window in scheme `ix` (in [`SCHEMES`]) and the light or dark theme, for the scheme
/// tiles in Settings. Arke's dark side follows the chosen dark shade.
pub(crate) fn scheme_preview(ix: usize, dark: bool) -> ModePreview {
    // Custom colors not set yet: picking it starts from the colors on screen, so show those.
    let palette = match (scheme_at(ix), dark) {
        (None, _) if ix == CUSTOM_IX => p(),
        (Some((light, _)), false) => light,
        (Some((_, dark)), true) => dark,
        (None, false) => &LIGHT,
        (None, true) if DARK_GRAY.load(Ordering::Relaxed) => &GRAY,
        (None, true) => &DARK,
    };
    ModePreview {
        frame: palette.ground,
        paper: palette.surface,
        ink: alpha(palette.ink, palette.a_muted),
        ink_faint: alpha(palette.ink, palette.a_disabled),
        accent: palette.signal,
    }
}

/// What differs between the two dark shades besides the palette.
struct DarkShade {
    /// Base of the translucent paper under Mica.
    mica_paper: u32,
    /// How much of the frame color lies over Mica (untinted).
    frame_over_mica: f32,
    /// Neutral selection strength.
    selection: f32,
}

const BLACK_SHADE: DarkShade = DarkShade {
    mica_paper: 0x001e_1f22,
    // Half, so the near-black ground still reads through the material.
    frame_over_mica: 0.5,
    selection: 0.11,
};
const GRAY_SHADE: DarkShade = DarkShade {
    mica_paper: 0x003a_3a3a,
    frame_over_mica: 0.35,
    selection: 0.13,
};

static IS_DARK: AtomicBool = AtomicBool::new(false);
/// The dark theme uses the gray shade ([`GRAY`]) instead of the near-black one ([`DARK`]).
static DARK_GRAY: AtomicBool = AtomicBool::new(false);
static MICA: AtomicBool = AtomicBool::new(false);
/// Bumped on every mode or accent change. Each window remembers the version it drew and repaints fully on mismatch.
static LOOK: AtomicU32 = AtomicU32::new(0);

/// Another display preference changed (list columns, date format, ...); all windows must repaint.
pub(crate) fn touch() {
    LOOK.fetch_add(1, Ordering::Relaxed);
}

/// Current look version (mode, accent).
pub(crate) fn look() -> u32 {
    LOOK.load(Ordering::Relaxed)
}

// --- Accent ---

/// No custom accent; use the theme's Arke orange.
const NO_ACCENT: u32 = u32::MAX;
/// Custom accent: light theme signal and its text color, then dark theme signal and its text color (0xRRGGBB).
static ACCENT: [AtomicU32; 4] = [
    AtomicU32::new(NO_ACCENT),
    AtomicU32::new(NO_ACCENT),
    AtomicU32::new(NO_ACCENT),
    AtomicU32::new(NO_ACCENT),
];

/// Wash strength of the custom accent (light, dark theme) as `f32` bits; `NO_ACCENT` means the
/// palette's own.
static ACCENT_WASH: [AtomicU32; 2] = [AtomicU32::new(NO_ACCENT), AtomicU32::new(NO_ACCENT)];

/// Minimum contrast of the signal color against the background when used for text or icons.
const ACCENT_CONTRAST: f32 = 4.5;
/// Max OKLCH lightness of the dark theme signal; brighter and text on the wash drops below 10:1.
const ACCENT_DARK_MAX_L: f32 = 0.75;

/// Settings page swatches (besides Arke orange). Names are locale key suffixes.
pub(crate) const ACCENT_PRESETS: [(&str, u32); 9] = [
    ("blue", 0x0078d4),
    ("indigo", 0x5b5fc7),
    ("purple", 0x8e4ec6),
    ("pink", 0xd6338a),
    ("red", 0xd13438),
    ("amber", 0xc27c0e),
    ("green", 0x2e8b3a),
    ("teal", 0x0e8a8a),
    ("graphite", 0x69797e),
];

/// Color of one hue strip cell (`hue` is the OKLCH angle).
pub(crate) fn accent_from_hue(hue: f32) -> u32 {
    pack(in_gamut(0.62, 0.16, hue))
}

/// Sets the accent (`None` restores Arke orange). Returns whether it changed; windows must repaint if so.
pub(crate) fn set_accent(color: Option<u32>) -> bool {
    let values = match color {
        None => [NO_ACCENT; 4],
        Some(rgb) => {
            let color = hex(rgb & 0x00ff_ffff);
            let (light, on_light) = accent_for(color, light_palette());
            let (dark, on_dark) = accent_for(color, dark_palette());
            [pack(light), pack(on_light), pack(dark), pack(on_dark)]
        }
    };
    let washes = match color {
        None => [NO_ACCENT; 2],
        Some(_) => [
            wash_strength(hex(values[0]), light_palette()).to_bits(),
            wash_strength(hex(values[2]), dark_palette()).to_bits(),
        ],
    };
    for (slot, value) in ACCENT_WASH.iter().zip(washes) {
        slot.store(value, Ordering::Relaxed);
    }
    let mut changed = false;
    for (slot, value) in ACCENT.iter().zip(values) {
        changed |= slot.swap(value, Ordering::Relaxed) != value;
    }
    if changed {
        LOOK.fetch_add(1, Ordering::Relaxed);
    }
    changed
}

/// Default accent (Arke orange) as it appears in the light theme, for the settings swatches and hex input.
pub(crate) const ARKE_ACCENT: u32 = 0x00c2_410c;

/// Signal color actually used for `color` in the current theme. Swatches use it so they match the result.
pub(crate) fn accent_preview(color: u32) -> Rgba {
    accent_for(hex(color & 0x00ff_ffff), p()).0
}

/// Default accent (Arke orange) in the current theme.
pub(crate) fn accent_default() -> Rgba {
    p().signal
}

/// Turns a user color into this theme's signal color plus the text color drawn on it.
///
/// Hue and chroma are kept; only lightness moves (darker in light theme, lighter in dark theme) until it reaches
/// [`ACCENT_CONTRAST`] against both paper and frame. Colors that already pass are left unchanged.
fn accent_for(color: Rgba, palette: &Palette) -> (Rgba, Rgba) {
    let (l, c, h) = to_oklch(color);
    let dark_theme = luminance(palette.surface) < 0.2;
    let clear_enough = |candidate: Rgba| {
        contrast(candidate, palette.surface) >= ACCENT_CONTRAST
            && contrast(candidate, palette.ground) >= ACCENT_CONTRAST
    };
    let mut signal = Rgba { a: 1., ..color };
    let too_bright = dark_theme && l > ACCENT_DARK_MAX_L;
    if too_bright || !clear_enough(signal) {
        // Step toward legibility and stop at the first passing lightness, the closest to the original.
        let mut lightness = if too_bright {
            ACCENT_DARK_MAX_L
        } else {
            l.clamp(0.06, 0.97)
        };
        let step = if dark_theme { 0.005 } else { -0.005 };
        loop {
            signal = in_gamut(lightness, c, h);
            if clear_enough(signal) || !(0.05..=0.98).contains(&lightness) {
                break;
            }
            lightness += step;
        }
    }
    // Text on it: white or a very dark shade of the same hue, whichever contrasts more.
    let white = hex(0xffffff);
    let deep = in_gamut(0.17, 0.02, h);
    let on = if contrast(white, signal) >= contrast(deep, signal) {
        white
    } else {
        deep
    };
    (signal, on)
}

fn pack(c: Rgba) -> u32 {
    let channel = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    (channel(c.r) << 16) | (channel(c.g) << 8) | channel(c.b)
}

/// How strongly `signal` washes selected rows so they stand out from the paper as much as with Arke
/// orange: a fixed alpha leaves dark accents (blue, red) fainter than light ones (orange, amber).
/// Same contrast against the paper also means text on the wash reads the same.
fn wash_strength(signal: Rgba, palette: &Palette) -> f32 {
    let target = contrast(
        mix(palette.surface, palette.signal, palette.a_signal_wash),
        palette.surface,
    );
    let (mut low, mut high) = (palette.a_signal_wash * 0.5, palette.a_signal_wash * 2.);
    for _ in 0..16 {
        let mid = f32::midpoint(low, high);
        if contrast(mix(palette.surface, signal, mid), palette.surface) < target {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}

/// Custom accent for the current theme (`None` if not set). `which`: 0 is the signal, 1 the text on it.
fn accent(which: usize) -> Option<Rgba> {
    let slot = if is_dark() { 2 } else { 0 } + which;
    let value = ACCENT[slot].load(Ordering::Relaxed);
    (value != NO_ACCENT).then(|| hex(value))
}

fn luminance(c: Rgba) -> f32 {
    let lin = |v: f32| {
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG contrast; a translucent `fg` is composited onto `bg` first.
fn contrast(fg: Rgba, bg: Rgba) -> f32 {
    let fg = mix(bg, Rgba { a: 1., ..fg }, fg.a);
    let (a, b) = (luminance(fg), luminance(bg));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Whether Mica is available (Windows 11 and not disabled by environment variable). Set once at startup.
static MICA_AVAILABLE: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_mica_available(on: bool) {
    MICA_AVAILABLE.store(on, Ordering::Relaxed);
    MICA.store(on, Ordering::Relaxed);
}

pub(crate) fn mica_available() -> bool {
    MICA_AVAILABLE.load(Ordering::Relaxed)
}

/// Mica window background (Windows 11): the frame becomes translucent and shows the material.
/// Off when the user picks Solid; cannot turn on where unavailable.
pub(crate) fn set_mica(on: bool) {
    let on = on && mica_available();
    if MICA.swap(on, Ordering::Relaxed) != on {
        LOOK.fetch_add(1, Ordering::Relaxed);
    }
}

/// Under a color scheme other than Arke's the window is solid: the material would shift its colors.
pub(crate) fn mica() -> bool {
    MICA.load(Ordering::Relaxed) && !scheme_active()
}

// --- Background tint ---

/// Frame (sidebar, top bar) tint: light theme ground, dark theme ground (0xRRGGBB).
static TINT: [AtomicU32; 2] = [AtomicU32::new(NO_ACCENT), AtomicU32::new(NO_ACCENT)];
/// Paper gets a lighter tint: light and dark surface, plus the translucent paper base under Mica (light, dark).
static PAPER_TINT: [AtomicU32; 4] = [
    AtomicU32::new(NO_ACCENT),
    AtomicU32::new(NO_ACCENT),
    AtomicU32::new(NO_ACCENT),
    AtomicU32::new(NO_ACCENT),
];

/// Max tint chroma (OKLCH): visible without competing with content.
const TINT_CHROMA: f32 = 0.035;
/// Paper gets half the tint: same hue as the frame, without skewing file icon and thumbnail colors.
const PAPER_TINT_CHROMA: f32 = 0.016;
/// Base color of the translucent paper under Mica in the light theme (dark: [`DarkShade`]).
const MICA_PAPER_LIGHT: u32 = 0x00ff_ffff;

/// Tints the frame with the hue of `color` (`None` is neutral gray). Returns whether it changed.
pub(crate) fn set_tint(color: Option<u32>) -> bool {
    let values = match color {
        None => [NO_ACCENT; 2],
        Some(rgb) => {
            let color = hex(rgb & 0x00ff_ffff);
            [
                pack(tint_for(color, light_palette())),
                pack(tint_for(color, dark_palette())),
            ]
        }
    };
    let paper = match color {
        None => [NO_ACCENT; 4],
        Some(rgb) => {
            let color = hex(rgb & 0x00ff_ffff);
            let like = |base: Rgba| pack(tint_like(color, base, PAPER_TINT_CHROMA));
            [
                like(light_palette().surface),
                like(dark_palette().surface),
                like(hex(MICA_PAPER_LIGHT)),
                like(hex(dark_shade().mica_paper)),
            ]
        }
    };
    let mut changed = false;
    for (slot, value) in TINT.iter().zip(values) {
        changed |= slot.swap(value, Ordering::Relaxed) != value;
    }
    for (slot, value) in PAPER_TINT.iter().zip(paper) {
        changed |= slot.swap(value, Ordering::Relaxed) != value;
    }
    if changed {
        LOOK.fetch_add(1, Ordering::Relaxed);
    }
    changed
}

/// Paper tinted with `color` in the current theme, for the settings preview.
pub(crate) fn paper_preview(color: Option<u32>) -> Rgba {
    let surface = p().surface;
    color.map_or(surface, |rgb| {
        tint_like(hex(rgb & 0x00ff_ffff), surface, PAPER_TINT_CHROMA)
    })
}

/// Frame tinted with `color` in the current theme, for the settings preview (`None` is neutral gray).
pub(crate) fn tint_preview(color: Option<u32>) -> Rgba {
    let palette = p();
    color.map_or(palette.ground, |rgb| {
        tint_for(hex(rgb & 0x00ff_ffff), palette)
    })
}

/// A mini window drawn in the light or dark theme whatever the current one is, for the Theme
/// preview tiles in Settings. Follows the chosen accent and background tint.
pub(crate) struct ModePreview {
    pub(crate) frame: Rgba,
    pub(crate) paper: Rgba,
    /// Text lines and the selected row's label.
    pub(crate) ink: Rgba,
    /// Secondary lines and the sidebar.
    pub(crate) ink_faint: Rgba,
    pub(crate) accent: Rgba,
}

/// Colors for a theme tile: light, or dark in the near-black or `gray` shade. The stored tint and
/// accent are worked out for the shade in use, so the other dark tile shows its plain palette
/// with the accent.
pub(crate) fn mode_preview(dark: bool, gray: bool) -> ModePreview {
    let palette = match (scheme_palettes(), dark, gray) {
        (Some((light, _)), false, _) => light,
        (Some((_, dark)), true, _) => dark,
        (None, false, _) => &LIGHT,
        (None, true, false) => &DARK,
        (None, true, true) => &GRAY,
    };
    let slot = usize::from(dark);
    let in_use = !dark || gray == DARK_GRAY.load(Ordering::Relaxed);
    let stored = |value: u32| (value != NO_ACCENT).then(|| hex(value));
    let tinted = |value: u32| stored(value).filter(|_| in_use);
    ModePreview {
        frame: tinted(TINT[slot].load(Ordering::Relaxed)).unwrap_or(palette.ground),
        paper: tinted(PAPER_TINT[slot].load(Ordering::Relaxed)).unwrap_or(palette.surface),
        ink: alpha(palette.ink, palette.a_muted),
        ink_faint: alpha(palette.ink, palette.a_disabled),
        accent: stored(ACCENT[slot * 2].load(Ordering::Relaxed)).unwrap_or(palette.signal),
    }
}

/// Frame color: same lightness as the original ground (text contrast unchanged), with the hue and a little chroma of `color`.
fn tint_for(color: Rgba, palette: &Palette) -> Rgba {
    tint_like(color, palette.ground, TINT_CHROMA)
}

/// Lightness of `base`, hue of `color`, chroma capped at `max_chroma`.
fn tint_like(color: Rgba, base: Rgba, max_chroma: f32) -> Rgba {
    let (_, chroma, hue) = to_oklch(color);
    let (lightness, _, _) = to_oklch(base);
    in_gamut(lightness, chroma.min(max_chroma), hue)
}

/// Tinted paper (`which`: 0 is surface, 2 the Mica paper base), or `None` if untinted.
fn paper_tint(which: usize) -> Option<Rgba> {
    let value = PAPER_TINT[which + usize::from(is_dark())].load(Ordering::Relaxed);
    (value != NO_ACCENT).then(|| hex(value))
}

/// Window ground, tinted when a background tint is set.
fn ground() -> Rgba {
    let value = TINT[usize::from(is_dark())].load(Ordering::Relaxed);
    if value == NO_ACCENT {
        p().ground
    } else {
        hex(value)
    }
}

fn tinted() -> bool {
    TINT[usize::from(is_dark())].load(Ordering::Relaxed) != NO_ACCENT
}

/// Switches theme to follow the system light/dark mode. Windows must repaint afterwards.
pub(crate) fn set_dark(dark: bool) {
    if IS_DARK.swap(dark, Ordering::Relaxed) != dark {
        LOOK.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn is_dark() -> bool {
    IS_DARK.load(Ordering::Relaxed)
}

/// Picks the dark theme's shade: gray (Arke 0.4's) or near-black. Returns whether it changed;
/// set it before the accent and tint, which are worked out against the palette.
pub(crate) fn set_dark_gray(gray: bool) -> bool {
    let changed = DARK_GRAY.swap(gray, Ordering::Relaxed) != gray;
    if changed {
        LOOK.fetch_add(1, Ordering::Relaxed);
    }
    changed
}

fn dark_palette() -> &'static Palette {
    if let Some((_, dark)) = scheme_palettes() {
        return dark;
    }
    if DARK_GRAY.load(Ordering::Relaxed) {
        &GRAY
    } else {
        &DARK
    }
}

/// The schemes' dark palettes go with the near-black shade's selection strength.
fn dark_shade() -> &'static DarkShade {
    if DARK_GRAY.load(Ordering::Relaxed) && !scheme_active() {
        &GRAY_SHADE
    } else {
        &BLACK_SHADE
    }
}

fn p() -> &'static Palette {
    if is_dark() {
        dark_palette()
    } else {
        light_palette()
    }
}

const fn alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

/// Interpolates between two colors including alpha, for animation frames.
pub(crate) fn blend(from: Rgba, to: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0., 1.);
    Rgba {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

fn mix(base: Rgba, other: Rgba, t: f32) -> Rgba {
    Rgba {
        r: base.r + (other.r - base.r) * t,
        g: base.g + (other.g - base.g) * t,
        b: base.b + (other.b - base.b) * t,
        a: 1.,
    }
}

// --- Semantic: surfaces ---

/// Frame the sidebar and top bar are drawn on. Nearly transparent under Mica, with a slight scrim
/// so text stays readable on bright wallpapers.
pub(crate) fn frame() -> Rgba {
    let base = mix(ground(), signal(), p().frame_tint);
    if !mica() {
        return base;
    }
    // Use a heavier layer when tinted, otherwise the material washes out the color.
    alpha(
        base,
        if tinted() {
            0.78
        } else if is_dark() {
            dark_shade().frame_over_mica
        } else {
            0.35
        },
    )
}

/// The frame's color without Mica's transparency, for what is drawn over the content (the
/// collapsed sidebar opened on hover), which must hide what is under it.
pub(crate) fn frame_solid() -> Rgba {
    mix(ground(), signal(), p().frame_tint)
}

/// Paper (list, preview): a translucent layer over the material under Mica (like WinUI's Layer), solid surface otherwise.
pub(crate) fn paper() -> Rgba {
    if !mica() {
        return surface();
    }
    let base = paper_tint(2).unwrap_or_else(|| {
        hex(if is_dark() {
            dark_shade().mica_paper
        } else {
            MICA_PAPER_LIGHT
        })
    });
    alpha(base, if is_dark() { 0.45 } else { 0.7 })
}

/// Selected items in navigation-style lists (sidebar, recycle bin rows, settings pages): a
/// neutral wash strong enough to read at a glance on its own.
pub(crate) fn selection() -> Rgba {
    alpha(
        p().ink,
        if is_dark() {
            dark_shade().selection
        } else {
            0.10
        },
    )
}

/// Selected rows in the file list and keyboard-driven pickers: the accent wash while the list
/// has keyboard focus (like Files and File Explorer), a neutral one once focus moves elsewhere,
/// so the active pane stands out in split view.
pub(crate) fn list_selection(focused: bool) -> Rgba {
    if focused {
        signal_wash()
    } else {
        wash_strong()
    }
}

/// Settings cards: on the paper, slightly lighter (like Windows 11 Settings cards). Border uses `line()`.
/// The page a text, Markdown or document preview sits on in the preview pane: a card with a hairline
/// edge, so it reads as a sheet rather than a hole in the pane.
pub(crate) fn preview_sheet<E: gpui::Styled>(element: E) -> E {
    element
        .rounded(r_8())
        .border_1()
        .border_color(line())
        .bg(card())
}

pub(crate) fn card() -> Rgba {
    if is_dark() {
        alpha(hex(0xffffff), 0.045)
    } else {
        alpha(hex(0xffffff), 0.8)
    }
}
/// Paper: file list, preview.
pub(crate) fn surface() -> Rgba {
    paper_tint(0).unwrap_or_else(|| p().surface)
}
/// Overlays: menus, tooltips, dialogs.
pub(crate) fn overlay() -> Rgba {
    p().overlay
}
/// Dialog backdrop.
pub(crate) fn veil() -> Rgba {
    alpha(p().veil, 0.32)
}
/// Lighter backdrop for transient overlays (Ctrl+T): dims the window enough to focus the panel
/// without hiding where you are.
pub(crate) fn scrim() -> Rgba {
    alpha(p().veil, 0.20)
}
/// Quick Look backdrop: darker than the dialog veil, so the window recedes and the media in front
/// reads like a photo viewer.
pub(crate) fn scrim_strong() -> Rgba {
    alpha(p().veil, if is_dark() { 0.55 } else { 0.40 })
}
/// Quick Look's stage behind images and PDF pages: the frame color, a step below the card, so
/// media edges stay visible without a border.
pub(crate) fn stage() -> Rgba {
    p().ground
}
pub(crate) fn clear() -> Rgba {
    alpha(p().ink, 0.)
}

// --- Semantic: text ---

pub(crate) fn text() -> Rgba {
    p().ink
}
/// The dark theme's text color, whatever theme is showing (for icons made once, drawn only on dark).
pub(crate) fn dark_text() -> Rgba {
    dark_palette().ink
}
/// Secondary (>= 7:1): dates, types, sizes.
pub(crate) fn text_muted() -> Rgba {
    alpha(p().ink, lifted(p().a_muted, 1.))
}
/// Tertiary (>= 4.5:1): column headers, section labels, shortcut hints.
pub(crate) fn text_subtle() -> Rgba {
    alpha(p().ink, lifted(p().a_subtle, 1.))
}
/// Tertiary text on floating surfaces (Quick Look's details line and key hints): the dark
/// overlay is lighter than the paper, so the subtle ink is lifted a little to keep 4.5:1.
pub(crate) fn text_subtle_raised() -> Rgba {
    alpha(p().ink, lifted(subtle_raised(p()), 1.).min(1.))
}
const fn subtle_raised(p: &Palette) -> f32 {
    p.a_subtle + RAISED_LIFT
}
/// Extra ink for subtle text on overlays.
const RAISED_LIFT: f32 = 0.05;
pub(crate) fn text_disabled() -> Rgba {
    alpha(p().ink, lifted(p().a_disabled, 0.5))
}
pub(crate) fn placeholder() -> Hsla {
    Hsla::from(text_subtle())
}

// --- Semantic: lines and fills ---

pub(crate) fn line() -> Rgba {
    alpha(p().ink, p().a_line)
}
pub(crate) fn line_strong() -> Rgba {
    alpha(p().ink, p().a_line_strong)
}
/// Hover, input background.
pub(crate) fn wash() -> Rgba {
    alpha(p().ink, p().a_wash)
}
/// Pressed, active toggles, unfocused selection.
pub(crate) fn wash_strong() -> Rgba {
    alpha(p().ink, p().a_wash_strong)
}

// --- Semantic: signal ---

/// Accent (Arke orange by default): selection, focus, primary buttons, progress.
pub(crate) fn signal() -> Rgba {
    accent(0).unwrap_or_else(|| p().signal)
}
/// Selected row.
pub(crate) fn signal_wash() -> Rgba {
    let value = ACCENT_WASH[usize::from(is_dark())].load(Ordering::Relaxed);
    let strength = if value == NO_ACCENT {
        p().a_signal_wash
    } else {
        f32::from_bits(value)
    };
    alpha(signal(), strength)
}
/// Keyboard cursor and focus rings: the accent at [`RING_ALPHA`], or stronger where that would
/// fall below [`RING_CONTRAST`] on the paper or the frame (the light theme), so the ring is seen.
pub(crate) fn signal_line() -> Rgba {
    let signal = signal();
    let palette = p();
    let key = [signal, palette.surface, palette.ground].map(pack);
    RING.with(|cache| {
        let (cached, a) = cache.get();
        if cached == key {
            return alpha(signal, a);
        }
        let a = ring_alpha(signal, palette);
        cache.set((key, a));
        alpha(signal, a)
    })
}

thread_local! {
    /// The last ring strength worked out, by the colors it was worked out for.
    static RING: std::cell::Cell<([u32; 3], f32)> = const { std::cell::Cell::new(([u32::MAX; 3], RING_ALPHA)) };
}

/// Accent strength of focus rings where it already stands out.
const RING_ALPHA: f32 = 0.55;
/// Least contrast of a focus ring against what is next to it (WCAG 1.4.11, non-text contrast).
const RING_CONTRAST: f32 = 3.0;

/// The least accent strength, from [`RING_ALPHA`] up, whose ring reaches [`RING_CONTRAST`] on both
/// the paper and the frame.
fn ring_alpha(signal: Rgba, palette: &Palette) -> f32 {
    let mut a = RING_ALPHA;
    while a < 1.
        && [palette.surface, palette.ground]
            .iter()
            .any(|&bg| contrast(alpha(signal, a), bg) < RING_CONTRAST)
    {
        a = (a + 0.01).min(1.);
    }
    a
}

/// (Nexus) A status color (git state letters and the like) as drawn as small text: unchanged where it
/// already reads at 4.5:1 on the paper, the frame and a selected row; otherwise only its
/// lightness moves (toward the text color) until it does.
pub(crate) fn status_text(color: Rgba) -> Rgba {
    let palette = p();
    let selected = mix(palette.surface, signal(), signal_wash().a);
    legible_text(color, palette, selected)
}

fn legible_text(color: Rgba, palette: &Palette, selected: Rgba) -> Rgba {
    let reads = |c: Rgba| {
        [palette.surface, palette.ground, selected]
            .iter()
            .all(|&bg| contrast(c, bg) >= 4.5)
    };
    if reads(color) {
        return color;
    }
    let (mut l, c, h) = to_oklch(color);
    let step = if luminance(palette.surface) < 0.2 {
        0.005
    } else {
        -0.005
    };
    loop {
        l += step;
        let candidate = in_gamut(l, c, h);
        if reads(candidate) || !(0.02..=0.98).contains(&l) {
            return candidate;
        }
    }
}
/// Text selection.
pub(crate) fn text_selection() -> Rgba {
    alpha(signal(), 0.28)
}
/// Text on the signal color.
pub(crate) fn on_signal() -> Rgba {
    accent(1).unwrap_or_else(|| p().on_signal)
}
/// Only for destructive actions and errors, always paired with an icon.
pub(crate) fn danger() -> Rgba {
    p().danger
}
/// Error InfoBar fill; text on it stays `text()` (>= 10:1), only the icon uses `danger()`.
pub(crate) fn danger_surface() -> Rgba {
    p().danger_surface
}
/// Cloud file available on this device (status icon, always paired with an icon).
pub(crate) fn synced() -> Rgba {
    p().synced
}
// Folder compare badge for an item only one side has; always a text label, never color alone.
pub(crate) fn diff_unique() -> Rgba {
    p().diff_unique
}
/// Folder compare badge for an item that differs between the sides (newer, older, different).
pub(crate) fn diff_changed() -> Rgba {
    p().diff_changed
}
/// Fill behind a folder compare badge, from its text color.
pub(crate) const fn diff_wash(color: Rgba) -> Rgba {
    alpha(color, 0.12)
}
/// Cloud file waiting for or in the middle of a transfer (status icon, paired with its tooltip).
pub(crate) fn syncing() -> Rgba {
    text_muted()
}

// --- Shadows ---

fn hairline(color: Rgba) -> BoxShadow {
    BoxShadow {
        color: color.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.),
        inset: false,
    }
}

/// A 1 px ring just inside the element, over its background (but under its children).
fn inner_hairline(color: Rgba) -> BoxShadow {
    BoxShadow {
        inset: true,
        ..hairline(color)
    }
}

/// Dark theme: the 1 px near-black outline around raised surfaces. Gray-on-gray layers need a
/// crisp dark edge to separate (WinUI does the same); the light theme doesn't.
fn dark_outline() -> BoxShadow {
    hairline(alpha(hex(0x000000), 0.6))
}

/// Dark theme: the light inner edge of floating surfaces (ink at this opacity), so menus and
/// popovers read as lit from above instead of blending into the paper.
const FLOAT_EDGE: f32 = 0.14;

fn drop_shadow(color: Rgba, y: f32, blur: f32) -> BoxShadow {
    BoxShadow {
        color: color.into(),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    }
}

/// Light theme: the edge of a floating surface, a contact shadow all round (no offset, a small
/// sigma) in place of a drawn hairline (#403). The hairline was darker than the shadow right
/// beside it, so the edge read as a pen stroke; the contact shadow is darkest at the edge and
/// fades into the ambient shadow over two or three pixels, which still separates white from
/// white paper (Fluent's light shadows work the same way). Like every drop shadow it also fills
/// the area under the element, which only shows through translucent surfaces.
fn light_edge(opacity: f32, sigma: f32) -> BoxShadow {
    drop_shadow(alpha(p().veil, opacity), 0., sigma)
}

/// Cards: a single hairline border.
pub(crate) fn elev_1() -> Vec<BoxShadow> {
    vec![hairline(line())]
}
/// Raised paper (the list sheet, Home, Settings).
///
/// The first shadow is always the outer edge. In the
/// dark theme the paper gets a near-black outline plus a faint inner line, except under Mica:
/// drop shadows are painted as full rectangles under the element, and Mica paper is
/// translucent, so a dark outline there would darken the whole sheet.
pub(crate) fn elev_2() -> Vec<BoxShadow> {
    let drop = drop_shadow(
        alpha(p().veil, if is_dark() { 0.35 } else { 0.10 }),
        8.,
        24.,
    );
    if is_dark() && !mica() {
        vec![dark_outline(), drop, inner_hairline(line())]
    } else {
        vec![hairline(line()), drop]
    }
}
/// Tooltips: lighter than menus. No dark outline (on a small label it reads as a black ring), a
/// faint edge and a short, soft shadow, so the tip floats without weighing on what it explains.
/// The light theme's edge is the lightest of the floating ones (12%, sigma 1.5).
pub(crate) fn elev_tooltip() -> Vec<BoxShadow> {
    let drop = drop_shadow(alpha(p().veil, if is_dark() { 0.22 } else { 0.08 }), 2., 8.);
    if is_dark() {
        vec![inner_hairline(alpha(p().ink, 0.08)), drop]
    } else {
        vec![light_edge(0.12, 1.5), drop]
    }
}

/// Floating surfaces: toasts, popovers, drag previews, the tab ghost.
///
/// The same natural shape as [`elev_3`], one step lower: darkest at the edge and fading out
/// smoothly all round, a little heavier below, with no dark outline (#403). `blur_radius` is the
/// Gaussian's sigma. The dark theme has a contact shadow (1 px down, sigma 2) under an ambient one
/// (3 px down, sigma 6: half of `elev_3`'s, and lighter); the lit inner edge separates gray from
/// gray. The light theme has a [`light_edge`] (14%, sigma 1.5) under one close drop (8%, 2 px
/// down, sigma 5). The old drop (8 px down, sigma 24) left a long tail below the outline. Drop
/// shadows also fill the area under the element, which shows through the translucent slide card,
/// so the layers there add up to about the old drop's darkness in the dark theme (36%); the light
/// drop is a little lighter than before (was 10%) so the card darkens by only about 2% more.
pub(crate) fn elev_float() -> Vec<BoxShadow> {
    if is_dark() {
        vec![
            drop_shadow(alpha(p().veil, 0.22), 1., 2.),
            drop_shadow(alpha(p().veil, 0.18), 3., 6.),
            inner_hairline(alpha(p().ink, FLOAT_EDGE)),
        ]
    } else {
        vec![
            light_edge(0.14, 1.5),
            drop_shadow(alpha(p().veil, 0.08), 2., 5.),
        ]
    }
}
/// Menus (context menus, dropdowns): a tighter shadow than other floating surfaces, close to the
/// system's own menus (#275). The light theme's edge is a [`light_edge`] (16%, sigma 1.5), between
/// a tooltip's and a dialog's.
pub(crate) fn elev_menu() -> Vec<BoxShadow> {
    let drop = drop_shadow(
        alpha(p().veil, if is_dark() { 0.35 } else { 0.12 }),
        3.,
        10.,
    );
    if is_dark() {
        vec![
            dark_outline(),
            drop,
            inner_hairline(alpha(p().ink, FLOAT_EDGE)),
        ]
    } else {
        vec![light_edge(0.16, 1.5), drop]
    }
}
/// Dialogs, Ctrl+T, Quick Look and the flyouts (view, sort and search options, the operation
/// center).
///
/// Shaped like a real shadow: darkest right at the edge, fading out smoothly all round and only a
/// little heavier below (#403). GPUI's `blur_radius` is the Gaussian's sigma (a CSS blur of
/// twice that). The dark theme has a short contact shadow (1 px down, sigma 3) under an ambient
/// one (6 px down, sigma 12), and no dark outline: a black line darker than the shadow beside it
/// read as a pen stroke, and the old drop (24 px down, sigma 56) hung a gray smudge far below the
/// surface. The lit inner edge still separates gray from gray. The light theme has no hairline
/// either: a [`light_edge`] (16%, sigma 2, the widest of the floating ones) under one close drop
/// (16%, 3 px down, sigma 8), so it stays at two layers. Its edge pixel is now about 13% darker
/// than the paper at the sides and 11% at the top, fading by 3 to 4% a pixel, where the hairline
/// was 17% next to a 7% shadow.
pub(crate) fn elev_3() -> Vec<BoxShadow> {
    if is_dark() {
        vec![
            drop_shadow(alpha(p().veil, 0.35), 1., 3.),
            drop_shadow(alpha(p().veil, 0.40), 6., 12.),
            inner_hairline(alpha(p().ink, FLOAT_EDGE)),
        ]
    } else {
        vec![
            light_edge(0.16, 2.),
            drop_shadow(alpha(p().veil, 0.16), 3., 8.),
        ]
    }
}

// --- Segmented controls (view switcher, search scope) ---

/// The groove the segments sit in. It is recessed (darker than its background) so the selected
/// segment reads as a raised pill; the dark theme darkens instead of lightening, because the
/// thumb there is the overlay gray.
pub(crate) fn segment_track() -> Rgba {
    if is_dark() {
        alpha(hex(0x000000), 0.22)
    } else {
        alpha(p().ink, 0.06)
    }
}
/// The selected segment: white in the light theme, the overlay gray in the dark one.
pub(crate) fn segment_thumb() -> Rgba {
    p().overlay
}
/// The selected segment's lift: a hairline and a 1 px soft shadow.
pub(crate) fn elev_thumb() -> Vec<BoxShadow> {
    vec![
        hairline(line()),
        drop_shadow(alpha(p().veil, if is_dark() { 0.3 } else { 0.08 }), 1., 2.),
    ]
}

// --- File icons ---

/// Two-tone folder colors (same in both themes).
pub(crate) fn folder_colors() -> (Rgba, Rgba) {
    static C: OnceLock<(Rgba, Rgba)> = OnceLock::new();
    *C.get_or_init(|| (oklch(0.74, 0.14, 75.), oklch(0.85, 0.14, 87.)))
}

/// Large folder art (grid, preview), same in both themes: the back panel a little deeper than the
/// small icon's so the front flap stands off it, the paper peeking out between them, and the lit
/// top edge of the front flap.
pub(crate) fn folder_depth_colors() -> (Rgba, Rgba, Rgba) {
    static C: OnceLock<(Rgba, Rgba, Rgba)> = OnceLock::new();
    *C.get_or_init(|| {
        (
            oklch(0.72, 0.14, 72.),
            page_colors().0,
            oklch(0.92, 0.09, 92.),
        )
    })
}

/// Line and soft fill of a colored place icon (known folders, OneDrive, drives) in the sidebar
/// and on Home, or `None` for icons drawn in the text color. Same rule as the file types: this
/// theme's fixed lightness and chroma with one hue per place, so no place shouts; devices are a
/// muted steel. The fill is the line color, translucent, so it follows the surface under it.
pub(crate) fn place_tint(icon: Icon) -> Option<(Rgba, Rgba)> {
    place_tint_in(icon, p(), is_dark())
}

fn place_tint_in(icon: Icon, palette: &Palette, dark: bool) -> Option<(Rgba, Rgba)> {
    let (hue, chroma) = match icon {
        Icon::KfHome => (50., 1.),
        Icon::KfUser => (295., 1.),
        Icon::KfDesktop => (215., 1.),
        Icon::KfDownload => (145., 1.),
        Icon::KfDocuments => (260., 1.),
        Icon::KfPictures => (325., 1.),
        Icon::KfMusic => (180., 1.),
        Icon::KfVideos => (10., 1.),
        Icon::Cloud => (235., 1.),
        Icon::Drive | Icon::NetDrive | Icon::Terminal => (250., 0.4),
        _ => return None,
    };
    let line = in_gamut(palette.kind_l, palette.kind_c * chroma, hue);
    Some((line, alpha(line, if dark { 0.24 } else { 0.18 })))
}

/// Page fill and outline (same in both themes: white paper).
pub(crate) const fn page_colors() -> (Rgba, Rgba) {
    (hex(0xfdfdfd), hex(0xa3a8b0))
}

/// Paper for small icons (16 px in the list). The glyph is too small to read, so the page is tinted with the type color instead.
pub(crate) fn small_page_colors(glyph: Rgba) -> (Rgba, Rgba) {
    let (fill, line) = page_colors();
    (mix(fill, glyph, 0.22), mix(line, glyph, 0.45))
}

/// Neutral glyph on the file paper (text, apps, shortcuts, ...): the light theme's subtle text over
/// white, kept opaque so the small-icon paper tint mixed from it stays opaque too.
const PAPER_NEUTRAL: Rgba = hex(0x6f6f6f);

/// Glyph and color per file type. Hues are evenly spaced with fixed lightness and chroma so no type stands out.
/// Uncommon types and types with their own system icon use a neutral color.
///
/// The glyph sits on the paper, which is white in both themes ([`page_colors`]), so its colors
/// don't follow the theme: the dark theme's light text and lighter type colors would wash out on
/// white (a text file's lines disappeared entirely).
pub(crate) fn file_glyph(kind: FileKind) -> Option<(Icon, Rgba)> {
    let hue = |h: f32| oklch(LIGHT.kind_l, LIGHT.kind_c, h);
    let neutral = PAPER_NEUTRAL;
    Some(match kind {
        FileKind::Folder | FileKind::Other => return None,
        FileKind::Pdf => (Icon::FtPdf, hue(25.)),
        FileKind::Presentation => (Icon::FtSlides, hue(60.)),
        FileKind::Archive => (Icon::FtArchive, hue(90.)),
        FileKind::Spreadsheet => (Icon::FtSheet, hue(145.)),
        FileKind::Audio => (Icon::FtAudio, hue(190.)),
        FileKind::Document => (Icon::FtDoc, hue(250.)),
        FileKind::Code => (Icon::FtCode, hue(280.)),
        FileKind::Image => (Icon::FtImage, hue(315.)),
        FileKind::Video => (Icon::FtVideo, hue(355.)),
        FileKind::Text => (Icon::FtText, neutral),
        FileKind::Executable => (Icon::FtApp, neutral),
        FileKind::Shortcut => (Icon::FtShortcut, neutral),
        FileKind::Font => (Icon::FtFont, neutral),
        FileKind::DiskImage => (Icon::FtDisk, neutral),
    })
}

/// Code colors in the preview: same lightness and chroma as file types, different hues; comments use subtle text.
pub(crate) fn code_color(token: arke_core::highlight::Token) -> Rgba {
    use arke_core::highlight::Token;
    let hue = |h: f32| oklch(p().kind_l, p().kind_c, h);
    match token {
        Token::Keyword => hue(300.),
        Token::String => hue(145.),
        Token::Number => hue(60.),
        Token::Comment => text_subtle(),
    }
}

/// OKLCH to sRGB (`h` in degrees).
fn oklch(l: f32, c: f32, h: f32) -> Rgba {
    let lin = oklch_linear(l, c, h);
    let gamma = |x: f32| {
        let x = x.clamp(0., 1.);
        if x <= 0.003_130_8 {
            12.92 * x
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        }
    };
    Rgba {
        r: gamma(lin[0]),
        g: gamma(lin[1]),
        b: gamma(lin[2]),
        a: 1.,
    }
}

/// OKLCH to linear sRGB, unclamped; values outside 0-1 are out of the display gamut.
fn oklch_linear(l: f32, c: f32, h: f32) -> [f32; 3] {
    let (sin, cos) = h.to_radians().sin_cos();
    let (a, b) = (c * cos, c * sin);
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_.powi(3), m_.powi(3), s_.powi(3));
    [
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    ]
}

/// Displayable color at this lightness and hue with chroma at most `c`. Reduces chroma when out of gamut so the hue does not shift.
fn in_gamut(l: f32, c: f32, h: f32) -> Rgba {
    let mut chroma = c;
    for _ in 0..40 {
        let lin = oklch_linear(l, chroma, h);
        if lin.iter().all(|v| (-0.0005..=1.0005).contains(v)) {
            break;
        }
        chroma *= 0.92;
    }
    oklch(l, chroma, h)
}

/// sRGB to OKLCH (lightness, chroma, hue in degrees).
fn to_oklch(color: Rgba) -> (f32, f32, f32) {
    let lin = |v: f32| {
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(color.r), lin(color.g), lin(color.b));
    let l_ = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m_ = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s_ = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let l = 0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_;
    let a = 1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_;
    let b = 0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_;
    (l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Colored place icons read as graphics (3:1) on the sidebar and the paper in both themes,
    /// and no two places share a color.
    #[test]
    fn place_tints_read_in_both_themes() {
        let places = [
            Icon::KfHome,
            Icon::KfUser,
            Icon::KfDesktop,
            Icon::KfDownload,
            Icon::KfDocuments,
            Icon::KfPictures,
            Icon::KfMusic,
            Icon::KfVideos,
            Icon::Cloud,
            Icon::Drive,
        ];
        for (dark, p) in [(false, &LIGHT), (true, &DARK), (true, &GRAY)] {
            let lines = places.map(|icon| {
                let (line, _) = place_tint_in(icon, p, dark).expect("tinted");
                for bg in [p.surface, p.ground] {
                    assert!(
                        contrast(line, bg) >= 3.0,
                        "{icon:?} dark={dark}: {:.2}",
                        contrast(line, bg)
                    );
                }
                pack(line)
            });
            let mut unique = lines.to_vec();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(unique.len(), lines.len(), "dark={dark}");
        }
        assert!(place_tint_in(Icon::Copy, &LIGHT, false).is_none());
    }

    /// Every text role meets its contrast target in both themes on both backgrounds.
    #[test]
    fn text_roles_meet_contrast_targets() {
        // Read the palettes directly instead of the global mode and accent, which other tests change concurrently.
        let shades = [
            (false, &LIGHT, 0.10),
            (true, &DARK, BLACK_SHADE.selection),
            (true, &GRAY, GRAY_SHADE.selection),
        ];
        for (dark, p, selection) in shades {
            for bg in [p.surface, p.ground] {
                assert!(
                    contrast(alpha(p.ink, p.a_muted), bg) >= 7.0,
                    "muted dark={dark}"
                );
                assert!(
                    contrast(alpha(p.ink, p.a_subtle), bg) >= 4.5,
                    "subtle dark={dark}"
                );
                assert!(contrast(p.signal, bg) >= 4.5, "signal dark={dark}");
            }
            // Selected rows: far above AAA (7:1) even with the dark theme's softer text.
            assert!(contrast(p.ink, mix(p.surface, p.signal, p.a_signal_wash)) >= 9.5);
            // The neutral selection is deliberately strong (it has to show on gray paper), which
            // costs a little contrast in the dark theme: still far above AAA's 7:1.
            assert!(
                contrast(p.ink, mix(p.surface, p.ink, selection)) >= 8.5,
                "selection dark={dark}: {:.2}",
                contrast(p.ink, mix(p.surface, p.ink, selection))
            );
            assert!(contrast(p.ink, mix(p.surface, p.ink, p.a_wash_strong)) >= 9.5);
            // Folder compare badges: their text on their own wash over the paper.
            for color in [p.diff_unique, p.diff_changed] {
                let washed = mix(p.surface, color, 0.12);
                assert!(
                    contrast(color, washed) >= 4.5,
                    "compare badge dark={dark}: {:.2}",
                    contrast(color, washed)
                );
            }
            // Error InfoBar: body text stays ink, and the danger icon still reads on the fill.
            assert!(
                contrast(p.ink, p.danger_surface) >= 10.0,
                "infobar text dark={dark}"
            );
            assert!(
                contrast(p.danger, p.danger_surface) >= 3.0,
                "infobar icon dark={dark}"
            );
            // Quick Look's stage (the frame color) is darker than the card around it, and the
            // hints and counters drawn on the card read.
            assert!(
                luminance(p.ground) < luminance(p.overlay),
                "stage dark={dark}"
            );
            assert!(
                contrast(alpha(p.ink, subtle_raised(p)), p.overlay) >= 4.5,
                "subtle on card dark={dark}"
            );
            // Floating surfaces sit above the paper they cover.
            assert!(
                luminance(p.overlay) >= luminance(p.surface),
                "overlay dark={dark}"
            );
        }
    }

    /// Every color scheme meets the same text targets as Arke's palettes, in its light and dark
    /// palettes, on both backgrounds.
    #[test]
    fn color_schemes_meet_contrast_targets() {
        assert_eq!(
            SCHEMES.len(),
            SCHEME_PALETTES.len() + 2,
            "Arke, the presets, custom"
        );
        for (ix, &(light, dark)) in SCHEME_PALETTES.iter().enumerate() {
            let name = SCHEMES[ix + 1];
            for (is_dark, p, selection) in
                [(false, light, 0.10), (true, dark, BLACK_SHADE.selection)]
            {
                for bg in [p.surface, p.ground] {
                    assert!(
                        contrast(alpha(p.ink, p.a_muted), bg) >= 7.0,
                        "{name} muted dark={is_dark}"
                    );
                    assert!(
                        contrast(alpha(p.ink, p.a_subtle), bg) >= 4.5,
                        "{name} subtle dark={is_dark}"
                    );
                    assert!(
                        contrast(p.signal, bg) >= 4.5,
                        "{name} signal dark={is_dark}"
                    );
                    assert!(
                        contrast(p.danger, bg) >= 4.5,
                        "{name} danger dark={is_dark}"
                    );
                }
                assert!(
                    contrast(p.on_signal, p.signal) >= 4.5,
                    "{name} on signal dark={is_dark}"
                );
                assert!(
                    contrast(p.ink, mix(p.surface, p.signal, p.a_signal_wash)) >= 9.5,
                    "{name} wash"
                );
                assert!(
                    contrast(p.ink, mix(p.surface, p.ink, selection)) >= 8.5,
                    "{name} selection"
                );
                assert!(
                    contrast(p.ink, mix(p.surface, p.ink, p.a_wash_strong)) >= 9.5,
                    "{name} wash strong"
                );
                for color in [p.diff_unique, p.diff_changed] {
                    assert!(
                        contrast(color, mix(p.surface, color, 0.12)) >= 4.5,
                        "{name} badge"
                    );
                }
                assert!(
                    contrast(p.ink, p.danger_surface) >= 10.0,
                    "{name} infobar text"
                );
                assert!(
                    contrast(p.danger, p.danger_surface) >= 3.0,
                    "{name} infobar icon"
                );
                assert!(luminance(p.ground) < luminance(p.overlay), "{name} stage");
                assert!(
                    contrast(alpha(p.ink, subtle_raised(p)), p.overlay) >= 4.5,
                    "{name} raised"
                );
                assert!(
                    luminance(p.overlay) >= luminance(p.surface),
                    "{name} overlay"
                );
                assert_eq!(
                    luminance(p.surface) < 0.2,
                    is_dark,
                    "{name} reads as its theme"
                );
            }
        }
    }

    /// Custom colors: missing ones come from Arke's palette on the paper's side, the secondary text
    /// is worked out to its targets, and the same colors give the same palette (no rebuild).
    #[test]
    fn custom_colors_build_a_legible_palette() {
        let p = custom_from([
            None,
            Some(0x0f1a14),
            None,
            Some(0xd8f0e0),
            Some(0x3fbf7f),
            None,
        ]);
        assert!(luminance(p.surface) < 0.2, "dark paper reads as dark");
        assert_eq!(
            pack(p.ground),
            pack(DARK.ground),
            "missing frame from the dark palette"
        );
        assert_eq!(pack(p.signal), 0x3fbf7f, "the accent is used as given");
        for bg in [p.surface, p.ground] {
            assert!(contrast(alpha(p.ink, p.a_muted), bg) >= 7.0);
            assert!(contrast(alpha(p.ink, p.a_subtle), bg) >= 4.5);
        }
        assert!(contrast(p.on_signal, p.signal) >= 4.5);
        let light = custom_from([None; 6]);
        assert_eq!(
            pack(light.surface),
            pack(LIGHT.surface),
            "nothing given: Arke's light"
        );
        assert!(set_custom([Some(0x111111), None, None, None, None, None]));
        assert!(!set_custom([Some(0x111111), None, None, None, None, None]));
    }

    /// The text strength lifts secondary text toward full ink and leaves 0 as designed.
    #[test]
    fn text_strength_lifts_secondary_text() {
        set_text_strength(0);
        assert!((lifted(0.6, 1.) - 0.6).abs() < 1e-6, "0 is as designed");
        assert!(set_text_strength(50));
        assert!((lifted(0.6, 1.) - 0.8).abs() < 1e-6);
        assert!(
            (lifted(0.4, 0.5) - 0.55).abs() < 1e-6,
            "disabled text moves half as far"
        );
        set_text_strength(0);
    }

    /// Any accent stays legible in both themes, and text on its wash still reaches 10:1.
    #[test]
    fn any_accent_is_legible_in_both_themes() {
        let mut colors: Vec<u32> = ACCENT_PRESETS.iter().map(|&(_, c)| c).collect();
        colors.extend((0..36).map(|i| accent_from_hue(i as f32 * 10.)));
        // Extremes: black, white, pure colors, very light, very dark.
        colors.extend([
            0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0x00ffff, 0xff00ff,
            0xfff4c2, 0x10203a, 0x808080,
        ]);
        for rgb in colors {
            for palette in [&LIGHT, &DARK, &GRAY] {
                let (signal, on) = accent_for(hex(rgb), palette);
                for bg in [palette.surface, palette.ground] {
                    assert!(
                        contrast(signal, bg) >= ACCENT_CONTRAST,
                        "{rgb:06x} as signal color is too faint: {:.2}",
                        contrast(signal, bg)
                    );
                }
                assert!(
                    contrast(on, signal) >= 4.5,
                    "{rgb:06x} text on it is too faint: {:.2}",
                    contrast(on, signal)
                );
                let washed = mix(palette.surface, signal, wash_strength(signal, palette));
                assert!(
                    contrast(palette.ink, washed) >= 9.5,
                    "{rgb:06x} text on its wash is below 9.5:1: {:.2}",
                    contrast(palette.ink, washed)
                );
            }
        }
    }

    /// Focus rings and the keyboard cursor stand out from the paper and the frame (3:1, WCAG 1.4.11)
    /// with every palette, color scheme and accent, and keep Arke's strength where it already did.
    #[test]
    fn focus_rings_stand_out_everywhere() {
        let mut palettes: Vec<&Palette> = vec![&LIGHT, &DARK, &GRAY];
        palettes.extend(SCHEME_PALETTES.iter().flat_map(|&(l, d)| [l, d]));
        let mut accents: Vec<u32> = ACCENT_PRESETS.iter().map(|&(_, c)| c).collect();
        accents.extend((0..12).map(|i| accent_from_hue(i as f32 * 30.)));
        for palette in palettes {
            let mut signals = vec![palette.signal];
            signals.extend(accents.iter().map(|&c| accent_for(hex(c), palette).0));
            for signal in signals {
                let ring = alpha(signal, ring_alpha(signal, palette));
                for bg in [palette.surface, palette.ground] {
                    assert!(
                        contrast(ring, bg) >= RING_CONTRAST,
                        "ring {:06x}: {:.2}",
                        pack(signal),
                        contrast(ring, bg)
                    );
                }
            }
        }
        assert_eq!(
            ring_alpha(DARK.signal, &DARK),
            RING_ALPHA,
            "dark keeps Arke's ring"
        );
        assert!(
            ring_alpha(LIGHT.signal, &LIGHT) > RING_ALPHA,
            "light is lifted to be seen"
        );
    }

    /// Git state letters read as text (4.5:1) on the paper, the frame and a selected row in every
    /// palette and scheme; colors that already do are left as they are.
    #[test]
    fn status_letters_read_on_selected_rows() {
        let mut palettes: Vec<&Palette> = vec![&LIGHT, &DARK, &GRAY];
        palettes.extend(SCHEME_PALETTES.iter().flat_map(|&(l, d)| [l, d]));
        for palette in palettes {
            let selected = mix(palette.surface, palette.signal, palette.a_signal_wash);
            for color in [
                palette.danger,
                palette.synced,
                palette.diff_changed,
                palette.diff_unique,
            ] {
                let shown = legible_text(color, palette, selected);
                for bg in [palette.surface, palette.ground, selected] {
                    assert!(
                        contrast(shown, bg) >= 4.5,
                        "{:06x} on {:06x}: {:.2}",
                        pack(color),
                        pack(bg),
                        contrast(shown, bg)
                    );
                }
            }
        }
        let fine = DARK.synced;
        let selected = mix(DARK.surface, DARK.signal, DARK.a_signal_wash);
        assert_eq!(pack(legible_text(fine, &DARK, selected)), pack(fine));
    }

    /// Selected rows stand out from the paper the same with any preset accent as with Arke orange.
    #[test]
    fn accent_washes_stand_out_alike() {
        for palette in [&LIGHT, &DARK, &GRAY] {
            let arke = contrast(
                mix(palette.surface, palette.signal, palette.a_signal_wash),
                palette.surface,
            );
            for &(name, rgb) in &ACCENT_PRESETS {
                let (signal, _) = accent_for(hex(rgb), palette);
                let washed = mix(palette.surface, signal, wash_strength(signal, palette));
                let ratio = contrast(washed, palette.surface);
                assert!(
                    (ratio - arke).abs() < 0.01,
                    "{name}: {ratio:.3} vs {arke:.3}"
                );
            }
        }
    }

    /// Text and signal colors stay legible on tinted frames.
    #[test]
    fn tinted_frames_keep_text_legible() {
        let mut tints: Vec<u32> = ACCENT_PRESETS.iter().map(|&(_, c)| c).collect();
        tints.extend((0..36).map(|i| accent_from_hue(i as f32 * 10.)));
        tints.extend([0x000000, 0xffffff, 0xff0000, 0xffff00, 0x0000ff]);
        for rgb in tints {
            for palette in [&LIGHT, &DARK, &GRAY] {
                let bg = tint_for(hex(rgb), palette);
                let paper = tint_like(hex(rgb), palette.surface, PAPER_TINT_CHROMA);
                let ink = |a: f32| alpha(palette.ink, a);
                for under in [bg, paper] {
                    assert!(
                        contrast(ink(palette.a_muted), under) >= 7.0,
                        "{rgb:06x} muted {:.2}",
                        contrast(ink(palette.a_muted), under)
                    );
                    assert!(
                        contrast(ink(palette.a_subtle), under) >= 4.5,
                        "{rgb:06x} subtle {:.2}",
                        contrast(ink(palette.a_subtle), under)
                    );
                }
                // Default accent and every swatch, on the tinted frame.
                let accents = std::iter::once(palette.signal).chain(
                    ACCENT_PRESETS
                        .iter()
                        .map(|&(_, c)| accent_for(hex(c), palette).0),
                );
                for signal in accents {
                    assert!(
                        contrast(signal, bg) >= 4.3,
                        "{rgb:06x} signal color {:06x} on it: {:.2}",
                        pack(signal),
                        contrast(signal, bg)
                    );
                }
            }
        }
    }

    /// The UI font sets only the family; fallbacks are left to DirectWrite.
    #[test]
    fn ui_font_sets_the_family_only() {
        use gpui::Styled as _;
        let mut el = gpui::div().ui_font();
        let style = el.text_style();
        assert_eq!(style.font_family, Some(ui_font()));
        assert!(style.font_fallbacks.is_none());
        assert!(ui_font_at(FontWeight::NORMAL).fallbacks.is_none());
    }

    /// File type glyphs stay visible on their paper, small (tinted) and large, in either theme.
    /// The paper is white in both, so the glyph colors must not follow the theme.
    #[test]
    fn file_glyphs_read_on_their_paper_in_both_themes() {
        let kinds = [
            FileKind::Pdf,
            FileKind::Presentation,
            FileKind::Archive,
            FileKind::Spreadsheet,
            FileKind::Audio,
            FileKind::Document,
            FileKind::Code,
            FileKind::Image,
            FileKind::Video,
            FileKind::Text,
            FileKind::Executable,
            FileKind::Shortcut,
            FileKind::Font,
            FileKind::DiskImage,
        ];
        let glyphs = |dark: bool| {
            set_dark(dark);
            kinds.map(|k| file_glyph(k).map(|(_, color)| pack(color)))
        };
        // Dark first so the default light mode is restored for other tests.
        assert_eq!(glyphs(true), glyphs(false));
        for kind in kinds {
            let Some((_, color)) = file_glyph(kind) else {
                continue;
            };
            for paper in [page_colors().0, small_page_colors(color).0] {
                assert!(
                    contrast(color, paper) >= 2.5,
                    "{kind:?} glyph on paper: {:.2}",
                    contrast(color, paper)
                );
            }
        }
    }

    /// Colors that already pass are untouched; others only change lightness, never hue.
    #[test]
    fn accents_keep_their_hue() {
        // Windows blue is just under 4.5 in the light theme, so it only darkens slightly.
        let (light, on) = accent_for(hex(0x0078d4), &LIGHT);
        assert_eq!(pack(on), 0xffffff);
        let (_, _, hue) = to_oklch(hex(0x0078d4));
        let (_, _, h_light) = to_oklch(light);
        assert!((h_light - hue).abs() < 2., "{h_light} vs {hue}");
        // Dark theme: same hue, light enough to read on the dark paper.
        let (dark, _) = accent_for(hex(0x0078d4), &DARK);
        let (_, _, h_dark) = to_oklch(dark);
        assert!((h_dark - hue).abs() < 2., "{h_dark} vs {hue}");
        assert!(contrast(dark, DARK.surface) >= ACCENT_CONTRAST);
        // A dark enough color stays unchanged in the light theme.
        let (same, _) = accent_for(hex(0x8e4ec6), &LIGHT);
        assert_eq!(pack(same), 0x8e4ec6);
    }

    /// How much the shadows darken the paper `d` px outside an element's edge, `lift` px of the
    /// shadows' offset turned away from it (0 at the sides, the offset at the top), the way the
    /// shader does it: each layer is a Gaussian blurred rectangle (sigma `blur_radius`).
    fn shadow_darkness(shadows: &[BoxShadow], d: f32, top: bool) -> f32 {
        // The shader's erf approximation.
        let erf = |x: f32| {
            let a = x.abs();
            let t = (1. + (0.278_393 + (0.230_389 + 0.078_108 * a * a) * a) * a).powi(4);
            x.signum() * (1. - 1. / t)
        };
        let clear = shadows.iter().fold(1., |clear, s| {
            let lift = if top { f32::from(s.offset.y) } else { 0. };
            let sigma = f32::from(s.blur_radius);
            let cover = f32::midpoint(
                1.,
                erf(-(d + lift) / sigma * std::f32::consts::FRAC_1_SQRT_2),
            );
            clear * (1. - s.color.a * cover)
        });
        1. - clear
    }

    /// Light floating surfaces have no drawn line at the edge (#403): at most two layers, all of
    /// them blurred, so the edge pixel is less than twice as dark as the one beside it (the old
    /// hairline was more than twice). The edge still darkens the paper enough on every side to
    /// set white apart from white, and more for higher surfaces.
    #[test]
    fn light_floating_edges_are_shadows_not_lines() {
        set_dark(false);
        let levels = [
            ("dialog", elev_3()),
            ("menu", elev_menu()),
            ("float", elev_float()),
            ("tooltip", elev_tooltip()),
        ];
        let mut above = f32::MAX;
        for (name, shadows) in &levels {
            assert!(shadows.len() <= 2, "{name}: no more layers than before");
            for s in shadows {
                assert!(!s.inset && s.spread_radius == px(0.), "{name}: no ring");
                assert!(s.blur_radius >= px(1.), "{name}: every layer is soft");
            }
            for top in [false, true] {
                let edge = shadow_darkness(shadows, 0.5, top);
                let next = shadow_darkness(shadows, 1.5, top);
                assert!(
                    edge >= 0.065,
                    "{name} (top {top}): edge {edge:.3} separates"
                );
                assert!(
                    next * 2. > edge,
                    "{name} (top {top}): {edge:.3} then {next:.3}"
                );
            }
            let side = shadow_darkness(shadows, 0.5, false);
            assert!(
                side < above,
                "{name}: lighter than the level above ({side:.3})"
            );
            above = side;
        }
    }

    #[test]
    fn oklch_round_trips() {
        for rgb in [
            0xc2410c_u32,
            0xfb923c,
            0x0078d4,
            0x2e8b3a,
            0x808080,
            0xffffff,
        ] {
            let (l, c, h) = to_oklch(hex(rgb));
            assert_eq!(pack(oklch(l, c, h)), rgb, "{rgb:06x}");
        }
    }

    #[test]
    fn oklch_matches_reference() {
        // oklch(0.628 0.2577 29.23) is pure sRGB red.
        let red = oklch(0.627_955, 0.257_683, 29.233_885);
        assert!((red.r - 1.).abs() < 0.01 && red.g < 0.01 && red.b < 0.01);
    }
}
