//! `cargo xtask uia-scan`: starts a built Nexus with a throwaway profile and checks what UI
//! Automation sees of it, the way a screen reader or the keyboard does: controls without names,
//! buttons that cannot be invoked, focusable elements that are not in the tree, and a Tab walk that
//! must move focus and come back round (no keyboard trap). (Nexus: replaces upstream's
//! `tools/uia-scan.ps1`, which started `arke.exe`.)
//!
//! ```text
//! cargo xtask uia-scan [--page folder|home] [--tabs N] [--exe PATH] [--enforce]
//! cargo xtask uia-scan --check-desktop
//! ```
//!
//! It presses Tab in the window it starts, so leave the keyboard and mouse alone while it runs.
//! Nexus must not be running already (a second start hands over to the first). Results go to
//! `target\uia-scan\<page>\` (log.txt, findings.csv, Nexus's log) and, on GitHub Actions, to the
//! job summary.

use std::path::Path;

use anyhow::Result;

/// Options from the command line.
#[derive(Debug, PartialEq, Eq)]
struct Options {
    page: Page,
    tabs: u32,
    exe: Option<String>,
    enforce: bool,
    check_desktop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Folder,
    Home,
}

impl Page {
    const fn name(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Home => "home",
        }
    }
}

fn options(args: &[String]) -> Result<Options> {
    let mut o = Options {
        page: Page::Folder,
        tabs: 60,
        exe: None,
        enforce: false,
        check_desktop: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--page" => {
                o.page = match it.next().map(String::as_str) {
                    Some("folder") => Page::Folder,
                    Some("home") => Page::Home,
                    other => anyhow::bail!("--page takes folder or home, not {other:?}"),
                }
            }
            "--tabs" => {
                let n: u32 = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| anyhow::anyhow!("--tabs takes a number"))?;
                anyhow::ensure!((1..=500).contains(&n), "--tabs takes 1 to 500");
                o.tabs = n;
            }
            "--exe" => {
                o.exe = Some(
                    it.next()
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("--exe takes a path"))?,
                );
            }
            "--enforce" => o.enforce = true,
            "--check-desktop" => o.check_desktop = true,
            other => anyhow::bail!(
                "unknown option {other}; usage: cargo xtask uia-scan [--page folder|home] [--tabs N] [--exe PATH] [--enforce] | --check-desktop"
            ),
        }
    }
    Ok(o)
}

/// UI Automation control type names, by id (`UIA_*ControlTypeId`, 50000 on).
const CONTROL_TYPES: [&str; 41] = [
    "Button",
    "Calendar",
    "CheckBox",
    "ComboBox",
    "Edit",
    "Hyperlink",
    "Image",
    "ListItem",
    "List",
    "Menu",
    "MenuBar",
    "MenuItem",
    "ProgressBar",
    "RadioButton",
    "ScrollBar",
    "Slider",
    "Spinner",
    "StatusBar",
    "Tab",
    "TabItem",
    "Text",
    "ToolBar",
    "ToolTip",
    "Tree",
    "TreeItem",
    "Custom",
    "Group",
    "Thumb",
    "DataGrid",
    "DataItem",
    "Document",
    "SplitButton",
    "Window",
    "Pane",
    "Header",
    "HeaderItem",
    "Table",
    "TitleBar",
    "Separator",
    "SemanticZoom",
    "AppBar",
];

fn control_type_name(id: i32) -> String {
    usize::try_from(id - 50000)
        .ok()
        .and_then(|i| CONTROL_TYPES.get(i))
        .map_or_else(|| format!("Type{id}"), |name| (*name).to_owned())
}

/// Controls a user acts on: they need a name.
const NEED_NAME: [&str; 15] = [
    "Button",
    "CheckBox",
    "RadioButton",
    "ComboBox",
    "Edit",
    "Hyperlink",
    "ListItem",
    "MenuItem",
    "SplitButton",
    "TabItem",
    "TreeItem",
    "Slider",
    "Spinner",
    "DataItem",
    "Tab",
];

/// Controls that need a way to be pressed (Invoke, Toggle, ExpandCollapse or SelectionItem).
const NEED_INVOKE: [&str; 4] = ["Button", "SplitButton", "Hyperlink", "MenuItem"];

/// What was read of one element.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    key: String,
    pid: u32,
    kind: String,
    name: String,
    class: String,
    id: String,
}

impl Seen {
    fn label(&self) -> String {
        format!("{} '{}' [{}]", self.kind, self.name, self.class)
    }
}

fn label(f: Option<&Seen>) -> String {
    f.map_or_else(|| "(none)".to_owned(), Seen::label)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    rule: &'static str,
    kind: String,
    name: String,
    class: String,
    id: String,
    note: String,
}

/// What a tree element needs, from its kind and flags.
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the flags UI Automation reports for one element"
)]
fn element_findings(
    seen: &Seen,
    named: bool,
    focusable: bool,
    control: bool,
    enabled: bool,
    can_act: impl FnOnce() -> (bool, String),
) -> Vec<Finding> {
    let finding = |rule, note: String| Finding {
        rule,
        kind: seen.kind.clone(),
        name: seen.name.clone(),
        class: seen.class.clone(),
        id: seen.id.clone(),
        note,
    };
    let mut out = Vec::new();
    if NEED_NAME.contains(&seen.kind.as_str()) && !named {
        out.push(finding(
            "unnamed-control",
            "a control a user can act on has no Name".into(),
        ));
    } else if focusable && !named && seen.kind != "Window" {
        out.push(finding(
            "unnamed-focusable",
            "focusable, but has no Name".into(),
        ));
    }
    if focusable && !control {
        out.push(finding(
            "focusable-not-control",
            "focusable, but hidden from the control view of the tree".into(),
        ));
    }
    if NEED_INVOKE.contains(&seen.kind.as_str()) && enabled {
        let (ok, has) = can_act();
        if !ok {
            out.push(finding(
                "no-invoke",
                format!("no Invoke/Toggle/ExpandCollapse/SelectionItem pattern (has: {has})"),
            ));
        }
    }
    out
}

/// The Tab walk's verdict, from the focus after each press (`None`: nothing focused).
#[derive(Debug, Default, PartialEq, Eq)]
struct Walk {
    failures: Vec<String>,
    /// The press that brought focus back to where it started.
    cycle: Option<usize>,
    distinct: usize,
}

fn judge_walk(
    start: Option<&str>,
    focus: &[Option<&str>],
    left: Option<usize>,
    tabs: usize,
) -> Walk {
    let mut walk = Walk::default();
    let mut first = start.map(str::to_owned);
    let mut prev = start.map(str::to_owned);
    let (mut stuck, mut max_stuck, mut moves) = (0usize, 0usize, 0usize);
    let mut keys: Vec<&str> = Vec::new();
    for (i, f) in focus.iter().enumerate() {
        let n = i + 1;
        let Some(key) = f else {
            walk.failures
                .push(format!("Tab {n}: UI Automation reports no focused element"));
            stuck += 1;
            max_stuck = max_stuck.max(stuck);
            continue;
        };
        if !keys.contains(key) {
            keys.push(key);
        }
        if prev.as_deref() == Some(*key) {
            stuck += 1;
            max_stuck = max_stuck.max(stuck);
        } else {
            stuck = 0;
            moves += 1;
        }
        match &first {
            None => first = Some((*key).to_owned()),
            Some(first) if first == key && moves >= 2 => {
                walk.cycle = Some(n);
                break;
            }
            Some(_) => {}
        }
        prev = Some((*key).to_owned());
    }
    if let Some(n) = left {
        walk.failures.push(format!("Tab {n}: focus left Nexus"));
    }
    walk.distinct = keys.len();
    if focus.is_empty() {
        walk.failures
            .push("no Tab press was sent (the press loop did not run)".into());
    } else if moves < 2 || walk.distinct < 3 {
        walk.failures.push(format!(
            "focus did not move: {moves} moves, {} distinct elements in {} presses",
            walk.distinct,
            focus.len()
        ));
    }
    if max_stuck >= 3 {
        walk.failures.push(format!(
            "keyboard trap: focus stayed on one element (or on nothing) for {max_stuck} Tab presses in a row"
        ));
    }
    if walk.cycle.is_none() && walk.failures.is_empty() {
        walk.failures.push(format!(
            "focus never came back to the start element within {tabs} presses (no cycle)"
        ));
    }
    walk
}

/// The settings file of the throwaway profile: no update checks, no residency, no welcome page,
/// light theme, a fixed window.
fn profile_settings() -> serde_json::Value {
    serde_json::json!({
        "whats_new_auto": false,
        "keep_running": false,
        "autostart": false,
        "update_auto": false,
        "open_folders_in_arke": false,
        "welcome_seen": true,
        "theme": "light",
        "start_location": "home_page",
        "window": { "x": 60, "y": 60, "width": 1100, "height": 700, "maximized": false }
    })
}

/// The built exe to scan: `--exe`, else release, else debug.
fn default_exe(root: &Path) -> std::path::PathBuf {
    let release = root.join(r"target\release\nexus.exe");
    if release.is_file() {
        release
    } else {
        root.join(r"target\debug\nexus.exe")
    }
}

fn csv_cell(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn md_cell(s: &str) -> String {
    s.replace('|', "/").replace(['\r', '\n'], " ")
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let o = options(args)?;
    imp::run(root, &o)
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn run(_: &std::path::Path, _: &super::Options) -> anyhow::Result<()> {
        anyhow::bail!("uia-scan runs on Windows only")
    }
}

#[cfg(windows)]
mod imp {
    use std::collections::{BTreeMap, HashSet};
    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};

    use anyhow::{Context as _, Result, anyhow, bail};
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY,
    };
    use windows::Win32::System::Ole::SafeArrayDestroy;
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, TreeScope_Descendants,
        UIA_ExpandCollapsePatternId, UIA_InvokePatternId, UIA_PATTERN_ID,
        UIA_SelectionItemPatternId, UIA_TogglePatternId,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
        VIRTUAL_KEY, VK_MENU, VK_TAB,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetForegroundWindow, GetSystemMetrics, GetWindowRect,
        GetWindowThreadProcessId, IsWindowVisible, SM_CXSCREEN, SM_CYSCREEN, SW_MINIMIZE,
        SetForegroundWindow, SetProcessDPIAware, ShowWindow,
    };
    use windows::core::BOOL;

    use super::{
        Finding, Options, Page, Seen, csv_cell, default_exe, element_findings, judge_walk, label,
        md_cell, profile_settings,
    };

    /// Lines for log.txt, the console and the job summary.
    struct Report {
        dir: PathBuf,
        log: String,
        summary: String,
    }

    impl Report {
        fn say(&mut self, m: &str) {
            println!("{m}");
            let _ = writeln!(self.log, "{m}");
        }

        fn sum(&mut self, m: &str) {
            let _ = writeln!(self.summary, "{m}");
        }

        fn save(&self) {
            let _ = std::fs::write(self.dir.join("log.txt"), &self.log);
            if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") {
                use std::io::Write as _;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(path)
                {
                    let _ = f.write_all(self.summary.as_bytes());
                }
            }
        }
    }

    fn class_of(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        // SAFETY: hwnd comes from EnumWindows; buf is writable for its length.
        let len = unsafe { GetClassNameW(hwnd, &mut buf) };
        usize::try_from(len)
            .ok()
            .and_then(|n| buf.get(..n))
            .map_or_default(String::from_utf16_lossy)
    }

    /// Visible top-level windows: (handle, process, class, area).
    fn windows() -> Vec<(isize, u32, String, i64)> {
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
            // SAFETY: hwnd comes from EnumWindows.
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            // SAFETY: pid is a valid out pointer.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
            let mut r = RECT::default();
            // SAFETY: r is a valid out pointer.
            let _ = unsafe { GetWindowRect(hwnd, &raw mut r) };
            let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
            // SAFETY: lparam is the &mut Vec passed below, valid until EnumWindows returns.
            let found = unsafe { &mut *(lparam.0 as *mut Vec<(isize, u32, String, i64)>) };
            found.push((hwnd.0 as isize, pid, class_of(hwnd), area));
            BOOL(1)
        }
        let mut found: Vec<(isize, u32, String, i64)> = Vec::new();
        // SAFETY: the callback only uses the address of `found` while EnumWindows runs.
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM((&raw mut found) as isize));
        }
        found
    }

    /// The largest visible top-level window of `pid` that is not a console.
    fn window_of(pid: u32) -> Option<HWND> {
        windows()
            .into_iter()
            .filter(|(_, p, class, _)| *p == pid && class != "ConsoleWindowClass")
            .max_by_key(|w| w.3)
            .map(|w| HWND(w.0 as *mut _))
    }

    fn hide_consoles() -> usize {
        let consoles: Vec<_> = windows()
            .into_iter()
            .filter(|w| w.2 == "ConsoleWindowClass")
            .collect();
        for w in &consoles {
            // SAFETY: a window handle just listed; a closed one only makes this fail.
            let _ = unsafe { ShowWindow(HWND(w.0 as *mut _), SW_MINIMIZE) };
        }
        consoles.len()
    }

    fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS::default()
                    },
                    ..Default::default()
                },
            },
        }
    }

    fn press(vk: VIRTUAL_KEY) {
        let size = i32::try_from(std::mem::size_of::<INPUT>()).unwrap_or(i32::MAX);
        // SAFETY: fully initialised keyboard inputs.
        unsafe {
            let _ = SendInput(&[key(vk, false)], size);
            std::thread::sleep(Duration::from_millis(30));
            let _ = SendInput(&[key(vk, true)], size);
        }
    }

    /// SetForegroundWindow is refused unless the process just had input: a tap on Alt counts.
    fn front(hwnd: HWND) {
        press(VK_MENU);
        // SAFETY: a window handle of the started process.
        let _ = unsafe { SetForegroundWindow(hwnd) };
    }

    fn runtime_id(el: &IUIAutomationElement) -> Option<String> {
        // SAFETY: GetRuntimeId returns a SAFEARRAY of i32 that this function owns and destroys.
        unsafe {
            let array: *mut SAFEARRAY = el.GetRuntimeId().ok()?;
            if array.is_null() {
                return None;
            }
            let sa = &*array;
            let n = sa.rgsabound[0].cElements as usize;
            let data = std::slice::from_raw_parts(sa.pvData.cast::<i32>(), n);
            let key = data
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(".");
            let _ = SafeArrayDestroy(array);
            Some(key)
        }
    }

    fn seen(el: &IUIAutomationElement) -> Option<Seen> {
        // SAFETY: COM calls on a live element; a vanished element only makes them fail.
        unsafe {
            Some(Seen {
                key: runtime_id(el)?,
                pid: u32::try_from(el.CurrentProcessId().ok()?).unwrap_or_default(),
                kind: super::control_type_name(el.CurrentControlType().ok()?.0),
                name: el.CurrentName().map_or_default(|s| s.to_string()),
                class: el.CurrentClassName().map_or_default(|s| s.to_string()),
                id: el.CurrentAutomationId().map_or_default(|s| s.to_string()),
            })
        }
    }

    fn has_pattern(el: &IUIAutomationElement, id: UIA_PATTERN_ID) -> bool {
        // SAFETY: COM call on a live element.
        unsafe { el.GetCurrentPattern(id) }.is_ok()
    }

    fn all(uia: &IUIAutomation, root: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
        // SAFETY: COM calls on live objects.
        unsafe {
            let Ok(cond) = uia.CreateTrueCondition() else {
                return Vec::new();
            };
            let Ok(found) = root.FindAll(TreeScope_Descendants, &cond) else {
                return Vec::new();
            };
            let n = found.Length().unwrap_or(0);
            (0..n).filter_map(|i| found.GetElement(i).ok()).collect()
        }
    }

    fn focused(uia: &IUIAutomation) -> Option<Seen> {
        // SAFETY: COM call; nothing focused is an error.
        let el = unsafe { uia.GetFocusedElement() }.ok()?;
        seen(&el)
    }

    fn check_desktop(report: &mut Report) -> Result<()> {
        // SAFETY: plain metrics.
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        report.say(&format!("screen {w}x{h}"));
        if w <= 0 || h <= 0 {
            bail!("no interactive desktop: the screen reports {w}x{h}");
        }
        let mut notepad = Command::new("notepad.exe")
            .spawn()
            .context("start Notepad")?;
        let start = Instant::now();
        let mut shown = false;
        while start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(500));
            if window_of(notepad.id()).is_some() {
                shown = true;
                break;
            }
        }
        let _ = notepad.kill();
        if !shown {
            bail!("no interactive desktop: Notepad showed no window within 20 s");
        }
        report.say(&format!(
            "Desktop OK: a Notepad window opened on a {w}x{h} screen."
        ));
        Ok(())
    }

    fn start_nexus(root: &Path, o: &Options, report: &mut Report) -> Result<(Child, PathBuf)> {
        let temp = std::env::var_os("RUNNER_TEMP").map_or_else(std::env::temp_dir, PathBuf::from);
        let profile = temp.join(format!("nexus-uia-profile-{}", o.page.name()));
        let _ = std::fs::remove_dir_all(&profile);
        let settings_dir = profile.join(r"Roaming\NEXUS Explorer");
        std::fs::create_dir_all(&settings_dir)?;
        std::fs::create_dir_all(profile.join("Local"))?;
        std::fs::write(
            settings_dir.join("settings.json"),
            serde_json::to_string_pretty(&profile_settings())?,
        )?;
        // A folder with a few files and subfolders, for the folder page. Home starts without a path.
        let fixture = temp.join("nexus-uia-fixture");
        let _ = std::fs::remove_dir_all(&fixture);
        for d in ["alpha", "beta", "gamma"] {
            std::fs::create_dir_all(fixture.join(d))?;
        }
        for i in 1..=12 {
            std::fs::write(fixture.join(format!("file-{i}.txt")), format!("file {i}"))?;
        }
        let exe = o
            .exe
            .as_ref()
            .map_or_else(|| default_exe(root), PathBuf::from);
        anyhow::ensure!(exe.is_file(), "no built Nexus at {}", exe.display());
        report.say(&format!("starting {}", exe.display()));
        let mut cmd = Command::new(&exe);
        cmd.env("APPDATA", profile.join("Roaming"))
            .env("LOCALAPPDATA", profile.join("Local"))
            .env("ARKE_NO_FOLDER_HANDLER", "1")
            .env("ARKE_UNINSTALL_SANDBOX", "1")
            .env("ARKE_NO_TRAY", "1")
            .env_remove("NEXUS_RENDERER");
        if o.page == Page::Folder {
            cmd.arg(&fixture);
        }
        Ok((cmd.spawn().context("start Nexus")?, profile))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the scan's steps, in order, as in the script it replaces"
    )]
    pub(super) fn run(root: &Path, o: &Options) -> Result<()> {
        let page = if o.check_desktop {
            "desktop"
        } else {
            o.page.name()
        };
        let dir = root.join("target").join("uia-scan").join(page);
        std::fs::create_dir_all(&dir)?;
        let mut report = Report {
            dir: dir.clone(),
            log: String::new(),
            summary: String::new(),
        };
        // SAFETY: plain calls; DPI awareness makes window sizes real pixels.
        unsafe {
            let _ = SetProcessDPIAware();
        }
        if o.check_desktop {
            let result = check_desktop(&mut report);
            if let Err(e) = &result {
                report.sum(&format!(
                    "## UI Automation scan: no interactive desktop\n\n{e}\n"
                ));
            }
            report.save();
            return result;
        }

        // ---- 1. Start Nexus on a throwaway profile ----
        let (mut child, profile) = start_nexus(root, o, &mut report)?;
        let pid = child.id();
        let start = Instant::now();
        let mut window = None;
        while window.is_none() && start.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(500));
            window = window_of(pid);
        }
        let Some(window) = window else {
            let _ = child.kill();
            report.sum(&format!(
                "## UI Automation scan ({page}): Nexus showed no window within 60 s\n"
            ));
            report.save();
            bail!("Nexus started, but no window appeared within 60 s (is Nexus already running?)");
        };
        std::thread::sleep(Duration::from_secs(3));
        report.say(&format!("consoles minimized: {}", hide_consoles()));
        front(window);
        std::thread::sleep(Duration::from_secs(1));

        // SAFETY: COM for this thread, then the UI Automation client.
        let uia: IUIAutomation = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        }
        .map_err(|e| anyhow!("UI Automation: {e}"))?;
        // SAFETY: a window of the started process.
        let tree = unsafe { uia.ElementFromHandle(window) }
            .map_err(|e| anyhow!("UI Automation element of the window: {e}"))?;

        // Wait until the tree stops growing, so the page is loaded before it is scanned.
        let (mut count, mut stable) = (usize::MAX, 0);
        for _ in 0..30 {
            if stable >= 3 {
                break;
            }
            let n = all(&uia, &tree).len();
            if n == count {
                stable += 1;
            } else {
                stable = 0;
                count = n;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        report.say(&format!("tree settled at {count} elements"));

        // ---- 2. Scan the tree ----
        let mut findings: Vec<Finding> = Vec::new();
        let mut known: HashSet<String> = HashSet::new();
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        let mut elements = 0usize;
        for el in all(&uia, &tree) {
            let Some(s) = seen(&el) else { continue };
            known.insert(s.key.clone());
            elements += 1;
            *kinds.entry(s.kind.clone()).or_default() += 1;
            let flag = |r: windows::core::Result<BOOL>| r.is_ok_and(BOOL::as_bool);
            // SAFETY: COM calls on a live element; a vanished one reads as false.
            let (offscreen, focusable, control, enabled, labeled) = unsafe {
                (
                    flag(el.CurrentIsOffscreen()),
                    flag(el.CurrentIsKeyboardFocusable()),
                    flag(el.CurrentIsControlElement()),
                    flag(el.CurrentIsEnabled()),
                    el.CurrentLabeledBy().is_ok(),
                )
            };
            if offscreen {
                continue;
            }
            let named = !s.name.trim().is_empty() || labeled;
            let can_act = || {
                let patterns = [
                    (UIA_InvokePatternId, "Invoke"),
                    (UIA_TogglePatternId, "Toggle"),
                    (UIA_ExpandCollapsePatternId, "ExpandCollapse"),
                    (UIA_SelectionItemPatternId, "SelectionItem"),
                ];
                let has: Vec<&str> = patterns
                    .iter()
                    .filter(|(id, _)| has_pattern(&el, *id))
                    .map(|(_, name)| *name)
                    .collect();
                (!has.is_empty(), has.join(" "))
            };
            findings.extend(element_findings(
                &s, named, focusable, control, enabled, can_act,
            ));
        }
        report.say(&format!(
            "scanned {elements} elements: {}",
            kinds
                .iter()
                .map(|(k, n)| format!("{k}={n}"))
                .collect::<Vec<_>>()
                .join(" ")
        ));

        // ---- 3. Tab walk ----
        front(window);
        std::thread::sleep(Duration::from_secs(1));
        // SAFETY: plain call.
        if unsafe { GetForegroundWindow() } != window {
            report.say("warning: Nexus is not the foreground window; Tab may go elsewhere");
        }
        let start_focus = focused(&uia);
        report.say(&format!("start focus: {}", label(start_focus.as_ref())));
        report.say(&format!("Tab walk: up to {} presses", o.tabs));
        let mut seq: Vec<Option<Seen>> = Vec::new();
        let mut left = None;
        let mut prev = start_focus.clone();
        let mut first = start_focus.as_ref().map(|f| f.key.clone());
        let mut moves = 0usize;
        for n in 1..=o.tabs as usize {
            press(VK_TAB);
            let mut f = None;
            for _ in 0..8 {
                // up to ~2 s for focus to settle on something new
                std::thread::sleep(Duration::from_millis(250));
                f = focused(&uia);
                if f.as_ref()
                    .is_some_and(|f| prev.as_ref().is_none_or(|p| p.key != f.key))
                {
                    break;
                }
            }
            report.say(&format!("  Tab {n}: {}", label(f.as_ref())));
            if let Some(f) = &f {
                if f.pid != pid {
                    left = Some(n);
                    seq.push(None);
                    break;
                }
                if !known.contains(&f.key) {
                    // Some elements only exist while focus is on them (the address bar's edit
                    // box, the search options): read the tree again. Found there is fine.
                    known.extend(all(&uia, &tree).iter().filter_map(runtime_id));
                    if known.contains(&f.key) {
                        report.say(&format!("    (appeared on focus: {})", f.label()));
                    } else {
                        findings.push(Finding {
                            rule: "focused-not-in-tree",
                            kind: f.kind.clone(),
                            name: f.name.clone(),
                            class: f.class.clone(),
                            id: f.id.clone(),
                            note: format!(
                                "Tab {n} focused an element that is not in the tree, even when read again"
                            ),
                        });
                    }
                }
                if f.name.trim().is_empty() {
                    findings.push(Finding {
                        rule: "focused-unnamed",
                        kind: f.kind.clone(),
                        name: f.name.clone(),
                        class: f.class.clone(),
                        id: f.id.clone(),
                        note: format!("Tab {n} focused an element with no Name"),
                    });
                }
                if prev.as_ref().is_none_or(|p| p.key != f.key) {
                    moves += 1;
                }
                let closes = first.as_ref().is_some_and(|k| *k == f.key) && moves >= 2;
                if first.is_none() {
                    first = Some(f.key.clone());
                }
                prev = Some(f.clone());
                seq.push(Some(f.clone()));
                if closes {
                    break;
                }
            } else {
                seq.push(None);
            }
        }
        let keys: Vec<Option<&str>> = seq
            .iter()
            .take(if left.is_some() {
                seq.len().saturating_sub(1)
            } else {
                seq.len()
            })
            .map(|f| f.as_ref().map(|f| f.key.as_str()))
            .collect();
        let walk = judge_walk(
            start_focus.as_ref().map(|f| f.key.as_str()),
            &keys,
            left,
            o.tabs as usize,
        );

        // ---- 4. Report ----
        let _ = child.kill();
        let _ = std::fs::copy(
            profile.join(r"Local\NEXUS Explorer\arke.log"),
            dir.join("arke.log"),
        );
        let mut grouped: BTreeMap<(String, String, String, String), (Finding, usize)> =
            BTreeMap::new();
        for f in findings {
            let k = (
                f.rule.to_owned(),
                f.kind.clone(),
                f.name.clone(),
                f.class.clone(),
            );
            grouped.entry(k).or_insert((f, 0)).1 += 1;
        }
        let title = if o.page == Page::Home {
            "Home"
        } else {
            "Folder page"
        };
        report.sum(&format!("## UI Automation scan: {title}\n"));
        let cycle = walk.cycle.map_or_else(
            || "no cycle".to_owned(),
            |n| format!("cycle closed after {n} presses"),
        );
        report.sum(&format!(
            "{elements} elements in the tree. Tab walk: {} presses, {} distinct elements, {cycle}.\n",
            seq.len(),
            walk.distinct
        ));
        if walk.failures.is_empty() {
            report.sum("Tab walk passed.\n");
        } else {
            report.sum("**Tab walk failed**\n");
            for m in &walk.failures {
                report.sum(&format!("- {m}"));
                report.say(&format!("Tab walk: {m}"));
            }
            report.sum("");
        }
        if grouped.is_empty() {
            report.sum("No tree findings.\n");
        } else {
            report.sum(&format!("**{} kinds of finding**\n", grouped.len()));
            report.sum("| Rule | Type | Name | Class | AutomationId | Count |");
            report.sum("| --- | --- | --- | --- | --- | --- |");
            let mut csv = String::from("Rule,Type,Name,Class,AutomationId,Note,Count\n");
            for (f, n) in grouped.values() {
                report.sum(&format!(
                    "| {} | {} | {} | {} | {} | {n} |",
                    f.rule,
                    f.kind,
                    md_cell(&f.name),
                    md_cell(&f.class),
                    md_cell(&f.id)
                ));
                report.say(&format!(
                    "finding {}: {} '{}' [{}] x{n}: {}",
                    f.rule, f.kind, f.name, f.class, f.note
                ));
                let _ = writeln!(
                    csv,
                    "{},{},{},{},{},{},{n}",
                    f.rule,
                    f.kind,
                    csv_cell(&f.name),
                    csv_cell(&f.class),
                    csv_cell(&f.id),
                    csv_cell(&f.note)
                );
            }
            report.sum("");
            let _ = std::fs::write(dir.join("findings.csv"), csv);
        }
        report.sum("<details><summary>Tab order</summary>\n");
        report.sum("| Press | Focus |");
        report.sum("| --- | --- |");
        report.sum(&format!(
            "| start | {} |",
            md_cell(&label(start_focus.as_ref()))
        ));
        for (i, f) in seq.iter().enumerate() {
            report.sum(&format!("| {} | {} |", i + 1, md_cell(&label(f.as_ref()))));
        }
        report.sum("\n</details>\n");
        let failed = !walk.failures.is_empty() || !grouped.is_empty();
        report.say(if failed && o.enforce {
            "FAILED"
        } else if failed {
            "findings reported (not enforced)"
        } else {
            "clean"
        });
        report.save();
        if seq.is_empty() {
            bail!("the scan could not run: no Tab press was sent");
        }
        if failed && o.enforce {
            bail!("UI Automation findings (see {})", dir.display());
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a failing test should stop right there")]
mod tests {
    use super::*;

    fn seen(kind: &str, name: &str) -> Seen {
        Seen {
            key: "1".into(),
            pid: 1,
            kind: kind.into(),
            name: name.into(),
            class: "C".into(),
            id: String::new(),
        }
    }

    #[test]
    fn options_default_to_the_folder_page_and_60_presses() {
        let o = options(&[]).unwrap();
        assert_eq!(
            (o.page, o.tabs, o.enforce, o.check_desktop),
            (Page::Folder, 60, false, false)
        );
        let args: Vec<String> = ["--page", "home", "--tabs", "5", "--enforce"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let o = options(&args).unwrap();
        assert_eq!((o.page, o.tabs, o.enforce), (Page::Home, 5, true));
        assert!(options(&["--page".into(), "x".into()]).is_err());
        assert!(options(&["--tabs".into(), "0".into()]).is_err());
        assert!(options(&["--what".into()]).is_err());
    }

    #[test]
    fn control_types_are_named_by_their_id() {
        assert_eq!(control_type_name(50000), "Button");
        assert_eq!(control_type_name(50032), "Window");
        assert_eq!(control_type_name(50040), "AppBar");
        assert_eq!(control_type_name(49999), "Type49999");
    }

    #[test]
    fn controls_need_a_name_and_buttons_a_way_to_be_pressed() {
        let none = || (false, String::new());
        let rules = |f: Vec<Finding>| f.iter().map(|f| f.rule).collect::<Vec<_>>();
        assert_eq!(
            rules(element_findings(
                &seen("Button", ""),
                false,
                true,
                true,
                true,
                none
            )),
            ["unnamed-control", "no-invoke"]
        );
        assert!(
            element_findings(&seen("Button", "Open"), true, true, true, true, || (
                true,
                "Invoke".into()
            ))
            .is_empty()
        );
        assert_eq!(
            rules(element_findings(
                &seen("Pane", ""),
                false,
                true,
                false,
                true,
                none
            )),
            ["unnamed-focusable", "focusable-not-control"]
        );
        // A disabled button needn't be pressable; a window needn't be named.
        assert!(element_findings(&seen("Button", "Go"), true, false, true, false, none).is_empty());
        assert!(element_findings(&seen("Window", ""), false, true, true, true, none).is_empty());
    }

    #[test]
    fn a_tab_walk_passes_when_focus_goes_round() {
        let walk = judge_walk(Some("a"), &[Some("b"), Some("c"), Some("a")], None, 60);
        assert_eq!(walk.failures, Vec::<String>::new());
        assert_eq!(walk.cycle, Some(3));
    }

    #[test]
    fn a_tab_walk_fails_on_a_trap_on_leaving_and_without_a_cycle() {
        let trap = judge_walk(
            Some("a"),
            &[Some("b"), Some("b"), Some("b"), Some("b")],
            None,
            4,
        );
        assert!(trap.failures.iter().any(|f| f.starts_with("keyboard trap")));
        let left = judge_walk(Some("a"), &[Some("b")], Some(2), 60);
        assert!(left.failures.iter().any(|f| f.contains("focus left Nexus")));
        let open = judge_walk(Some("a"), &[Some("b"), Some("c"), Some("d")], None, 3);
        assert!(open.failures.iter().any(|f| f.contains("no cycle")));
        let nothing = judge_walk(None, &[], None, 60);
        assert!(nothing.failures.iter().any(|f| f.contains("no Tab press")));
    }

    #[test]
    fn the_profile_keeps_nexus_quiet_and_in_one_place() {
        let s = profile_settings();
        assert_eq!(s["keep_running"], false);
        assert_eq!(s["update_auto"], false);
        assert_eq!(s["window"]["width"], 1100);
    }

    #[test]
    fn report_cells_are_escaped() {
        assert_eq!(csv_cell("a\"b"), "\"a\"\"b\"");
        assert_eq!(md_cell("a|b\nc"), "a/b c");
    }
}
