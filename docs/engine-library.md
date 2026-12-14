# The engine library (`seamless_download_core.dll`)

The standalone app links the same Rust download engine directly. This library form lets other Seamless apps host the engine in their own process.
Built by `crates/sdm-ffi`. 64-bit only. Each GitHub release ships it as
`seamless_download_core-<version>.dll` next to the installer.

## C functions

```c
int   sdm_start(const wchar_t* data_dir);  // null = %LOCALAPPDATA%\SeamlessDownloadManager
char* sdm_call(const char* json_utf8);      // one command in, one reply out
void  sdm_free(char* reply);                // free every reply from sdm_call / sdm_last_error
void  sdm_stop(void);                       // pause downloads, close the browser link, let go
char* sdm_last_error(void);                 // {"error":"..."} after sdm_start returned -1
```

- `sdm_start` returns 0 when running (a second call is a no-op), 1 when the standalone app
  holds the data folder and would not close within 10 seconds, -1 on failure.
- The engine and the standalone app share one lock (`Local\SeamlessDownloadManager`), so only
  one runs. `sdm_start` asks a running app to close first (its `/v1/exit`), then takes over.
- `sdm_start` also starts the browser link (the local API the extension talks to), on the
  port in settings.
- Calls are safe from any thread. They return quickly; slow work (probe, checksum, update
  check, import) returns a job number to poll.
- Never unload the DLL (`FreeLibrary`): its threads may still be finishing. Call `sdm_stop`
  and leave it loaded.
- A bug inside the library never ends the host process: `sdm_call` replies
  `{"error":"the engine hit a bug"}` and `sdm_stop` returns. Each one is written to
  `engine-crash.txt` in the data folder. Build it with `--profile release-dll`, which keeps
  that behavior and a `.pdb` beside the DLL.
- Sounds on finish and fail play from the library itself (at most one every 2 seconds),
  following the settings.

## Replies

Every reply is JSON. Failures are `{"error":"plain sentence"}`. Commands that only act reply
`{"ok":true}`.

## Commands

Each request is an object with `cmd` plus the fields shown.

| cmd | fields | reply |
|---|---|---|
| `version` | | `{"version":"0.2.0"}` |
| `status` | | `api_up`, `api_port`, `api_text`, `data_dir` |
| `poll` | `rev` (optional, last rev seen) | `rev`, `queues_rev`, `settings_rev`, `show`, `exit`, `add_requests` (list of add requests from the browser), `power` (`{queue, action}` or null), `notices` (news since the last poll, below), and `downloads` (full list) only when `rev` differs |
| `list` | | list of downloads |
| `get` | `id` | one download or null |
| `settings` | | the whole settings object |
| `set_settings` | `settings` (only the fields that change) | ok |
| `queues` | | `{queues:[...], active:[ids]}` |
| `save_queue` | `queue` (object; `id` 0 is Main, a new one gets a new id) | `{id}` |
| `delete_queue` / `start_queue` / `stop_queue` | `id` | ok |
| `move_to_queue` | `ids`, `queue` | ok |
| `categories` | | list |
| `save_category` | `category` | `{id}` |
| `delete_category` | `id` | ok |
| `add` | `request` (add request, below) | `{id}` |
| `batch_preview` | `pattern` (with one `*`), `start`, `end`, `padding` ("auto", "none" or a width) | `{count, first, last}` |
| `add_many` | same as `batch_preview`, plus `request` (template) and `start_queue` | `{ids}` |
| `start` | `id` | ok |
| `resume` / `pause` | `ids` | ok |
| `remove` | `ids`, `delete_file` | ok |
| `pause_all` / `resume_all` / `stop_all` | | ok |
| `set_speed_limit` | `id`, `rate` (bytes a second, 0 = none) | ok |
| `probe` | `url`, `headers` (list of `[name, value]`) | `{job}`; result: `final_url`, `file_name`, `total`, `resumable`, `content_type`, `is_web_page`, `needs_auth` |
| `checksum` | `id` or `path`, `kind` (MD5, SHA-1, SHA-256, SHA-512), `expected` (optional) | `{job}`; result: `sum`, `kind`, `matches` (true, false or null) |
| `check_update` | `current` (optional version) | `{job}`; result: `{release:false}` or `{release, tag, url, newer}` |
| `torrent_search` | `query`, `category` (default `"all"`), `plugins` (`"enabled"`, `"all"`, or comma-separated ids) | `{job}`; result: `{hits:[...], statuses:[...]}` |
| `search_download` | `engine_id`, `link` | `{job}`; result: `{link}` (magnet or local `.torrent` path) |
| `search_plugins` | | list of installed nova3 and native plugins (`id, name, version, url, categories, enabled, kind, has_download`) |
| `search_plugin_toggle` | `id`, `enabled` | ok |
| `search_plugin_install` | `source` (local `.py` path or URL) | plugin info (or `{job}` for URL) |
| `search_plugin_remove` | `id` | ok |
| `search_import_qbt` | | `{plugins_copied, rss_copied, ...}` |
| `job` | `job` | `{done:false}` or `{done:true, ok, result}` / `{done:true, ok:false, error}` (read once) |
| `power` | `action` (sleep, hibernate, shutdown, restart) | ok; with `SDM_POWER_DRY_RUN` set, writes `power-dry-run.txt` instead |

### Download (as in `list`)

`id, name, folder, url, size, downloaded, status, error, speed, eta_secs, date_added,
date_finished, queue_id, category_id, connections, speed_limit`. `status` is one of
`added, queued, downloading, paused, completed, failed, retrying`. Sizes in bytes; `size`,
`eta_secs`, `error` and `date_finished` are null when unknown. Dates in milliseconds since 1970.

### Add request

`url` (required; accepts `http://`, `https://`, `magnet:?`, or a local `.torrent` file path), `kind` (`"Http"`, `"Hls"`, `"Torrent"`, or `"Video"`, auto-detected for magnets and `.torrent` files), `headers`, `referrer`,
`suggested_name`, `folder`, `name`, `queue_id`, `category_id`, `start`, `start_queue`,
`basic_auth` (`[name, password]`), `user_agent`, `threads`, `speed_limit`, `again` (true downloads a link even when the same file already finished and is still on disk). Leave out what
you do not set.

### Notices

Each poll hands over the news since the last one, at most 20, oldest first: `{id, kind, name, path, text}`.

The kinds are:

| kind | when | `path` |
|---|---|---|
| `done` | a download finished | the file |
| `unpacked` | an archive finished and unpacked | the folder it unpacked into |
| `threat` | Windows Security flagged the finished file | the file |
| `already` | an added link was skipped because the file is already there | the file |
| `nospace` | a download stopped before its drive went under the free-space floor | the folder |
| `failed` | a download stopped with an error | the folder |

`text` is a plain sentence for the user and may be empty.

### Polling

Poll about four times a second while the window is open and once a second while hidden.
Pass the last `rev`; the download list only comes back when something changed. When
`queues_rev` or `settings_rev` moved, fetch `queues` or `settings` again.
