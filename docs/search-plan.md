# Seamless Download Manager: qBittorrent Search & Torrent Parity Plan

Prepared 2026-12-11 from:
- SDM audit: `H:\System Configuration\notes\2026-12-11-sdm-search-audit.md`
- qBittorrent search spec: `H:\System Configuration\notes\2026-12-11-qbittorrent-search-spec.md`
- Owner choices: `H:\System Configuration\notes\2026-12-11-sdm-search-state.md`

## Goal
Make qBittorrent redundant by giving Seamless Download Manager (both the Windhawk mod and the Slint app) full torrent parity and a complete Search tab that runs every qBittorrent `nova3` Python plugin unchanged alongside native Rust Prowlarr and Jackett clients, sharing one settings file, one plugin store, and one torrent engine.

## Architecture Decisions (Confirmed)
1. **Plugin runtime:** Run qBittorrent `nova3` Python plugins unchanged via an SDM-managed free python.org 3.13/3.14 embeddable zip (`python.exe -I -Xutf8=1`, launched with `CREATE_NO_WINDOW`). Native Rust clients for Prowlarr and Jackett (using API keys stored securely, never logged). Import all 26 existing plugins from `%LOCALAPPDATA%\qBittorrent\nova3\engines` (keeping `bitsearch` off and preserving the 7 locally edited plugins + `tracker_scrape.py`, `helpers.py` magnet-redirect/retry fixes, and `novaprinter.py` NSFW filter). Keep `vimm`'s Cloudflare helper pointing to the full Python 3.13 install.
2. **Both UIs:** Add the Search tab and Search Plugins manager to both the Windhawk mod (`seamless-download-manager.wh.cpp`) and the Slint app (`app/ui/app.slint` + `app/src/main.rs`), backed by the same `sdm-core` + `sdm-engine` + `sdm-ffi` commands and shared `%LOCALAPPDATA%\SeamlessDownloadManager\settings.json`.
3. **Full torrent parity:** Carry over the owner's qBittorrent setup:
   - Default save path: `D:\Custom Downloads\qBittorrent Downloads`
   - Incomplete folder: `D:\Custom Downloads\qBittorrent Downloads\Incomplete`
   - Seeding rules: `GlobalMaxRatio = 0` -> Remove torrent (keep files)
   - Listening port: `7776`
   - Discord notification on torrent add (AutoRun equivalent)
   - Categories & RSS feeds (import from `%APPDATA%\qBittorrent\rss\feeds.json` and `download_rules.json`)

## Complete Parts List

### Phase 1: Core Torrent Engine & Bug Fixes (`sdm-core`, `sdm-engine`, `sdm-ffi`)
- [ ] **Fix magnet & `.torrent` intake (Audit faults 1–3, 16):** Allow `magnet:?` links and local `.torrent` file paths when `kind == Torrent` in `crates/sdm-core/src/manager.rs`, `app/src/main.rs`, and `seamless-download-manager.wh.cpp` (`Add_Submit`, `ClipboardLink`).
- [ ] **Shared librqbit Session (Audit fault 6):** Replace per-download `Session` creation in `crates/sdm-engine/src/torrent.rs` with one shared engine-owned `Session` (configurable listening port `7776`, incomplete folder, final save path move on completion).
- [ ] **Seeding, limits, and state (Audit faults 4, 5, 15):**
  - Seeding settings: enable/disable seeding, max ratio (default `0.0`), max seeding time, action on limit (`Pause` or `RemoveKeepFiles`).
  - Global and per-torrent download/upload speed limits wired to librqbit.
  - Real peer, seed, leecher, connection, and upload stats reported in progress snapshots.
  - Configurable metadata wait timeout (default 120s) with retry.
  - Sequential download toggle and per-file selection for multi-file torrents.
- [ ] **Categories, RSS feeds, and Discord add hook:**
  - Torrent categories with per-category save paths.
  - Background RSS poller importing `feeds.json` + `download_rules.json` with regex auto-download rules and poll interval setting.
  - Configurable post-add hook / Discord webhook notification (matching qBittorrent AutoRun).

### Phase 2: Search Engine & Plugin Runner (`sdm-core`, `sdm-engine`, `sdm-ffi`)
- [ ] **Embeddable Python manager:** Download/extract free python.org embeddable zip into `%LOCALAPPDATA%\SeamlessDownloadManager\python` on first use (or use configured custom path), always spawned with `CREATE_NO_WINDOW`.
- [ ] **Nova3 plugin runner (`crates/sdm-core/src/search_plugins.rs`):**
  - Mirror `%LOCALAPPDATA%\SeamlessDownloadManager\search\nova3` with `nova2.py`, `nova2dl.py`, `novaprinter.py` (with NSFW filter toggle), `helpers.py` (with magnet-redirect + 429/5xx retry), `tracker_scrape.py`, and `engines\`.
  - One-click import from `%LOCALAPPDATA%\qBittorrent\nova3\engines` (copies all 26 plugins, preserves disabled state for `bitsearch`, imports `prowlarr.json` / `jackett.json` / `rutor.json`, protects locally edited plugins from accidental upstream overwrite).
  - `--capabilities` discovery, live streaming stdout parser (6-field minimum, URL-decoded names, `-1` -> unknown), per-plugin status (answered/empty/error/helper-offline), search-wide and per-plugin timeouts, clean process-tree cancel on stop.
  - `nova2dl` wrapper with deduplication, lock timeout, and visible error reporting (fixing the orphaned Vimm process bug).
  - Never log `apikey=` query parameters or API keys.
- [ ] **Native Rust Prowlarr & Jackett clients:** Direct Torznab/API search with configurable URL, API key, indexer selection, timeout, and max results, merging cleanly with nova3 results and deduplicating by info-hash (Audit fault 9).
- [ ] **Background FFI commands (`crates/sdm-ffi/src/lib.rs` & `docs/engine-library.md`, Audit faults 7, 8, 13):**
  - `search_start` (returns job id; streams partial hits + per-site status via `job` poll)
  - `search_stop` (cancels job & kills child Python tree)
  - `search_download` (resolves non-magnet via `nova2dl` or adds magnet directly)
  - `search_plugins_list`, `search_plugin_toggle`, `search_plugin_install` (file/URL), `search_plugin_remove`, `search_plugin_update`, `search_import_qbt`

### Phase 3: Settings Parity (Shared `settings.json`, Mod + App)
- [ ] **Settings struct (`crates/sdm-core/src/settings.rs`):** Add `search` and `torrent` sections with sensible defaults and reset-to-default:
  - Search: enabled plugins, default category, results cap, per-site timeout, search-wide timeout, NSFW filter on/off, hide zero-seeders, remember tabs/history, history limit (0–99, default 50), Python path (auto/custom), Vimm helper Python path, Prowlarr/Jackett URLs + API keys, FlareSolverr URL.
  - Torrents: default save path, incomplete folder on/off + path, listening port, seeding on/off, max ratio, max time, limit action, global upload/download limits, metadata timeout, sequential default, Discord notify on add, RSS poll interval.
- [ ] **Close existing settings gaps (Audit fault 14):** Expose all missing settings in both the mod (`Set_MakeFields` + new "Torrents & Search" page) and the Slint app (`SettingsPage`).

### Phase 4: Search Tab & Plugin Manager UI (Windhawk Mod + Slint App)
- [ ] **Windhawk mod (`seamless-download-manager.wh.cpp`):**
  - Fix sidebar id ranges (10,000 spacing, Audit fault 18) and pointer-aware mouse wheel scrolling (Audit fault 17).
  - Add `Search` sidebar item and `MainWin` page mode (`List | Search`).
  - Search bar (Ctrl+F, Enter to search, Escape to stop, query history dropdown), category picker (9 categories), plugin scope picker (Only enabled / All / Select… / single plugin), multi-tab search bar with tab states (searching/done/empty/error/stopped) and close/re-search menu.
  - Filter strip: text filter (wildcard/regex), names-only toggle, min/max seeds, min/max leechers, min/max size with units, live result count, per-site status pill.
  - Results table: Name, Size, Seeds, Leechers, Engine, Date (plus hidden Link/Description), sortable by any column, visited-row styling, double-click / Enter to download, right-click menu (Download, Copy magnet/link, Copy hash, Copy name, Open description page).
  - Search Plugins manager form: list all plugins with version/status/enabled toggle, Install (file/URL), Check for updates (skipping local edits unless confirmed), Import from qBittorrent, Uninstall.
  - All visual states (rest, hover, pressed, checked, disabled, empty, loading, error) following `rice`.
- [ ] **Slint app (`app/ui/app.slint` & `app/src/main.rs`):**
  - Upgrade `TorrentsPage` to match the mod's full Search tab (tabs, filters, 6 columns + sort, context actions, per-site status, stop button).
  - Add Search Plugins management sheet/page and RSS feeds view.

### Phase 5: Build, Verify & Cutover (After Owner Is Off Game)
- [ ] Build Rust workspace and Windhawk mod via `heavy.py` load gate.
- [ ] Automated unit & integration tests (magnet intake, nova3 protocol parsing, NSFW filter, deduplication, Prowlarr/Jackett native client, API key redaction).
- [ ] Live verification on both Slint app and Windhawk mod: search across enabled plugins (including Prowlarr and Vimm), filter, sort, double-click download, verify incomplete -> complete move, ratio-0 remove keeping files, and settings persistence across restart.
- [ ] Ask owner once (3 options) whether to remove qBittorrent and clean up its startup task/leftovers.
