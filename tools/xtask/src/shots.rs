//! (Nexus) `cargo xtask shots`: pictures of Nexus for the README.
//!
//! ```text
//! cargo xtask shots start [dark|light]  a sample folder (`Nexus Sample` at the top of the drive)
//!                                    and a throwaway profile under target\shots, then the built
//!                                    nexus.exe on that folder (left running)
//! cargo xtask shots capture <name>   the screen where that window is, as docs/images/<name>.png
//!                                    (menus and dialogs over the window are in it too)
//! cargo xtask shots stop             closes the Nexus that `start` opened, removes the sample
//! ```
//!
//! Between captures the window is put in the state to show (a menu open, a dialog, a theme) by
//! hand or by computer use. The sample folder holds made-up files only, so no real names show.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};

/// Where the profile and the started process's id go.
fn shots_dir(root: &Path) -> PathBuf {
    root.join(r"target\shots")
}

/// The sample folder: `Nexus Sample` at the top of the repository's drive, so the address bar
/// shows a short, plain path.
fn sample_dir(root: &Path) -> PathBuf {
    root.ancestors().last().unwrap_or(root).join("Nexus Sample")
}

/// Marks a folder as made by `make_sample`, so a folder of the same name that isn't is left alone.
const SAMPLE_MARK: &str = ".nexus-sample";

/// A picture name: lowercase letters, digits and dashes, so it is a safe file name.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The throwaway profile's settings: quiet, no welcome page, a fixed window.
fn profile_settings(theme: &str) -> serde_json::Value {
    serde_json::json!({
        "whats_new_auto": false,
        "keep_running": false,
        "autostart": false,
        "update_auto": false,
        "open_folders_in_arke": false,
        "welcome_seen": true,
        "theme": theme,
        // English, as the README; This PC folded, so the account and drive names don't show.
        "language": "en",
        "collapsed_sections": ["this_pc"],
        "window": { "x": 40, "y": 40, "width": 1280, "height": 780, "maximized": false }
    })
}

/// The sample files: (path under the sample folder, contents).
fn sample_files() -> Vec<(&'static str, String)> {
    vec![
        (
            r"Documents\Trip plan.md",
            "# Trip plan\n\n- Day 1: arrive, walk the old town\n- Day 2: museum, river cruise\n- Day 3: market, train home\n".into(),
        ),
        (
            r"Documents\Budget 2027.csv",
            "Month,Rent,Food,Travel\nJanuary,850,320,120\nFebruary,850,300,80\nMarch,850,340,260\n".into(),
        ),
        (
            r"Documents\Meeting notes.txt",
            "Design review\n\n- Sidebar: keep the tags list under the Shelf\n- Rename: preview before applying\n".into(),
        ),
        (r"Documents\Reading list.txt", "1. The Rust Programming Language\n2. Designing Data-Intensive Applications\n".into()),
        (
            r"Projects\garden-app\README.md",
            "# garden-app\n\nWaters the plants on time.\n".into(),
        ),
        (
            r"Projects\garden-app\src\main.rs",
            "fn main() {\n    println!(\"Watering...\");\n}\n".into(),
        ),
        (r"Projects\garden-app\Cargo.toml", "[package]\nname = \"garden-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n".into()),
        (r"Projects\garden-app\notes.txt", "Try a moisture sensor next.\n".into()),
    ]
}

/// Photo names and their colors (top, bottom), drawn as gradients with a sun.
const PHOTOS: [(&str, [u8; 3], [u8; 3]); 6] = [
    ("IMG_0412.png", [255, 170, 90], [80, 40, 120]),
    ("IMG_0413.png", [120, 190, 255], [20, 90, 60]),
    ("IMG_0419.png", [250, 220, 140], [200, 90, 60]),
    ("IMG_0425.png", [170, 220, 255], [40, 60, 140]),
    ("IMG_0431.png", [255, 200, 220], [90, 50, 110]),
    ("IMG_0440.png", [200, 240, 200], [30, 110, 90]),
];

/// A made-up photo: a vertical gradient from `top` to `bottom` with a pale disc.
fn photo(top: [u8; 3], bottom: [u8; 3], sun: (u32, u32)) -> image::RgbImage {
    let (w, h) = (640u32, 427u32);
    image::RgbImage::from_fn(w, h, |x, y| {
        let t = f64::from(y) / f64::from(h);
        let mix = |a: u8, b: u8| -> u8 {
            let v = f64::from(a).mul_add(1.0 - t, f64::from(b) * t);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0..=255 first"
            )]
            let byte = v.round().clamp(0.0, 255.0) as u8;
            byte
        };
        let (dx, dy) = (
            f64::from(x) - f64::from(sun.0),
            f64::from(y) - f64::from(sun.1),
        );
        if dx.hypot(dy) < 46.0 {
            image::Rgb([255, 245, 220])
        } else {
            image::Rgb([
                mix(top[0], bottom[0]),
                mix(top[1], bottom[1]),
                mix(top[2], bottom[2]),
            ])
        }
    })
}

/// Makes the sample folder from scratch: documents, photos and a small git project with a
/// changed and a new file, so the Git column has something to show.
fn make_sample(dir: &Path) -> Result<()> {
    if dir.exists() {
        ensure!(
            dir.join(SAMPLE_MARK).is_file(),
            "{} exists and isn't a sample folder: move it away first",
            dir.display()
        );
        std::fs::remove_dir_all(dir).with_context(|| format!("clearing {}", dir.display()))?;
    }
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(SAMPLE_MARK), "made by cargo xtask shots\n")?;
    hide(&dir.join(SAMPLE_MARK));
    for (rel, text) in sample_files() {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
    }
    std::fs::create_dir_all(dir.join("Photos"))?;
    for (i, (name, top, bottom)) in PHOTOS.iter().enumerate() {
        let n = u32::try_from(i).unwrap_or(0);
        photo(*top, *bottom, (120 + n * 70, 110 + (n % 3) * 40))
            .save(dir.join("Photos").join(name))
            .with_context(|| format!("drawing {name}"))?;
    }
    let project = dir.join(r"Projects\garden-app");
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&project)
            .env("GIT_AUTHOR_NAME", "Sample")
            .env("GIT_AUTHOR_EMAIL", "sample@example.invalid")
            .env("GIT_COMMITTER_NAME", "Sample")
            .env("GIT_COMMITTER_EMAIL", "sample@example.invalid")
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if git(&["init", "-q", "-b", "main"]) && git(&["add", "README.md", "src", "Cargo.toml"]) {
        let _ = git(&["commit", "-q", "-m", "First version"]);
        std::fs::write(
            project.join("README.md"),
            "# garden-app\n\nWaters the plants on time, and tells you when it rained.\n",
        )?;
    }
    Ok(())
}

/// Hides the mark file in the listings (Windows' hidden attribute).
fn hide(path: &Path) {
    let _ = std::process::Command::new("attrib")
        .arg("+h")
        .arg(path)
        .output();
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<()> {
    let dir = shots_dir(root);
    match args.first().map(String::as_str) {
        Some("start") => {
            let theme = args.get(1).map_or("dark", String::as_str);
            ensure!(
                matches!(theme, "dark" | "light"),
                "the theme is dark or light"
            );
            imp::start(root, &dir, &sample_dir(root), theme)
        }
        Some("capture") => {
            let name = args
                .get(1)
                .context("usage: cargo xtask shots capture <name>")?;
            ensure!(
                valid_name(name),
                "a picture name is lowercase letters, digits and dashes"
            );
            imp::capture(
                &dir,
                &root.join("docs").join("images").join(format!("{name}.png")),
            )
        }
        Some("stop") => {
            imp::stop(&dir)?;
            let sample = sample_dir(root);
            if sample.join(SAMPLE_MARK).is_file() {
                let _ = std::fs::remove_dir_all(&sample);
            }
            Ok(())
        }
        _ => bail!("usage: cargo xtask shots <start [dark|light]|capture <name>|stop>"),
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub(super) fn start(_: &Path, _: &Path, _: &Path, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("shots run on Windows only")
    }
    pub(super) fn capture(_: &Path, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("shots run on Windows only")
    }
    pub(super) fn stop(_: &Path) -> anyhow::Result<()> {
        anyhow::bail!("shots run on Windows only")
    }
}

#[cfg(windows)]
mod imp {
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use anyhow::{Context as _, Result, anyhow, ensure};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HGDIOBJ, ReleaseDC, SRCCOPY,
        SelectObject,
    };
    use windows::Win32::System::Threading::GetProcessId;
    use windows::Win32::UI::Shell::{
        SEE_MASK_NO_CONSOLE, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, SW_SHOWNORMAL,
        SetProcessDPIAware,
    };
    use windows::core::{BOOL, HSTRING, PCWSTR};

    use super::{make_sample, profile_settings};

    pub(super) fn start(root: &Path, dir: &Path, sample: &Path, theme: &str) -> Result<()> {
        let exe = root.join(r"target\release\nexus.exe");
        ensure!(exe.is_file(), "build Nexus first: no {}", exe.display());
        make_sample(sample)?;
        let profile = dir.join("profile");
        let _ = std::fs::remove_dir_all(&profile);
        let settings_dir = profile.join(r"Roaming\NEXUS Explorer");
        std::fs::create_dir_all(&settings_dir)?;
        std::fs::create_dir_all(profile.join("Local"))?;
        std::fs::write(
            settings_dir.join("settings.json"),
            serde_json::to_string_pretty(&profile_settings(theme))?,
        )?;
        // Nexus outlives this command, so it is started through the shell, which passes no
        // handles on: a child made with CreateProcess would inherit this process's output pipes,
        // and whoever reads them would wait for Nexus to close. The shell gives it this process's
        // environment, so the profile goes there first.
        // SAFETY: nothing else runs in this process yet; no other thread reads the environment.
        unsafe {
            std::env::set_var("APPDATA", profile.join("Roaming"));
            std::env::set_var("LOCALAPPDATA", profile.join("Local"));
            std::env::set_var("ARKE_NO_FOLDER_HANDLER", "1");
            std::env::set_var("ARKE_UNINSTALL_SANDBOX", "1");
            std::env::set_var("ARKE_NO_TRAY", "1");
            std::env::remove_var("NEXUS_RENDERER");
        }
        let file = HSTRING::from(exe.to_string_lossy().as_ref());
        let params = HSTRING::from(format!("\"{}\"", sample.display()));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: u32::try_from(std::mem::size_of::<SHELLEXECUTEINFOW>()).unwrap_or(0),
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NO_CONSOLE,
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: info is filled in and its strings live until the call returns.
        unsafe { ShellExecuteExW(&raw mut info) }.context("start Nexus")?;
        // SAFETY: hProcess is the started process, asked for with SEE_MASK_NOCLOSEPROCESS.
        let pid = unsafe { GetProcessId(info.hProcess) };
        // SAFETY: the handle is ours and not used again.
        let _ = unsafe { CloseHandle(info.hProcess) };
        ensure!(pid != 0, "Nexus didn't start");
        std::fs::write(dir.join("pid"), pid.to_string())?;
        std::thread::sleep(Duration::from_secs(4));
        println!("Nexus {pid} is showing {}", sample.display());
        Ok(())
    }

    fn started_pid(dir: &Path) -> Result<u32> {
        std::fs::read_to_string(dir.join("pid"))
            .context("no Nexus started: run cargo xtask shots start first")?
            .trim()
            .parse()
            .context("reading the started Nexus's id")
    }

    pub(super) fn stop(dir: &Path) -> Result<()> {
        let pid = started_pid(dir)?;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = std::fs::remove_file(dir.join("pid"));
        println!("closed Nexus {pid}");
        Ok(())
    }

    /// The largest visible top-level window of `pid`.
    fn window_of(pid: u32) -> Option<HWND> {
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
            // SAFETY: hwnd comes from EnumWindows.
            if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                return BOOL(1);
            }
            let mut owner = 0u32;
            // SAFETY: owner is a valid out pointer.
            unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut owner)) };
            let mut r = RECT::default();
            // SAFETY: r is a valid out pointer.
            let _ = unsafe { GetWindowRect(hwnd, &raw mut r) };
            let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
            // SAFETY: lparam is the &mut Vec passed below, valid until EnumWindows returns.
            let found = unsafe { &mut *(lparam.0 as *mut Vec<(isize, u32, i64)>) };
            found.push((hwnd.0 as isize, owner, area));
            BOOL(1)
        }
        let mut found: Vec<(isize, u32, i64)> = Vec::new();
        // SAFETY: the callback only uses the address of `found` while EnumWindows runs.
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM((&raw mut found) as isize));
        }
        found
            .into_iter()
            .filter(|w| w.1 == pid)
            .max_by_key(|w| w.2)
            .map(|w| HWND(w.0 as *mut _))
    }

    pub(super) fn capture(dir: &Path, out: &Path) -> Result<()> {
        let pid = started_pid(dir)?;
        // Real pixels, not the scaled ones a DPI-unaware process would get.
        // SAFETY: no arguments; only changes how this process sees coordinates.
        let _ = unsafe { SetProcessDPIAware() };
        let hwnd = window_of(pid).ok_or_else(|| anyhow!("Nexus {pid} has no window"))?;
        let mut r = RECT::default();
        // SAFETY: r is a RECT and the size given is a RECT's; hwnd is a live window.
        unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut r).cast(),
                u32::try_from(std::mem::size_of::<RECT>()).unwrap_or(16),
            )
        }
        .context("reading the window's frame")?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        ensure!(w > 0 && h > 0, "the window has no size");
        let pixels = screen_pixels(r.left, r.top, w, h)?;
        let width = u32::try_from(w)?;
        let height = u32::try_from(h)?;
        // BGRA rows from the top: make them RGB.
        let rgb: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        let picture = image::RgbImage::from_raw(width, height, rgb)
            .ok_or_else(|| anyhow!("the captured pixels don't fill {width}x{height}"))?;
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        picture
            .save(out)
            .with_context(|| format!("writing {}", out.display()))?;
        println!("{width}x{height} -> {}", out.display());
        Ok(())
    }

    /// The screen's pixels in a rectangle, as BGRA rows from the top.
    fn screen_pixels(x: i32, y: i32, w: i32, h: i32) -> Result<Vec<u8>> {
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).unwrap_or(40),
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; usize::try_from(w)? * usize::try_from(h)? * 4];
        // SAFETY: every handle made here is freed here; buf has room for w*h 32-bit pixels.
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, HGDIOBJ(bitmap.0));
            let copied = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
            SelectObject(mem, old);
            let lines = GetDIBits(
                mem,
                bitmap,
                0,
                u32::try_from(h).unwrap_or(0),
                Some(buf.as_mut_ptr().cast()),
                &raw mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            copied.context("copying the screen")?;
            ensure!(lines == h, "read {lines} of {h} lines");
        }
        Ok(buf)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a failing test should stop right there")]
mod tests {
    use super::*;

    #[test]
    fn picture_names_are_plain_file_names() {
        assert!(valid_name("main-dark"));
        assert!(valid_name("tags2"));
        for bad in ["", "Main", "../x", "a b", "a.png", "a\\b"] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_sample_has_documents_photos_and_a_git_project() {
        let tmp = std::env::temp_dir().join(format!("nexus-shots-test-{}", std::process::id()));
        make_sample(&tmp).unwrap();
        assert!(tmp.join(r"Documents\Trip plan.md").is_file());
        assert!(tmp.join(SAMPLE_MARK).is_file());
        make_sample(&tmp).unwrap();
        assert!(tmp.join(r"Documents\Trip plan.md").is_file(), "made again");
        assert_eq!(
            std::fs::read_dir(tmp.join("Photos")).unwrap().count(),
            PHOTOS.len()
        );
        assert!(tmp.join(r"Projects\garden-app\src\main.rs").is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_folder_that_isnt_a_sample_is_left_alone() {
        let tmp = std::env::temp_dir().join(format!("nexus-shots-keep-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("mine.txt"), "keep").unwrap();
        assert!(make_sample(&tmp).is_err());
        assert!(tmp.join("mine.txt").is_file());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_sample_sits_at_the_top_of_the_drive() {
        assert_eq!(
            sample_dir(Path::new(r"E:\nexus\work\nexus")),
            Path::new(r"E:\Nexus Sample")
        );
    }

    #[test]
    fn the_profile_keeps_nexus_quiet() {
        let s = profile_settings("dark");
        assert_eq!(s["theme"], "dark");
        assert_eq!(s["update_auto"], false);
        assert_eq!(s["keep_running"], false);
        assert_eq!(s["welcome_seen"], true);
    }
}
