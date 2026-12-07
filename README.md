<div align="center">

<img src="docs/images/preview.png" alt="Seamless Download Manager window with a few downloads in the list, the sidebar and the toolbar" width="100%">

# Seamless Download Manager

**A fast download manager for Windows, written in Rust, with its own browser extension.**

It also comes as a Windhawk mod, installed from [Seamless Workshop](https://github.com/DavidHiFi/seamless-workshop).

<a href="https://github.com/DavidHiFi/seamless-download-manager/releases/latest">
<img src="https://img.shields.io/badge/%E2%AC%87%EF%B8%8F%20DOWNLOAD%20LATEST%20RELEASE-2EA043?style=for-the-badge&labelColor=161B22" alt="Download the latest release" height="42">
</a>
<a href="https://discord.gg/PETWgTfS9x">
<img src="https://img.shields.io/badge/JOIN%20THE%20DISCORD-5865F2?style=for-the-badge&logo=discord&logoColor=white&labelColor=161B22" alt="Join the Discord server" height="42">
</a>

<br><br>

<img src="https://img.shields.io/github/v/release/DavidHiFi/seamless-download-manager?style=flat-square&label=version&color=8957E5&labelColor=161B22" alt="Latest version">
<img src="https://img.shields.io/github/downloads/DavidHiFi/seamless-download-manager/total?style=flat-square&label=downloads&color=1F6FEB&labelColor=161B22" alt="Total downloads">
<img src="https://img.shields.io/badge/platform-Windows-DB6D28?style=flat-square&labelColor=161B22" alt="Platform: Windows">
<a href="https://github.com/DavidHiFi/seamless-download-manager/releases/latest"><img src="https://img.shields.io/badge/scanned-VirusTotal%20%2B%20SHA--256-394EFF?style=flat-square&logo=virustotal&logoColor=white&labelColor=161B22" alt="Every release file is scanned on VirusTotal and listed with its SHA-256 checksum"></a>

</div>

---

## Installation

1. Download `seamless-download-manager-setup-<version>.exe` from the [latest release](https://github.com/DavidHiFi/seamless-download-manager/releases/latest) and run it.
2. Pick what you want (start with Windows, Start menu, connect your browsers) and press **Install**. It installs for your account only, so it needs no admin rights.
3. Add the browser extension from the same release:
   - **Chromium browsers** (Chrome, Brave, Helium): unzip `extension-chromium.zip`, open the extensions page, turn on developer mode and choose **Load unpacked**.
   - **Zen and Firefox**: open `seamless-download-manager.xpi`. Stock Firefox only takes signed add-ons; Zen, Developer Edition and Nightly can turn that check off.

To update, run the newer installer. To remove it, use **Settings > Apps**, or run the installer again and press **Remove**. Your downloaded files always stay.

### As a Windhawk mod

The same engine runs inside [Windhawk](https://windhawk.net) as the **Seamless Download Manager** mod, with no separate app in the tray. Install it from [Seamless Workshop](https://github.com/DavidHiFi/seamless-workshop): open the Workshop, find Seamless Download Manager under Tools and press Install. The Workshop also sets up the engine it needs. The mod and the app share one download list and one browser link, and only one of them runs at a time.

## Features

### Downloads

- **Many connections per file:** splits a download into parts and resumes where it stopped.
- **Stream playlists:** saves HLS video streams as one file.
- **Queues:** run downloads one after another or a few at a time, on a schedule, with an optional sleep or shut down when a queue ends.
- **Speed limits:** for everything, or per download.
- **Add many:** turn a numbered link pattern like `photo-*.jpg` into a batch.
- **Per-site rules:** connections and speed limits for a site and its subdomains.
- **Sign-ins:** a name and password per download for sites that ask.
- **File check:** compare a finished file's MD5, SHA-1, SHA-256 or SHA-512 with the site's value.

### Video, torrents and model pages

- **Video pages:** YouTube, Dailymotion and hundreds of other sites through a managed yt-dlp, with quality picks (up to best) and sound-only saves. The helpers install themselves the first time.
- **Torrents:** search across public trackers in the app, then download a pick with its magnet. Seeding and per-torrent limits stay in your hands.
- **Model and release pages:** a Hugging Face model or a GitHub release lists its files with sizes and checksums, so you pick what lands and prove it after.
- **Folder listings:** a plain web folder ("Index of") lists its files and folders to pick from.

### Agents and scripts

- **Command line:** add, list, pause, resume and remove downloads from a script, with headers, sign-ins, speed caps, thread counts and quality picks.
- **aria2-compatible RPC:** the same `/rpc` JSON-RPC calls aria2 speaks, so existing tools can drive the app.
- **MCP server:** `sdm-mcp` speaks the Model Context Protocol so coding agents can add and watch downloads.

### After a download

- **Unpacks archives:** zip, 7z, rar and tar files unpack into their own folder, and the archive can go to the Recycle Bin.
- **Virus scan:** programs and archives get a Windows Security scan when they finish.
- **No double downloads:** a link you already have on disk is skipped, with a one-click way to get it again.
- **Disk guard:** stops a download before the drive drops under a floor you pick. Resume it once there is room.
- **Tidy list:** finished entries leave the list after a set number of days. The files stay.

### Browser

- **Own extension** for Chromium browsers and Firefox-based browsers.
- **Catches what others miss:** files sent by a form, files without an extension, and the same click sent twice.
- **Private link:** the app only takes downloads from the extension, which gets its key through the browser's own helper.

### Window

- **Catppuccin Mocha** look with frosted glass, in a window that stays usable down to phone width.
- **Tray icon**, start with Windows, and sounds when a download finishes or fails.
- **Settings extras:** check the internet from the settings page, and see which video helpers are installed.

### In the Windhawk mod

- **Corner card:** a small glass card when a download finishes, with Open and Show in folder. It stays away while a game runs full screen.
- **Copied links:** copy a link to a file anywhere and it offers to download it.
- **Shortcut:** opens the window from anywhere, Ctrl+Alt+D by default.
- **Progress:** the tray icon and the taskbar button fill as downloads run.

## Notes

> [!NOTE]
> **New project.** It runs on its author's PC every day, but it has not been tested on many others yet. Bug reports help a lot.

> [!IMPORTANT]
> **The Zen and Firefox add-on is not signed yet.** Chromium browsers load it unpacked. Mozilla signing is planned.

<details>
<summary><b>Command line</b></summary>

<br>

Run these against `seamless-download-manager.exe` in `%LOCALAPPDATA%\SeamlessDownloadManager\bin`:

```text
download add --link <url> [--folder <dir>] [--name <file>] [--start]
             [--queue <name or id>] [--category <name or id>] [--header "Name: value"]...
list                 every download with its id
pause <id>           pause a download
resume <id>          resume a download
remove <id> [--delete-file]
show                 bring the window forward
gui exit             close the app
```

</details>

<details>
<summary><b>Building from source</b></summary>

<br>

Needs Rust 1.85 or newer on Windows (64-bit).

```powershell
cargo test --release --workspace
cargo build --release --workspace
# The installer packs the release programs, so build it after them:
$env:SDM_SETUP_REQUIRE_PAYLOAD = "1"; cargo build --release -p sdm-setup
# Browser extension (Pillow and resvg_py for the icons):
powershell -File extension\build.ps1
```

| Folder | What it is |
|---|---|
| `crates/sdm-engine` | Downloading: connections, parts, resume, streams |
| `crates/sdm-core` | Download list, queues, settings, storage |
| `crates/sdm-api` | The local, keyed link the extension talks to |
| `crates/sdm-ffi` | The engine as a library for the Windhawk mod ([commands](docs/engine-library.md)) |
| `app` | The window, tray and command line |
| `host` | The small browser helper |
| `setup` | The installer |
| `extension` | The browser extension, plain JavaScript |

</details>

## Contributing

Bug reports with steps and the link that failed (if you can share it), screenshots and pull requests all help.

<a href="CONTRIBUTING.md">
<img src="https://img.shields.io/badge/%F0%9F%A4%9D%20HOW%20TO%20CONTRIBUTE-8957E5?style=for-the-badge&labelColor=161B22" alt="How to contribute" height="36">
</a>

## Star history

Thank you for every star.

<a href="https://www.star-history.com/?repos=DavidHiFi%2Fseamless-download-manager&amp;type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=DavidHiFi/seamless-download-manager&amp;type=date&amp;theme=dark&amp;legend=top-left" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=DavidHiFi/seamless-download-manager&amp;type=date" />
    <img alt="DavidHiFi/seamless-download-manager GitHub star history" src="https://api.star-history.com/chart?repos=DavidHiFi/seamless-download-manager&amp;type=date" />
  </picture>
</a>

## Credits

- **Author:** Myself, [DavidHiFi](https://github.com/DavidHiFi)

<!-- contributors:start -->
- **AI coding agents:** [Claude Code](https://github.com/anthropics/claude-code), [Codex](https://github.com/openai/codex) and [OpenCode](https://github.com/anomalyco/opencode)

<p>
  <a href="https://github.com/DavidHiFi"><img src="https://github.com/DavidHiFi.png?size=96" width="48" height="48" alt="DavidHiFi" title="DavidHiFi"></a>
  <a href="https://github.com/anthropics/claude-code"><img src="https://github.com/claude.png?size=96" width="48" height="48" alt="Claude Code" title="Claude Code"></a>
</p>

<sub>GitHub's contributor list also shows openhands-agent. Our machines had the wrong git name set from late October to November 26, 2026, so some commits by the agents above carry that name. OpenHands did not work on this project.</sub>
<!-- contributors:end -->

| Who | What |
|---|---|
| **amir1376** ([AB Download Manager](https://github.com/amir1376/ab-download-manager)) | The app whose ideas this is built on: its features and the layout of its window. No code is copied. |
| **anefzaoui** ([Mister Download Manager](https://github.com/anefzaoui/misterdownloadmanager)) | Ideas for the torrent search and the video side. No code is copied. |
| **Catppuccin** ([palette](https://github.com/catppuccin/catppuccin)) | The Mocha colours. |
| **The Fira Code Project Authors** ([Fira Code](https://github.com/tonsky/FiraCode)) and **Nerd Fonts** ([nerd-fonts](https://github.com/ryanoasis/nerd-fonts)) | The font and icons, bundled under the SIL Open Font License (`app/assets/fonts/OFL.txt`). |

Built on [Rust](https://www.rust-lang.org), with [Slint](https://slint.dev), [Tokio](https://tokio.rs), [reqwest](https://github.com/seanmonstar/reqwest), [axum](https://github.com/tokio-rs/axum), [rusqlite](https://github.com/rusqlite/rusqlite), [windows-rs](https://github.com/microsoft/windows-rs), [tray-icon](https://github.com/tauri-apps/tray-icon) and [librqbit](https://github.com/Igonato/librqbit) (Apache-2.0, the torrent engine).

The video helpers that ship with the app: [yt-dlp](https://github.com/yt-dlp/yt-dlp) (Unlicense) and [FFmpeg](https://ffmpeg.org) (LGPL/GPL per build), packed for the release they are fetched from.

> Missing or wrong credit? [Open an issue](https://github.com/DavidHiFi/seamless-download-manager/issues/new) and I'll fix it.

## Disclaimers

Most of this project's code was developed with AI coding agents, including Claude Code, Codex and OpenCode. No single AI agent made the project.

The app talks to the internet only to download what you add, and, when you press **Check for updates**, to read this repo's latest release. It sends nothing else.

<div align="center">
<br>
<sub>Not affiliated with AB Download Manager or its authors.</sub>
</div>
