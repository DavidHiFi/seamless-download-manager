# Seamless Download Manager

A standalone Rust download manager app (not a Windhawk mod) with a built-in torrent client and torrent search, part of the Seamless family from Seamless Workshop. The Slint app is `app\`, the shared engine is `crates\`, the browser link and installer helper is `host\`, the installer is `setup\`.

## Live files

- Settings: `%LOCALAPPDATA%\SeamlessDownloadManager\settings.json`.
- Search plugins in use: `%LOCALAPPDATA%\SeamlessDownloadManager\search\nova3\`. The shipped copy is `plugins\nova3\`, packed into the program at build time by `crates\sdm-core\build.rs`.

## Rules

- Finish the whole open job list in one turn: while the build waits at the load gate, do every other owed part, and never end the turn on "still queued".
- Build only through `heavy.py run`; exit 75 means retry later, never go round it.
- The running copy holds the single-instance lock: back up, stop the running copy, then swap files.
- Capture the app with PrintWindow off-screen; it starts hidden in the tray and must never be brought to the front.
- Keep the window responding: draw only the rows on screen and never do file, network or plugin work on the window's thread. `app\src\window_tests.rs` must pass before every install.
- Never commit API keys: `jackett.json` and `prowlarr.json` stay out of `plugins\`.

## Notes

- State file: `H:\System Configuration\notes\2026-12-11-sdm-search-state.md`.
- Plan and parts list: `docs\search-plan.md`.
