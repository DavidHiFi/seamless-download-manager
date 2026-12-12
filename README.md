<div align="center">

# Seamless Download Manager

**A fast download manager for Windows, written in Rust, with its own browser extension.**

<h6>
  <a href="#install">Install</a>
  ·
  <a href="#features">Features</a>
  ·
  <a href="https://discord.gg/PETWgTfS9x">Discord</a>
  ·
  <a href="https://github.com/DavidHiFi/seamless-download-manager/releases">Releases</a>
</h6>

<img src="https://raw.githubusercontent.com/DavidHiFi/.github/main/assets/mocha-bar.svg" width="100%" height="6" alt="">

<br><br>

<a href="https://github.com/DavidHiFi/seamless-download-manager/stargazers"><img src="https://img.shields.io/github/stars/DavidHiFi/seamless-download-manager?style=for-the-badge&label=stars&colorA=313244&colorB=b4befe&logo=data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNTYgMjU2Ij48cGF0aCBkPSJNMjM1LjI0LDg0LjM4bC0yOC4wNiwyMy42OCw4LjU2LDM1LjM5YTEzLjM0LDEzLjM0LDAsMCwxLTUuMDksMTMuOTEsMTMuNTQwLDEzLjU0MCwwLDAsMS0xNSwuNjlMMTY0LDEzOWwtMzEuNjUsMTkuMDZhMTMuNTEsMTMuNTEsMCwwLDEtMTUtLjY5LDEzLjMyLDEzLjMyMCwwLDAsMS01LjEtMTMuOTFsOC41Ni0zNS4zOUw5Mi43Niw4NC4zOGExMy4zOSwxMy4zOSwwLDAsMSw3LjY2LTIzLjU4bDM2Ljk0LTIuOTIwLDE0LjIxLTMzLjY2YTEzLjUxLDEzLjUxLDAsMCwxLDI0Ljg2LDBsMTQuMjEsMzMuNjYsMzYuOTQsMi45MmExMy4zOSwxMy4zOSwwLDAsMSw3LjY2LDIzLjU4Wk04OC4xMSwxMTEuODlhOCw4LDAsMCwwLTExLjMyLDBMMTguMzQsMTcwLjM0YTgsOCwwLDAsMCwxMS4zMiwxMS4zMmw1OC40NS01OC40NUE4LDgsMCwwLDAsODguMTEsMTExLjg5Wm0tLjUsNjEuMTlMMzQuMzQsMjI2LjM0YTgsOCwwLDAsMCwxMS4zMiwxMS4zMmw1My4yNi01My4yN2E4LDgsMCwwLDAtMTEuMzEtMTEuMzFabTczLTEtNTQuMjksNTQuMjhhOCw4LDAsMCwwLDExLjMyLDExLjMyMGw1NC4yOC01NC4yOGE4LDgsMCwwLDAtMTEuMzEtMTEuMzJaIiBzdHlsZT0iZmlsbDojQ0RENkY0OyIvPjwvc3ZnPg==" alt="GitHub stars"></a>
<a href="https://github.com/DavidHiFi/seamless-download-manager/releases/latest"><img src="https://img.shields.io/github/v/release/DavidHiFi/seamless-download-manager?style=for-the-badge&label=release&colorA=313244&colorB=a6e3a1&logo=github&logoColor=cdd6f4" alt="Latest release"></a>
<a href="https://github.com/DavidHiFi/seamless-download-manager/releases"><img src="https://img.shields.io/github/downloads/DavidHiFi/seamless-download-manager/total?style=for-the-badge&label=downloads&colorA=313244&colorB=89b4fa&logo=data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNTYgMjU2Ij48cGF0aCBkPSJNMjI0LDE0NHY2NGE4LDgsMCwwLDEtOCw4SDQwYTgsOCwwLDAsMS04LThWMTQ0YTgsOCwwLDAsMSwxNiwwdjU2SDIwOFYxNDRhOCw4LDAsMCwxLDE2LDBabS0xMDEuNjYsNS42NmE4LDgsMCwwLDAsMTEuMzIsMGw0MC00MGE4LDgsMCwwLDAtMTEuMzItMTEuMzJMMTM2LDEyNC42OVYzMmE4LDgsMCwwLDAtMTYsMHY5Mi42OUw5My42Niw5OC4zNGE4LDgsMCwwLDAtMTEuMzIsMTEuMzJaIiBzdHlsZT0iZmlsbDojQ0RENkY0OyIvPjwvc3ZnPg==" alt="Total downloads"></a>
<br>
<a href="https://discord.gg/PETWgTfS9x"><img src="https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fdiscord.com%2Fapi%2Fv10%2Finvites%2FPETWgTfS9x%3Fwith_counts%3Dtrue&query=%24.approximate_presence_count&suffix=%20online&label=chat&style=for-the-badge&colorA=313244&color=cba6f7&logo=discord&logoColor=cdd6f4" alt="People online in the Discord server"></a>
<img src="https://img.shields.io/badge/platform-Windows-fab387?style=for-the-badge&colorA=313244&logo=data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI+PHBhdGggZmlsbD0iI0NERDZGNCIgZD0iTTMgM2g4LjV2OC41SDN6TTEyLjUgM0gyMXY4LjVoLTguNXpNMyAxMi41aDguNVYyMUgzek0xMi41IDEyLjVIMjFWMjFoLTguNXoiLz48L3N2Zz4=" alt="Platform: Windows">
<a href="https://github.com/DavidHiFi/seamless-download-manager/releases/latest"><img src="https://img.shields.io/badge/scanned-VirusTotal-94e2d5?style=for-the-badge&colorA=313244&logo=virustotal&logoColor=cdd6f4" alt="Every release file is scanned on VirusTotal and listed with its SHA-256 checksum"></a>

<br><br>

<p>A download manager for Windows with many connections per file, queues, video and torrent support, and its own browser extension. It also comes as a Windhawk mod.</p>

<a href="https://github.com/DavidHiFi/seamless-download-manager/releases/latest"><img src="https://img.shields.io/badge/download-latest%20release-a6e3a1?style=for-the-badge&colorA=313244&logo=github&logoColor=cdd6f4" alt="Download the latest release" height="40"></a>
<a href="https://discord.gg/PETWgTfS9x"><img src="https://img.shields.io/badge/join%20the%20discord-Davey%20Jones'%20Locker-b4befe?style=for-the-badge&colorA=313244&logo=discord&logoColor=cdd6f4" alt="Join the Discord server" height="40"></a>

<br><br>

<img src="docs/images/preview.png" alt="Seamless Download Manager with a few downloads in the list, the sidebar and the toolbar" width="100%">

</div>

## Install

1. Download `seamless-download-manager-setup-<version>.exe` from the latest release and run it.
2. Pick what you want (start with Windows, Start menu, connect your browsers) and press **Install**. It installs for your account only, so it needs no admin rights.
3. Add the browser extension from the same release. Chromium browsers: unzip `extension-chromium.zip`, open the extensions page, turn on developer mode and choose **Load unpacked**. Zen and Firefox: open `seamless-download-manager.xpi`.

To update, run the newer installer. To remove it, use Settings > Apps, or run the installer again and press Remove. Your downloaded files always stay.

<details>
<summary><b>Run it as a Windhawk mod</b></summary>

<br>

The same engine runs inside [Windhawk](https://windhawk.net) as the **Seamless Download Manager** mod, with no separate app in the tray. Install it from [Seamless Workshop](https://github.com/DavidHiFi/seamless-workshop): open the Workshop, find Seamless Download Manager under Tools and press Install. The Workshop also sets up the engine it needs.

The mod and the app share one download list and one browser link, and only one of them runs at a time.

</details>

## Features

- Many connections per file, with resume after a stop.
- Queues that run on a schedule, speed limits, per-site rules and sign-ins.
- Video pages through yt-dlp, torrent search, and model or release pages.
- A command line, aria2-compatible RPC and an MCP server for agents.
- Archives unpack themselves, and finished programs get a virus scan.
- Your own browser extension for Chromium, Zen and Firefox.
- A Mocha window with frosted glass, a tray icon and sounds.
- In the Windhawk mod: a finish card, copied links and tray progress.

> [!NOTE]
> New project. It runs on its author's PC every day, but it has not been tested on many others yet. Bug reports help a lot.

> [!IMPORTANT]
> The Zen and Firefox add-on is not signed yet. Chromium browsers load it unpacked. Mozilla signing is planned.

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
<summary><b>Build from source</b></summary>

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

<a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/how%20to%20contribute-f5c2e7?style=for-the-badge&colorA=313244&logo=github&logoColor=cdd6f4" alt="How to contribute" height="32"></a>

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

Most of the code was written with AI coding agents (Claude Code, Codex and OpenCode), with me steering and testing. The app talks to the internet only to download what you add and, when you press **Check for updates**, to read this repo's latest release. It sends nothing else.

<div align="center">

<br>

<img src="https://raw.githubusercontent.com/DavidHiFi/.github/main/assets/mocha-bar.svg" width="100%" height="6" alt="">

<sub>Made by <a href="https://github.com/DavidHiFi">DavidHiFi</a> · <a href="LICENSE">Apache-2.0</a> · Not affiliated with AB Download Manager or its authors. Needs Windows.</sub>

</div>
