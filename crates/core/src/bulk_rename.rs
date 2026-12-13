//! Bulk rename: pure name computation, validation and a swap-safe plan (no I/O).
//!
//! Ported for Nexus from rustyfiles' `rf-core/src/rename.rs` (MIT, Copyright (c) 2026 Özer Güzel
//! (gelenmedya); see THIRD_PARTY_NOTICES.md). Changes from the original:
//! - A name that collides with a sibling outside the batch, or with another item of the batch, is
//!   numbered (`name_2.ext`, `name_3.ext`, ...) instead of being refused (Nexus rule 1: never
//!   overwrite, and still let the batch go ahead). [`Planned::numbered`] says which ones.
//! - Dates come in as text from the caller (local time is the app's business), so this file has
//!   no clock and no time zone.
//! - Case changes use Rust's Unicode case mapping instead of rustyfiles' Turkish-aware helpers.
//! - Errors are i18n keys ([`RenameError::key`]) instead of Turkish messages.
//!
//! [`compute`] maps every item to its new name or a [`RenameError`]; nothing touches the disk, so
//! the dialog can show the result as a dry run (rule 2). [`plan`] orders the renames so swaps and
//! chains (a→b, b→a) go through temporary names (rule 3).

use std::collections::HashSet;

use regex::RegexBuilder;

/// One item of the batch, as the dialog sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameItem {
    /// Current name.
    pub name: String,
    /// A folder (no extension).
    pub is_dir: bool,
    /// Modified date as `YYYY-MM-DD` in local time (for `{date}`); empty when unknown.
    pub modified: String,
    /// Created date as `YYYY-MM-DD` in local time (for `{created}`); empty when unknown.
    pub created: String,
}

impl RenameItem {
    /// An item without dates.
    pub fn new(name: impl Into<String>, is_dir: bool) -> Self {
        Self {
            name: name.into(),
            is_dir,
            modified: String::new(),
            created: String::new(),
        }
    }

    /// The item with its dates (`YYYY-MM-DD`).
    #[must_use]
    pub fn with_dates(mut self, modified: impl Into<String>, created: impl Into<String>) -> Self {
        self.modified = modified.into();
        self.created = created.into();
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Case change.
pub enum CaseKind {
    /// all lowercase
    Lower,
    /// ALL UPPERCASE
    Upper,
    /// Every Word Capitalized
    Title,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// What the batch does to each name.
pub enum Mode {
    /// Replace every match of `find` (plain text, or a regular expression with `$1` groups).
    FindReplace {
        /// Text or regular expression to find.
        find: String,
        /// Replacement.
        replace: String,
        /// Ignore case when finding.
        case_insensitive: bool,
        /// `find` is a regular expression.
        regex: bool,
    },
    /// `{n}` / `{n:03}` counter, `{name}` stem, `{ext}` (no dot), `{date}` modified,
    /// `{created}` created, `{today}`.
    Pattern {
        /// The template.
        pattern: String,
        /// First counter value.
        start: i64,
        /// Counter step (may be negative).
        step: i64,
    },
    /// Change the case.
    Case(CaseKind),
    /// Add text before and after.
    PrefixSuffix {
        /// Text before the name.
        prefix: String,
        /// Text after the name (before the extension).
        suffix: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// The whole batch setting.
pub struct RenameSpec {
    /// What to do.
    pub mode: Mode,
    /// Apply the mode to the whole name (extension included) instead of the stem only.
    pub include_ext: bool,
    /// Names of the sibling entries that are NOT part of the batch (compared case-insensitively).
    pub existing: Vec<String>,
    /// Today as `YYYY-MM-DD` in local time (for `{today}`).
    pub today: String,
}

impl RenameSpec {
    /// A spec with the stem only, no siblings and no date.
    pub const fn new(mode: Mode) -> Self {
        Self {
            mode,
            include_ext: false,
            existing: Vec::new(),
            today: String::new(),
        }
    }
}

/// Why an item can't get its new name. The item keeps its old name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameError {
    /// Nothing left of the name.
    Empty,
    /// `< > : " / \ | ? *` or a control character.
    InvalidChars,
    /// Ends with a dot or a space.
    TrailingDotSpace,
    /// A reserved device name (CON, NUL, COM1, ...).
    Reserved,
    /// Over 255 characters.
    TooLong,
    /// The Find/Replace regular expression doesn't compile (the parser's last message line).
    BadRegex(String),
}

impl RenameError {
    /// Translation key of the reason shown in the preview.
    pub const fn key(&self) -> &'static str {
        match self {
            Self::Empty => "bulk_rename.err_empty",
            Self::InvalidChars => "bulk_rename.err_chars",
            Self::TrailingDotSpace => "bulk_rename.err_trailing",
            Self::Reserved => "bulk_rename.err_reserved",
            Self::TooLong => "bulk_rename.err_too_long",
            Self::BadRegex(_) => "bulk_rename.err_regex",
        }
    }
}

/// The new name of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// The new name.
    pub name: String,
    /// A number was added (`_2`, `_3`, ...) because the name was taken.
    pub numbered: bool,
}

/// (stem, ext-with-dot). A leading dot alone (".gitignore") is not an extension.
pub fn split_ext(name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir {
        return (name, "");
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// `name_2.ext` for `k == 2`. Folders get the number at the end of the whole name.
pub fn numbered_name(name: &str, is_dir: bool, k: u32) -> String {
    let (stem, ext) = split_ext(name, is_dir);
    format!("{stem}_{k}{ext}")
}

/// Capitalizes the first letter of every word and lowercases the rest. A word starts after
/// anything that is not a letter or digit ("foo_bar-baz" is "Foo_Bar-Baz").
fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if start {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            start = false;
        } else {
            out.push(c);
            start = true;
        }
    }
    out
}

/// Expands `{token}` placeholders in `pattern`: `lookup` gives the text for a token, or `None`
/// to keep `{token}` as it is (a typo then shows in the result instead of vanishing). A brace
/// that is never closed is kept too.
pub fn expand_template(pattern: &str, mut lookup: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let tok = &after[..close];
        if let Some(text) = lookup(tok) {
            out.push_str(&text);
        } else {
            out.push('{');
            out.push_str(tok);
            out.push('}');
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

fn expand_pattern(
    pattern: &str,
    n: i64,
    stem: &str,
    ext: &str,
    item: &RenameItem,
    today: &str,
) -> String {
    expand_template(pattern, |tok| match tok {
        "name" => Some(stem.to_string()),
        "ext" => Some(ext.trim_start_matches('.').to_string()),
        "date" => Some(item.modified.clone()),
        "created" => Some(item.created.clone()),
        "today" => Some(today.to_string()),
        "n" => Some(n.to_string()),
        t if t.starts_with("n:") => t[2..]
            .parse::<usize>()
            .ok()
            .map(|w| format!("{n:0w$}", w = w.min(32))),
        _ => None,
    })
}

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Checks one file name against the Windows rules.
pub fn validate(name: &str) -> Result<(), RenameError> {
    if name.trim().is_empty() {
        return Err(RenameError::Empty);
    }
    if name.chars().any(|c| {
        matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32
    }) {
        return Err(RenameError::InvalidChars);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(RenameError::TrailingDotSpace);
    }
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    if RESERVED.contains(&base.as_str()) {
        return Err(RenameError::Reserved);
    }
    if name.chars().count() > 255 {
        return Err(RenameError::TooLong);
    }
    Ok(())
}

/// The Find/Replace pattern, built once for the whole batch.
fn find_regex(spec: &RenameSpec) -> Option<Result<regex::Regex, RenameError>> {
    let Mode::FindReplace {
        find,
        case_insensitive,
        regex,
        ..
    } = &spec.mode
    else {
        return None;
    };
    if find.is_empty() {
        return None;
    }
    let pat = if *regex {
        find.clone()
    } else {
        regex::escape(find)
    };
    Some(
        RegexBuilder::new(&pat)
            .case_insensitive(*case_insensitive)
            .build()
            .map_err(|e| {
                RenameError::BadRegex(
                    e.to_string()
                        .lines()
                        .last()
                        .unwrap_or("")
                        .trim()
                        .to_string(),
                )
            }),
    )
}

fn transform(
    item: &RenameItem,
    idx: usize,
    spec: &RenameSpec,
    re: Option<&Result<regex::Regex, RenameError>>,
) -> Result<String, RenameError> {
    let (stem, ext) = split_ext(&item.name, item.is_dir);
    let (target, tail): (&str, &str) = if spec.include_ext {
        (&item.name, "")
    } else {
        (stem, ext)
    };
    let body = match &spec.mode {
        Mode::FindReplace { replace, regex, .. } => {
            if let Some(re) = re {
                let re = re.as_ref().map_err(Clone::clone)?;
                if *regex {
                    re.replace_all(target, replace.as_str()).into_owned()
                } else {
                    re.replace_all(target, regex::NoExpand(replace.as_str()))
                        .into_owned()
                }
            } else {
                target.to_string()
            }
        }
        Mode::Pattern {
            pattern,
            start,
            step,
        } => {
            let n =
                start.saturating_add(step.saturating_mul(i64::try_from(idx).unwrap_or(i64::MAX)));
            let name_tok = if spec.include_ext {
                item.name.as_str()
            } else {
                stem
            };
            expand_pattern(pattern, n, name_tok, ext, item, &spec.today)
        }
        Mode::Case(k) => {
            // An included extension is cased plainly (ASCII), never by language rules.
            let (words, ext_part) = if spec.include_ext {
                split_ext(target, item.is_dir)
            } else {
                (target, "")
            };
            let words = match k {
                CaseKind::Lower => words.to_lowercase(),
                CaseKind::Upper => words.to_uppercase(),
                CaseKind::Title => title_case(words),
            };
            let ext_part = match k {
                CaseKind::Upper => ext_part.to_ascii_uppercase(),
                _ => ext_part.to_ascii_lowercase(),
            };
            format!("{words}{ext_part}")
        }
        Mode::PrefixSuffix { prefix, suffix } => format!("{prefix}{target}{suffix}"),
    };
    Ok(format!("{body}{tail}"))
}

/// Computes the new names. The result has the same length and order as `items`; an unchanged
/// name is `Ok` with the old name.
///
/// Names stay unique (case-insensitively) within the folder: a new name that is already taken
/// (by a sibling outside the batch, by a batch item that keeps its name, or by an earlier item of
/// the batch) gets the first free number. A batch item's *old* name doesn't count as taken when
/// that item is renamed too, so swaps and chains are allowed ([`plan`] orders them).
pub fn compute(items: &[RenameItem], spec: &RenameSpec) -> Vec<Result<Planned, RenameError>> {
    let re = find_regex(spec);
    let raw: Vec<Result<String, RenameError>> = items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let n = transform(it, i, spec, re.as_ref())?;
            validate(&n)?;
            Ok(n)
        })
        .collect();

    // Names that are taken whatever happens: siblings outside the batch, and batch items that
    // keep their name (unchanged, or refused).
    let mut taken: HashSet<String> = spec.existing.iter().map(|s| s.to_lowercase()).collect();
    for (it, r) in items.iter().zip(&raw) {
        match r {
            Ok(n) if n != &it.name => {}
            _ => {
                taken.insert(it.name.to_lowercase());
            }
        }
    }

    items
        .iter()
        .zip(raw)
        .map(|(it, r)| {
            let name = r?;
            if name == it.name {
                return Ok(Planned {
                    name,
                    numbered: false,
                });
            }
            if taken.insert(name.to_lowercase()) {
                return Ok(Planned {
                    name,
                    numbered: false,
                });
            }
            let mut k = 2u32;
            loop {
                let candidate = numbered_name(&name, it.is_dir, k);
                validate(&candidate)?;
                if taken.insert(candidate.to_lowercase()) {
                    return Ok(Planned {
                        name: candidate,
                        numbered: true,
                    });
                }
                k += 1;
            }
        })
        .collect()
}

/// The name each item would get before it is checked, in the order of `items` (`None` where it
/// can't be made at all, e.g. a bad regular expression). The dialog shows it beside a refused name,
/// so what is wrong with it can be seen.
pub fn attempted(items: &[RenameItem], spec: &RenameSpec) -> Vec<Option<String>> {
    let re = find_regex(spec);
    items
        .iter()
        .enumerate()
        .map(|(i, it)| transform(it, i, spec, re.as_ref()).ok())
        .collect()
}

/// One rename inside a single folder (names only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Current name.
    pub from: String,
    /// Name after this step.
    pub to: String,
}

/// Turns `(old, new)` pairs into an ordered, swap-safe list of renames. Every pair whose target
/// is another batch member's current name goes through a temporary name (`tmp(i)`, which must
/// not exist in the folder): first all moves-out, then the plain moves, then all moves-in.
/// Unchanged pairs are skipped; case-only renames go direct.
pub fn plan(pairs: &[(String, String)], tmp: impl Fn(usize) -> String) -> Vec<Step> {
    let changed: Vec<(usize, &(String, String))> = pairs
        .iter()
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .collect();
    let olds: HashSet<String> = changed.iter().map(|(_, (a, _))| a.to_lowercase()).collect();
    let (mut out, mut direct, mut back) = (Vec::new(), Vec::new(), Vec::new());
    for (i, (old, new)) in changed {
        let case_only = old.to_lowercase() == new.to_lowercase();
        if !case_only && olds.contains(&new.to_lowercase()) {
            let t = tmp(i);
            out.push(Step {
                from: old.clone(),
                to: t.clone(),
            });
            back.push(Step {
                from: t,
                to: new.clone(),
            });
        } else {
            direct.push(Step {
                from: old.clone(),
                to: new.clone(),
            });
        }
    }
    out.extend(direct);
    out.extend(back);
    out
}

/// A typed or pasted name with characters Windows refuses, made into one it accepts the way a
/// person would have written it: a colon becomes " - ", a slash, backslash or bar becomes "-", a
/// double quote becomes a single one, `* ? < >` and control characters go, runs of spaces become
/// one, and trailing spaces and dots go. A good name comes back as it is.
pub fn tidy_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 8);
    for c in name.chars() {
        match c {
            ':' => out.push_str(if out.ends_with(' ') { "- " } else { " - " }),
            '/' | '\\' | '|' => out.push('-'),
            '"' => out.push('\''),
            '*' | '?' | '<' | '>' => {}
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    let mut single = String::with_capacity(out.len());
    for c in out.chars() {
        if !(c == ' ' && single.ends_with(' ')) {
            single.push(c);
        }
    }
    single.trim_start().trim_end_matches([' ', '.']).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: &[&str]) -> Vec<RenameItem> {
        n.iter().map(|s| RenameItem::new(*s, false)).collect()
    }
    fn names(v: Vec<Result<Planned, RenameError>>) -> Vec<String> {
        v.into_iter().map(|r| r.unwrap().name).collect()
    }
    fn pat(p: &str, start: i64, step: i64) -> RenameSpec {
        RenameSpec::new(Mode::Pattern {
            pattern: p.into(),
            start,
            step,
        })
    }
    fn fr(f: &str, r: &str, ci: bool, regex: bool) -> RenameSpec {
        RenameSpec::new(Mode::FindReplace {
            find: f.into(),
            replace: r.into(),
            case_insensitive: ci,
            regex,
        })
    }
    fn st(a: &str, b: &str) -> Step {
        Step {
            from: a.into(),
            to: b.into(),
        }
    }

    #[test]
    fn a_name_with_characters_windows_refuses_is_tidied_as_written() {
        assert_eq!(
            tidy_name("Report: draft 2026?.txt"),
            "Report - draft 2026.txt"
        );
        assert_eq!(tidy_name("Notes: Q4 \"final\""), "Notes - Q4 'final'");
        assert_eq!(
            tidy_name("Episode 1 : The Beginning"),
            "Episode 1 - The Beginning"
        );
        assert_eq!(tidy_name("AC/DC 1\\2 | live"), "AC-DC 1-2 - live");
        assert_eq!(tidy_name("what? <why>*"), "what why");
        assert_eq!(tidy_name("trailing dots..  "), "trailing dots");
        assert_eq!(tidy_name("a\tb"), "ab");
        assert_eq!(
            tidy_name("報告書：2026.txt"),
            "報告書：2026.txt",
            "full-width colon is allowed"
        );
        assert_eq!(tidy_name("???"), "");
    }

    #[test]
    fn counter_padding_and_step() {
        let r = names(compute(
            &items(&["a.jpg", "b.jpg", "c.png"]),
            &pat("旅行_{n:03}", 1, 1),
        ));
        assert_eq!(r, ["旅行_001.jpg", "旅行_002.jpg", "旅行_003.png"]);
        let r = names(compute(
            &items(&["a.txt", "b.txt"]),
            &pat("{n:02}-{name}", 10, 5),
        ));
        assert_eq!(r, ["10-a.txt", "15-b.txt"]);
        let r = names(compute(&items(&["x.txt", "y.txt"]), &pat("f{n}", 99, 1)));
        assert_eq!(r, ["f99.txt", "f100.txt"]);
    }

    #[test]
    fn pattern_ext_dates_and_unknown_tokens() {
        assert_eq!(
            names(compute(&items(&["a.b"]), &pat("{ext}{foo}", 1, 1))),
            ["b{foo}.b"]
        );
        let mut s = pat("{name}.{ext}", 1, 1);
        s.include_ext = true;
        assert_eq!(names(compute(&items(&["a.b"]), &s)), ["a.b.b"]);
        let it = vec![RenameItem::new("a.txt", false).with_dates("2023-11-14", "2020-09-13")];
        let mut s = pat("{date}_{created}_{today}", 1, 1);
        s.today = "2026-12-06".into();
        assert_eq!(
            names(compute(&it, &s)),
            ["2023-11-14_2020-09-13_2026-12-06.txt"]
        );
    }

    #[test]
    fn find_replace_plain_and_case() {
        assert_eq!(
            names(compute(
                &items(&["IMG_1.jpg", "img_2.jpg"]),
                &fr("img", "写真", true, false)
            )),
            ["写真_1.jpg", "写真_2.jpg"]
        );
        assert_eq!(
            names(compute(
                &items(&["IMG_1.jpg", "img_2.jpg"]),
                &fr("img", "写真", false, false)
            )),
            ["IMG_1.jpg", "写真_2.jpg"]
        );
        assert_eq!(
            names(compute(&items(&["a.txt"]), &fr("a", "$1", false, false))),
            ["$1.txt"]
        );
        assert_eq!(
            names(compute(
                &items(&["txt.txt"]),
                &fr("txt", "doc", false, false)
            )),
            ["doc.txt"]
        );
        let mut s = fr("txt", "md", false, false);
        s.include_ext = true;
        assert_eq!(names(compute(&items(&["txt.txt"]), &s)), ["md.md"]);
    }

    #[test]
    fn regex_groups_and_bad_regex() {
        let s = fr(r"(\d{4})-(\d{2})-(\d{2})", "$3.$2.$1", false, true);
        assert_eq!(
            names(compute(&items(&["報告 2024-03-15.pdf"]), &s)),
            ["報告 15.03.2024.pdf"]
        );
        assert!(matches!(
            compute(&items(&["a"]), &fr("(", "", false, true))[0],
            Err(RenameError::BadRegex(_))
        ));
    }

    #[test]
    fn case_modes() {
        let c = |k| RenameSpec::new(Mode::Case(k));
        assert_eq!(
            names(compute(&items(&["Hello World.TXT"]), &c(CaseKind::Upper))),
            ["HELLO WORLD.TXT"]
        );
        assert_eq!(
            names(compute(&items(&["Hello World.TXT"]), &c(CaseKind::Lower))),
            ["hello world.TXT"]
        );
        assert_eq!(
            names(compute(
                &items(&["hELLO wORLD-foo_bar.txt"]),
                &c(CaseKind::Title)
            )),
            ["Hello World-Foo_Bar.txt"]
        );
        let mut s = c(CaseKind::Lower);
        s.include_ext = true;
        assert_eq!(names(compute(&items(&["A.TXT"]), &s)), ["a.txt"]);
    }

    #[test]
    fn prefix_suffix() {
        let s = RenameSpec::new(Mode::PrefixSuffix {
            prefix: "新_".into(),
            suffix: "_v2".into(),
        });
        assert_eq!(
            names(compute(&items(&["a.txt", ".env"]), &s)),
            ["新_a_v2.txt", "新_.env_v2"]
        );
    }

    /// Rule 1: a taken name is numbered, never refused and never overwritten.
    #[test]
    fn taken_names_are_numbered() {
        // Same name for the whole batch: the first keeps it, the others are numbered.
        let r = compute(&items(&["a.txt", "b.txt", "c.txt"]), &pat("同じ", 1, 1));
        let r: Vec<Planned> = r.into_iter().map(Result::unwrap).collect();
        assert_eq!(
            r.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["同じ.txt", "同じ_2.txt", "同じ_3.txt"]
        );
        assert_eq!(
            r.iter().map(|p| p.numbered).collect::<Vec<_>>(),
            [false, true, true]
        );
        // A sibling outside the batch (any case) takes the name and the first number.
        let mut s = pat("keep", 1, 1);
        s.existing = vec!["KEEP".into(), "keep_2".into()];
        assert_eq!(
            compute(&items(&["a"]), &s)[0],
            Ok(Planned {
                name: "keep_3".into(),
                numbered: true
            })
        );
        // A batch item that keeps its name keeps it taken.
        let r = names(compute(
            &items(&["x.txt", "y.txt"]),
            &fr("y", "x", false, false),
        ));
        assert_eq!(r, ["x.txt", "x_2.txt"]);
        // Folders are numbered at the end of the whole name.
        let it = vec![RenameItem::new("a.b", true), RenameItem::new("c.d", true)];
        assert_eq!(names(compute(&it, &pat("v1.0", 1, 1))), ["v1.0", "v1.0_2"]);
    }

    /// Rule 4 of the spec (R4): an invalid name is reported with its reason and keeps its old name.
    #[test]
    fn invalid_names_are_refused_with_a_reason() {
        assert_eq!(
            compute(&items(&["a.txt"]), &pat("x:y", 1, 1))[0],
            Err(RenameError::InvalidChars)
        );
        assert_eq!(
            compute(&items(&["a"]), &pat("con", 1, 1))[0],
            Err(RenameError::Reserved)
        );
        assert_eq!(validate("NUL.txt"), Err(RenameError::Reserved));
        assert_eq!(validate("console"), Ok(()));
        assert_eq!(
            compute(&items(&["a"]), &pat("", 1, 1))[0],
            Err(RenameError::Empty)
        );
        assert_eq!(validate("a."), Err(RenameError::TrailingDotSpace));
        assert_eq!(validate(&"あ".repeat(256)), Err(RenameError::TooLong));
        assert_eq!(RenameError::Reserved.key(), "bulk_rename.err_reserved");
        // A refused item keeps its old name, so another item can't take that name.
        let r = compute(&items(&["a", "b"]), &fr("^(a|b)$", "con", false, true));
        assert_eq!(r[0], Err(RenameError::Reserved));
        assert_eq!(r[1], Err(RenameError::Reserved));
    }

    /// Rule 3: swaps and chains are allowed and planned through temporary names.
    #[test]
    fn swaps_and_chains_are_planned_safely() {
        let r = compute(&items(&["a", "b"]), &pat("{n}", 2, -1));
        assert_eq!(names(r), ["2", "1"]);
        let pairs = vec![
            ("a".to_string(), "b".to_string()),
            ("b".to_string(), "a".to_string()),
        ];
        assert_eq!(
            plan(&pairs, |i| format!("~tmp{i}")),
            vec![
                st("a", "~tmp0"),
                st("b", "~tmp1"),
                st("~tmp0", "b"),
                st("~tmp1", "a")
            ]
        );
        // Two items given the same name: the second is numbered.
        let r = compute(&items(&["a", "b"]), &fr("^(a|b)$", "x", false, true));
        assert_eq!(names(r), ["x", "x_2"]);
        let pairs = vec![
            ("a".to_string(), "b".to_string()),
            ("b".to_string(), "c".to_string()),
            ("x".into(), "y".into()),
            ("same".into(), "same".into()),
        ];
        let steps = plan(&pairs, |i| format!("~t{i}"));
        let mut fs: HashSet<String> = ["a", "b", "x", "same"]
            .iter()
            .map(ToString::to_string)
            .collect();
        for Step { from, to } in steps {
            assert!(fs.remove(&from), "missing {from}");
            assert!(fs.insert(to.clone()), "overwrite {to}");
        }
        let want: HashSet<String> = ["b", "c", "y", "same"]
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(fs, want);
        // Case only: direct, no temporary name.
        assert_eq!(
            plan(&[("a.txt".into(), "A.txt".into())], |i| format!("~t{i}")),
            vec![st("a.txt", "A.txt")]
        );
    }
}

#[cfg(test)]
mod attempted_tests {
    use super::*;

    #[test]
    fn a_refused_name_can_still_be_shown() {
        let items = [
            RenameItem::new("a.txt", false),
            RenameItem::new("b.txt", false),
        ];
        let spec = RenameSpec::new(Mode::FindReplace {
            find: "a".into(),
            replace: "x:y".into(),
            case_insensitive: true,
            regex: false,
        });
        assert_eq!(compute(&items, &spec)[0], Err(RenameError::InvalidChars));
        assert_eq!(
            attempted(&items, &spec),
            vec![Some("x:y.txt".to_string()), Some("b.txt".to_string())]
        );
        let bad = RenameSpec::new(Mode::FindReplace {
            find: "(".into(),
            replace: String::new(),
            case_insensitive: false,
            regex: true,
        });
        assert_eq!(attempted(&items, &bad), vec![None, None]);
    }
}
