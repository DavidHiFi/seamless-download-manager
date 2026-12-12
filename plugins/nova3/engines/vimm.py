# VERSION: 2.0
# AUTHORS: agent (Warden), for the owner's qBittorrent
#
# Vimm's Lair search plugin.
#
# Search: the result list comes live from vimm.net. Each game's own page sits
# behind a Cloudflare check, so a helper (..\..\vimm\session.py, run with the
# user's Python, which has patchright) passes it once in a hidden browser and
# saves the session. This plugin then reads every result's page with that
# session to show the real size, upload date and whether it can be downloaded.
# Page details are cached, so repeat searches are instant.
#
# Download: the file comes straight from Vimm's download server into
# qBittorrent's default save folder, then a matching .torrent is built so
# qBittorrent adds the game already complete.
#
# Settings: %LOCALAPPDATA%\qBittorrent\vimm\settings.json (every key optional;
# delete the file to reset). See DEFAULTS below for each key.

import concurrent.futures
import hashlib
import html as htmllib
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone

from novaprinter import prettyPrinter

BASE = 'https://vimm.net'
HOME = os.path.join(os.environ.get('LOCALAPPDATA', ''), 'qBittorrent', 'vimm')
SETTINGS_FILE = os.path.join(HOME, 'settings.json')
SESSION_FILE = os.path.join(HOME, 'session.json')
CACHE_FILE = os.path.join(HOME, 'cache.json')
LOG_FILE = os.path.join(HOME, 'plugin.log')
TORRENT_DIR = os.path.join(os.environ.get('LOCALAPPDATA', ''), 'qBittorrent', 'vimm-torrents')
QB_INI = os.path.join(os.environ.get('APPDATA', ''), 'qBittorrent', 'qBittorrent.ini')

DEFAULTS = {
    'look_up_details': True,          # read each result's page for size, date and availability
    'lookup_threads': 1,              # pages read at once (Vimm serves ~1 page per 2 s; more trips a 1-minute block)
    'lookup_time_limit_seconds': 600, # stop reading pages after this; the rest show without size
    'show_unavailable': True,         # list games Vimm can't serve (marked "not downloadable")
    'seeds_when_available': 1,        # what the seeds column shows for a game you can download
    'cache_days': 30,                 # how long page details are kept
    'max_results': 300,
    'save_folder': '',                # empty = qBittorrent's default save folder
    'download_timeout_seconds': 300,
    'queue_wait_minutes': 120,        # how long a download waits for the one before it
    'notify': True,                   # Windows notice when a Vimm download starts, ends or fails  # gap with no data before a download is given up
    'helper_python': os.path.join(os.environ.get('LOCALAPPDATA', ''), 'Programs', 'Python',
                                  'Python313', 'pythonw.exe'),
    'user_agent': ('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 '
                   '(KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36'),
    'system_names': {
        'X360-D': 'Xbox 360 Digital', 'Xbox360': 'Xbox 360', 'Xbox': 'Xbox', 'PS1': 'PS1',
        'PS2': 'PS2', 'PS3': 'PS3', 'PSP': 'PSP', 'WiiU': 'Wii U', 'WiiWare': 'WiiWare',
        'GameCube': 'GameCube', 'N64': 'N64', 'NES': 'NES', 'SNES': 'SNES', 'GB': 'Game Boy',
        'GBC': 'Game Boy Color', 'GBA': 'Game Boy Advance', 'DS': 'DS', 'DSi': 'DSi',
        '3DS': '3DS', 'N3DS': 'New 3DS', 'Genesis': 'Mega Drive', 'SMS': 'Master System',
        'GG': 'Game Gear', 'Saturn': 'Saturn', 'Dreamcast': 'Dreamcast', 'SegaCD': 'Mega CD',
        '32X': '32X', 'TG16': 'PC Engine', 'TGCD': 'PC Engine CD', 'VB': 'Virtual Boy',
    },
}


def _settings():
    s = json.loads(json.dumps(DEFAULTS))
    try:
        with open(SETTINGS_FILE, encoding='utf-8') as f:
            user = json.load(f)
        for k, v in user.items():
            if k == 'system_names' and isinstance(v, dict):
                s[k].update(v)
            elif k in s:
                s[k] = v
    except (OSError, ValueError):
        pass
    return s


def _log(msg):
    try:
        os.makedirs(HOME, exist_ok=True)
        with open(LOG_FILE, 'a', encoding='utf-8') as f:
            f.write(time.strftime('%Y-%m-%d %H:%M:%S ') + msg + '\n')
    except OSError:
        pass


class _Session:
    """Plain web requests that reuse the browser's passed check."""

    SLOW_DOWN = '\x00slow-down'  # Vimm said too many requests (HTTP 429)
    retry_after = 60.0

    def __init__(self, s):
        self.s = s
        self.lock = threading.Lock()
        self.refreshed_at = 0.0
        self.data = self._load()

    def _load(self):
        try:
            with open(SESSION_FILE, encoding='utf-8') as f:
                return json.load(f)
        except (OSError, ValueError):
            return {}

    def headers(self, referer=None):
        h = {'User-Agent': self.data.get('user_agent') or self.s['user_agent'],
             'Accept': 'text/html,application/xhtml+xml,*/*;q=0.8',
             'Accept-Language': 'en-US,en;q=0.9'}
        if self.data.get('cookie'):
            h['Cookie'] = self.data['cookie']
        if referer:
            h['Referer'] = referer
        return h

    def refresh(self, seen_at):
        """Pass the check again. Threads that hit the check together share one refresh."""
        with self.lock:
            if self.refreshed_at > seen_at:
                return bool(self.data.get('cookie'))
            helper = os.path.join(HOME, 'session.py')
            py = self.s['helper_python']
            if not (os.path.isfile(helper) and os.path.isfile(py)):
                _log(f'cannot refresh session: missing {helper if not os.path.isfile(helper) else py}')
                self.refreshed_at = time.time()
                return False
            try:
                rc = subprocess.run([py, helper], timeout=90, creationflags=0x08000000,
                                    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                    stderr=subprocess.DEVNULL).returncode
            except (OSError, subprocess.TimeoutExpired) as e:
                _log(f'session helper failed: {e!r}')
                rc = 1
            self.data = self._load()
            self.refreshed_at = time.time()
            if rc != 0:
                _log(f'session helper exit {rc}')
            return rc == 0

    def page(self, url, referer=None, timeout=30):
        """A game page, passing the check again once if Vimm asks."""
        for attempt in (1, 2):
            asked = time.time()
            text = self.get(url, referer, timeout)
            if text is None or text == self.SLOW_DOWN:
                return text
            if 'cf-turnstile' in text and 'name="mediaId"' not in text:
                if attempt == 1 and self.refresh(asked):
                    continue
                return None
            return text
        return None

    def get(self, url, referer=None, timeout=30):
        for attempt in (1, 2, 3):
            try:
                req = urllib.request.Request(url, headers=self.headers(referer))
                with urllib.request.urlopen(req, timeout=timeout) as r:
                    return r.read().decode('utf-8', 'replace')
            except urllib.error.HTTPError as e:
                if e.code == 404:
                    # Vimm answers the check page with 404
                    try:
                        return e.read().decode('utf-8', 'replace')
                    except OSError:
                        return None
                if e.code == 429:
                    try:
                        self.retry_after = float(e.headers.get('Retry-After') or 60)
                    except ValueError:
                        self.retry_after = 60.0
                    return self.SLOW_DOWN
                if e.code == 503 and attempt < 3:
                    time.sleep(3 * attempt)
                    continue
                _log(f'HTTP {e.code} for {url}')
                return None
            except (urllib.error.URLError, OSError) as e:
                if attempt < 3:
                    time.sleep(1)
                    continue
                _log(f'fetch failed for {url}: {e}')
                return None
        return None


class _Cache:
    def __init__(self, days):
        self.max_age = days * 86400
        self.lock = threading.Lock()
        self.dirty = False
        try:
            with open(CACHE_FILE, encoding='utf-8') as f:
                self.data = json.load(f)
        except (OSError, ValueError):
            self.data = {}

    def get(self, gid):
        item = self.data.get(gid)
        if item and time.time() - item.get('t', 0) < self.max_age:
            return item
        return None

    def put(self, gid, item):
        item['t'] = time.time()
        with self.lock:
            self.data[gid] = item
            self.dirty = True

    def save(self):
        with self.lock:
            if not self.dirty:
                return
            snapshot = dict(self.data)
            self.dirty = False
        try:
            os.makedirs(HOME, exist_ok=True)
            tmp = CACHE_FILE + '.tmp'
            with open(tmp, 'w', encoding='utf-8') as f:
                json.dump(snapshot, f)
            os.replace(tmp, CACHE_FILE)
        except OSError:
            pass


def _notify(title, body, enabled=True):
    """A Windows notice, shown with no window and no focus change. Never fails the caller."""
    if not enabled:
        return
    def q(t):
        return "'" + str(t).replace("'", "''") + "'"
    ps = (
        "[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]>$null;"
        "$t=[Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02);"
        f"$x=$t.GetElementsByTagName('text');$x.Item(0).InnerText={q(title)};$x.Item(1).InnerText={q(body)};"
        "$n=[Windows.UI.Notifications.ToastNotification]::new($t);"
        "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier("
        "'{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show($n)")
    try:
        subprocess.Popen(['powershell.exe', '-NoProfile', '-NonInteractive', '-WindowStyle', 'Hidden',
                          '-Command', ps], creationflags=0x08000000, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except OSError:
        pass


def _parent_alive():
    """False once the program that started this download (qBittorrent) has closed."""
    import ctypes
    ppid = os.getppid()
    k32 = ctypes.windll.kernel32
    h = k32.OpenProcess(0x1000, False, ppid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        return False
    code = ctypes.c_ulong()
    ok = k32.GetExitCodeProcess(h, ctypes.byref(code))
    k32.CloseHandle(h)
    return bool(ok) and code.value == 259  # STILL_ACTIVE


class _FileLock:
    """Cross-process lock. wait=0 tries once; otherwise waits up to `wait` seconds,
    and stops waiting at once if the program that started it has closed."""

    def __init__(self, path, wait=0):
        self.path = path
        self.wait = wait
        self.f = None

    def __enter__(self):
        import msvcrt
        os.makedirs(os.path.dirname(self.path), exist_ok=True)
        self.f = open(self.path, 'a+b')
        end = time.time() + self.wait
        while True:
            try:
                self.f.seek(0)
                msvcrt.locking(self.f.fileno(), msvcrt.LK_NBLCK, 1)
                return self
            except OSError:
                if time.time() > end or not _parent_alive():
                    self.f.close()
                    raise
                time.sleep(2)

    def __exit__(self, *exc):
        import msvcrt
        try:
            self.f.seek(0)
            msvcrt.locking(self.f.fileno(), msvcrt.LK_UNLCK, 1)
        except OSError:
            pass
        self.f.close()


def _parse_game(text):
    """mediaId, size in bytes, upload date and availability from a game page."""
    form = re.search(r'<form action="([^"]*)" method="POST" id="dl[-_]form"(.*?)</form>', text, re.S)
    media_id = None
    action = '//dl3.vimm.net/'
    has_button = False
    if form:
        action = form.group(1) or action
        m = re.search(r'name="mediaId" value="(\d+)"', form.group(2))
        media_id = m.group(1) if m else None
        has_button = '<button' in form.group(2) or 'type="submit"' in form.group(2)
    size = -1
    date = -1
    m = re.search(r'(?:let|var|const)\s+allMedia\s*=\s*(\[.*?\]);', text, re.S)
    if m:
        try:
            media = json.loads(m.group(1))
            first = next((x for x in media if str(x.get('ID')) == str(media_id)), media[0] if media else None)
            if first:
                if str(first.get('Zipped', '0')).isdigit() and int(first['Zipped']) > 0:
                    size = int(first['Zipped']) * 1024
                d = (first.get('GoodDate') or {}).get('date')
                if d:
                    date = int(datetime.strptime(d[:19], '%Y-%m-%d %H:%M:%S')
                               .replace(tzinfo=timezone.utc).timestamp())
        except (ValueError, TypeError, KeyError, StopIteration):
            pass
    if size < 0:
        m = re.search(r'id="dl_size">([\d.,]+)\s*([KMGT]?B)<', text)
        if m:
            mult = {'B': 1, 'KB': 1024, 'MB': 1024 ** 2, 'GB': 1024 ** 3, 'TB': 1024 ** 4}[m.group(2)]
            size = int(float(m.group(1).replace(',', '')) * mult)
    blocked = bool(re.search(r'unavailable at the request', text, re.I))
    upload_shown = bool(re.search(r'<tr id="upload-row"(?![^>]*display:\s*none)', text))
    available = bool(media_id) and has_button and not blocked and not upload_shown
    reason = ''
    if not available:
        reason = 'removed at the publisher\'s request' if blocked else 'not on Vimm\'s server'
    t = re.search(r'<title>(?:The Vault:\s*)?([^<]+)</title>', text)
    title = htmllib.unescape(t.group(1)).strip() if t else ''
    return {'media_id': media_id, 'action': action, 'size': size, 'date': date,
            'available': available, 'reason': reason, 'title': title}


class vimm(object):
    url = BASE + '/vault'
    name = "Vimm's Lair"
    supported_categories = {'all': ''}

    def __init__(self):
        self.s = _settings()

    # ---- search ----

    def search(self, what, cat='all'):
        session = _Session(self.s)
        query = urllib.parse.quote(urllib.parse.unquote(what))
        listing = session.get(f'{self.url}/?p=list&q={query}', referer=BASE + '/vault/')
        if not listing:
            return
        rows = list(self._rows(listing))[: int(self.s['max_results'])]
        if not (self.s['look_up_details'] and rows):
            for r in rows:
                self._print(r, None)
            return
        cache = _Cache(float(self.s['cache_days']))
        todo = []
        for r in rows:  # details already known show at once
            d = cache.get(r['gid'])
            if d:
                if d.get('title') != r['name']:
                    d['title'] = r['name']  # the tidy result name, for the download notice
                    cache.dirty = True
                self._print(r, d)
            else:
                todo.append(r)
        if todo:
            self._look_up(session, cache, todo)
        cache.save()

    def _print(self, r, d):
        name, seeds, size, date = r['name'], -1, -1, -1
        if d:
            size, date = d['size'], d['date']
            if d['available']:
                seeds = int(self.s['seeds_when_available'])
            else:
                if not self.s['show_unavailable']:
                    return
                name += f" [not downloadable: {d['reason']}]"
                seeds = 0
        prettyPrinter({'link': r['link'], 'name': name, 'size': f'{size} B' if size >= 0 else -1,
                       'seeds': seeds, 'leech': 0 if d else -1, 'engine_url': self.url,
                       'desc_link': r['link'], 'pub_date': date})

    def _look_up(self, session, cache, todo):
        """Read game pages a few at a time and show each result as soon as it is known.
        Vimm serves about one page per second per visitor; more at once gets a
        one-minute block, so every thread waits out a block together."""
        deadline = time.time() + float(self.s['lookup_time_limit_seconds'])
        pause = {'until': 0.0}
        plock = threading.Lock()
        out_lock = threading.Lock()
        missed = []
        done = [0]

        def one(r):
            gid = r['gid']
            info = None
            while time.time() < deadline:
                wait = pause['until'] - time.time()
                if wait > 0:
                    time.sleep(min(wait, max(0.0, deadline - time.time())))
                    continue
                text = session.page(f'{BASE}/vault/{gid}', referer=BASE + '/vault/')
                if text == _Session.SLOW_DOWN:
                    with plock:
                        if pause['until'] < time.time():
                            _log(f'Vimm asked to slow down; waiting {session.retry_after:.0f}s')
                        pause['until'] = max(pause['until'], time.time() + session.retry_after)
                    continue
                if text and ('name="mediaId"' in text or 'allMedia' in text):
                    info = _parse_game(text)
                    info['title'] = r['name']
                    cache.put(gid, info)
                break
            with out_lock:
                if info:
                    self._print(r, info)
                    done[0] += 1
                    if done[0] % 10 == 0:
                        cache.save()  # keep progress if the search is stopped
                else:
                    missed.append(r)

        # one page first, so a needed check pass happens once, not in every thread
        one(todo[0])
        rest = todo[1:]
        if rest:
            with concurrent.futures.ThreadPoolExecutor(max(1, int(self.s['lookup_threads']))) as ex:
                list(ex.map(one, rest))
        for r in missed:
            self._print(r, None)
        if missed:
            _log(f'{len(missed)} of {len(todo)} looked-up results shown without details')

    def _rows(self, text):
        names = self.s['system_names']
        for tr in re.findall(r'<tr[^>]*>.*?</tr>', text, re.S):
            m = re.search(r'<a href="/vault/(\d+)"[^>]*>(.*?)</a>', tr, re.S)
            if not m:
                continue
            gid, title = m.group(1), self._text(m.group(2))
            sysm = re.search(r'<td[^>]*>([A-Za-z0-9 \-]+?)</td>', tr)
            system = sysm.group(1).strip() if sysm else ''
            system = names.get(system, system)
            regions = re.findall(r'class="flag" title="([^"]+)"', tr)
            badges = re.findall(r'title="(Unlicensed|Prototype|Beta|Demo)"', tr)
            name = f'[{system}] {title}' if system else title
            if regions:
                name += f' ({", ".join(dict.fromkeys(regions))})'
            for b in badges:
                name += f' ({b})'
            yield {'gid': gid, 'name': name, 'link': f'{BASE}/vault/{gid}'}

    @staticmethod
    def _text(fragment):
        txt = re.sub(r'<[^>]+>', '', fragment)
        return re.sub(r'\s+', ' ', htmllib.unescape(txt)).strip()

    # ---- download ----

    def download_torrent(self, url, referer=None):
        m = re.search(r'/vault/(\d+)', url or '')
        if not m:
            self._fail(f'not a Vimm game page: {url}')
        gid = m.group(1)
        page_url = f'{BASE}/vault/{gid}'
        session = _Session(self.s)
        # A second click on the same game while it is queued or downloading is dropped.
        try:
            game_lock = _FileLock(os.path.join(HOME, f'game-{gid}.lock')).__enter__()
        except OSError:
            self._fail('this game is already downloading or waiting its turn')
        try:
            self._download_queued(session, gid, page_url, url)
        finally:
            game_lock.__exit__()

    def _download_queued(self, session, gid, page_url, url):
        # Vimm serves one download at a time per visitor: every Vimm download waits its turn
        # here, for a limited time, and gives up if qBittorrent closes meanwhile.
        try:
            queue = _FileLock(os.path.join(HOME, 'download.lock'),
                              wait=60 * float(self.s['queue_wait_minutes'])).__enter__()
        except OSError:
            self._fail('gave up waiting for the Vimm download before this one')
        try:
            info = self._game_info(session, gid, page_url)
            if not info['available']:
                self._fail(f"this game is not downloadable: {info['reason']}")
            size = info.get('size', -1)
            nice = f'{size / 1024 ** 3:.1f} GB' if size >= 1024 ** 3 else f'{max(size, 0) / 1024 ** 2:.0f} MB'
            _notify("Vimm's Lair download started", f'{info.get('title') or 'Game ' + gid} ({nice}). It shows in Transfers when it finishes.',
                    self.s['notify'])
            path = self._download(session, info, page_url)
            print(f'{self._make_torrent(path)} {url}')
            _notify("Vimm's Lair download finished", os.path.basename(path), self.s['notify'])
        finally:
            queue.__exit__()

    def _game_info(self, session, gid, page_url):
        """What search already learned, else the page itself (waiting out a slow-down)."""
        cache = _Cache(float(self.s['cache_days']))
        cached = cache.get(gid)
        if cached and cached.get('available') and cached.get('media_id'):
            return cached
        for _ in range(3):
            text = session.page(page_url, referer=BASE + '/vault/')
            if text == _Session.SLOW_DOWN:
                time.sleep(min(session.retry_after, 90))
                continue
            if text and ('name="mediaId"' in text or 'allMedia' in text):
                info = _parse_game(text)
                cache.put(gid, info)
                cache.save()
                return info
            break
        if cached and cached.get('media_id'):
            return cached
        self._fail('could not open the game page right now; try again in a minute')

    def _download(self, session, info, page_url):
        save_dir = self.s['save_folder'] or self._qb_save_dir()
        os.makedirs(save_dir, exist_ok=True)
        action = info.get('action') or '//dl3.vimm.net/'
        if action.startswith('//'):
            action = 'https:' + action
        hosts = [action] + [h for h in ('https://dl3.vimm.net/', 'https://dl2.vimm.net/') if h != action]
        last = None
        for host in hosts:
            dl_url = host.rstrip('/') + '/?' + urllib.parse.urlencode({'mediaId': info['media_id']})
            for attempt in (1, 2):
                try:
                    req = urllib.request.Request(dl_url, headers=session.headers(page_url))
                    with urllib.request.urlopen(req, timeout=float(self.s['download_timeout_seconds'])) as resp:
                        if 'html' in resp.headers.get('Content-Type', '').lower():
                            raise IOError('the download server sent a web page instead of the file')
                        name = self._filename(resp.headers.get('Content-Disposition', ''), info['media_id'])
                        target = os.path.join(save_dir, name)
                        total = int(resp.headers.get('Content-Length') or -1)
                        if os.path.isfile(target) and total > 0 and os.path.getsize(target) == total:
                            return target  # already downloaded
                        tmp = target + '.vimm-part'
                        with open(tmp, 'wb') as f:
                            shutil.copyfileobj(resp, f, 1 << 20)
                    got = os.path.getsize(tmp)
                    if got == 0 or (total > 0 and got != total):
                        raise IOError(f'download stopped early ({got} of {total} bytes)')
                    os.replace(tmp, target)
                    return target
                except urllib.error.HTTPError as e:
                    last = f'HTTP {e.code} from {host}'
                    if e.code == 429 and attempt == 1:
                        time.sleep(65)
                        continue
                    break
                except Exception as e:  # noqa: BLE001 - must not crash qBittorrent's runner
                    last = str(e)
                    if attempt == 1:
                        continue
                    break
        self._fail(f'download failed: {last}')

    @staticmethod
    def _filename(disposition, media_id):
        m = re.search(r"filename\*=UTF-8''([^;]+)", disposition or '')
        name = urllib.parse.unquote(m.group(1)) if m else None
        if not name:
            m = re.search(r'filename="?([^";]+)"?', disposition or '')
            name = m.group(1) if m else f'vimm-{media_id}.bin'
        name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', '_', os.path.basename(name.strip())).strip(' .')
        return name[:150] or f'vimm-{media_id}.bin'

    @staticmethod
    def _qb_save_dir():
        try:
            with open(QB_INI, encoding='utf-8', errors='replace') as f:
                m = re.search(r'(?m)^Session\\DefaultSavePath=(.*)$', f.read())
            if m:
                path = m.group(1).strip().replace('\\\\', '\\')
                if os.path.isdir(path):
                    return path
        except OSError:
            pass
        return os.path.join(os.path.expanduser('~'), 'Downloads')

    # ---- torrent building ----

    def _make_torrent(self, path):
        os.makedirs(TORRENT_DIR, exist_ok=True)
        name = os.path.basename(path)
        size = os.path.getsize(path)
        piece_len = 16 * 1024
        while size / piece_len > 2000 and piece_len < 16 * 1024 * 1024:
            piece_len *= 2
        pieces = bytearray()
        with open(path, 'rb') as f:
            while True:
                chunk = f.read(piece_len)
                if not chunk:
                    break
                pieces += hashlib.sha1(chunk).digest()
        info = {b'name': name.encode('utf-8'), b'length': size, b'piece length': piece_len,
                b'pieces': bytes(pieces), b'private': 0}
        torrent = {b'announce': b'udp://tracker.opentrackr.org:1337/announce',
                   b'comment': "Downloaded from Vimm's Lair by the search plugin".encode('utf-8'),
                   b'created by': b'vimm search plugin', b'info': info}
        out = os.path.join(TORRENT_DIR, os.path.splitext(name)[0][:150] + '.torrent')
        with open(out, 'wb') as f:
            f.write(self._bencode(torrent))
        return out

    @staticmethod
    def _bencode(data):
        if isinstance(data, int):
            return b'i' + str(data).encode() + b'e'
        if isinstance(data, bytes):
            return str(len(data)).encode() + b':' + data
        if isinstance(data, str):
            return vimm._bencode(data.encode('utf-8'))
        if isinstance(data, list):
            return b'l' + b''.join(vimm._bencode(x) for x in data) + b'e'
        if isinstance(data, dict):
            items = sorted((k if isinstance(k, bytes) else k.encode('utf-8'), v) for k, v in data.items())
            return b'd' + b''.join(vimm._bencode(k) + vimm._bencode(v) for k, v in items) + b'e'
        raise TypeError(f'cannot bencode {type(data)}')


    def _fail(self, message):
        _notify("Vimm's Lair download failed", message, self.s.get('notify', True))
        _log('download: ' + message)
        print(f"Vimm's Lair: {message}", file=sys.stderr)
        sys.exit(1)
