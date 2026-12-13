<p align="center"><a href="crates/app/assets/brand/arke.svg"><img src="crates/app/assets/brand/arke.svg" width="96" alt="Nexus"></a></p>

<h1 align="center">Nexus</h1>

<p align="center"><b>A file manager for Windows 11, written in Rust.</b><br>
Based on <a href="https://github.com/Koimsurai/Arke">Arke</a>, with parts ported from
<a href="https://github.com/gelenmedya/rustyfiles">rustyfiles</a>.</p>

<p align="center">
  <a href="https://github.com/izaikouzo/nexus-explorer/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/izaikouzo/nexus-explorer?include_prereleases&label=release"></a>
  <a href="https://github.com/izaikouzo/nexus-explorer/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/izaikouzo/nexus-explorer/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-0078D4">
  <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
</p>

<p align="center"><b>English</b> · <a href="README.ja.md">日本語</a></p>

<p align="center"><img src="docs/images/preview.png" alt="Nexus showing a folder of photos with the preview pane open" width="900"></p>

Nexus is a modified version of Arke, a GPU-rendered file explorer that keeps every slow job
(listing, thumbnails, folder sizes, search, file operations) off the UI thread. Nexus keeps
Arke's design and adds what its author wanted for everyday use on one Windows 11 PC.

Nexus is an independent project. It is not made or endorsed by the Arke or rustyfiles authors;
please report problems with Nexus here, not upstream.

## What Nexus adds to Arke

<table>
  <tr>
    <td width="50%"><img src="docs/images/bulk-rename.png" alt="Bulk rename with a preview of every new name"></td>
    <td width="50%"><img src="docs/images/tags-git.png" alt="Colored tags and git status letters in the file list"></td>
  </tr>
  <tr>
    <td>Bulk rename shows every new name before anything changes, and can be undone.</td>
    <td>Tags are colored dots; git status letters show what changed in a repository.</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/color-schemes.png" alt="Color schemes in Settings: Nord, Dracula, Solarized, Gruvbox, Tokyo Night"></td>
    <td width="50%"><img src="docs/images/context-menu.png" alt="Nexus's own context menu with Bulk rename and Tags"></td>
  </tr>
  <tr>
    <td>Color schemes, or your own colors.</td>
    <td>The context menu reaches tags and bulk rename directly.</td>
  </tr>
</table>

- **Always ready.** A fresh install keeps Nexus running in the background and starts it when you
  sign in, so a window opens instantly. You can turn both off under Settings › Startup.
- **Quiet updates.** Updates download in the background and install without a UAC prompt the
  next time Nexus restarts. Every update is checked against Nexus's own signing key.
- **Whole-PC search on by default**, without the administrator-only search service.
- **Bulk rename with undo** (from rustyfiles), designed so a rename can always be taken back.
- **Tags**: small colored dots you add or remove from the right-click menu, listed in the sidebar.
- **Color presets and your own colors**, for taste and for easier reading.
- **Git status** letters in the file list (from rustyfiles).
- Focus rings, status letters and pressed states checked for contrast in light and dark themes.

<p align="center"><img src="docs/images/icons-light.png" alt="Icons view in the light theme" width="700"></p>

Everything else, from tabs and split panes to Quick Look and the fast Recycle Bin, comes from
Arke. Its [README](https://github.com/Koimsurai/Arke#readme) describes those features in detail.

## Install

Download from [Releases](https://github.com/izaikouzo/nexus-explorer/releases):

- **Installer**, `nexus-<version>-setup.exe`: installs for your account only, into
  `%LOCALAPPDATA%\Programs\NEXUS Explorer`, with no administrator rights.
- **Portable**, `nexus-<version>.exe`: a single exe that runs from any folder.

Settings are kept in `%APPDATA%\NEXUS Explorer`.

The builds are not code-signed yet, so Windows SmartScreen shows "Windows protected your PC" when
you run a downloaded file. Choose **More info**, check that the file is the one you downloaded from
this repository's Releases, then choose **Run anyway**. Each file's SHA-256 and signature are listed
next to it on the release page.

When you uninstall, Nexus asks whether to keep your settings for next time: **Yes** keeps them,
**No** removes them.

### Opening folders and Win+E in Nexus

Turn on these three settings under Settings › Startup: "Keep running after closing windows",
"Open folders in Nexus" and "Win+E and the File Explorer icon open Nexus too". Turning them off
puts File Explorer back.

## Building from source

Nexus builds on Windows only. With [Rust](https://rustup.rs) installed (the toolchain is pinned in
`rust-toolchain.toml`):

```
cargo build --release
```

The exe is `target\release\nexus.exe`. `cargo xtask build nightly` packages it as in a release
(the installer needs [Inno Setup](https://jrsoftware.org/isinfo.php) 6.7.4 or later), and
`cargo nextest run --workspace` runs the tests. See [CONTRIBUTING.md](CONTRIBUTING.md) for more.

## Reporting a problem

Open an [issue](https://github.com/izaikouzo/nexus-explorer/issues) with the Nexus version
(Settings › About), your Windows version and the steps to reproduce. The log is in
`%LOCALAPPDATA%\NEXUS Explorer\arke.log`. Security problems go through
[SECURITY.md](SECURITY.md) instead.

## License

Nexus is free software under the [GNU Affero General Public License v3.0](LICENSE), the same
license as Arke. Arke is © its authors; the changes made in Nexus are © the Nexus author.

Third-party code and what it is used for are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), with the full license texts in
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md). Parts ported from rustyfiles are under the
MIT license, as noted there.

The pictures in this README are made with `cargo xtask shots` from a folder of made-up files.
