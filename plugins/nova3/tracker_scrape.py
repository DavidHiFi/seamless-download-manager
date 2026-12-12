# Shared tracker scrape for local search plugins (added 2026-12-11).
# Lives in the nova3 root, not engines\, so qBittorrent does not load it as an engine.
# Asks public trackers how many seeds and leechers each torrent has.
# Standard library only. Every failure is swallowed: callers get no entry and keep -1.

import base64
import os
import random
import re
import socket
import struct
import threading
import time
import urllib.parse
import urllib.request

# Each tracker is tried in parallel; the highest count seen for a torrent wins.
UDP_TRACKERS = [
    ('tracker.opentrackr.org', 1337),
    ('open.stealth.si', 80),
    ('tracker.torrent.eu.org', 451),
]
BATCH = 70          # opentrackr answers up to about 74 hashes per scrape
TIME_LIMIT = float(os.environ.get('QBT_SCRAPE_SECONDS', '5'))

_BTIH_RE = re.compile(r'urn:btih:([0-9A-Za-z]{32,40})', re.I)


def info_hash(link):
    """40-char lowercase hex info hash from a magnet link (hex or base32 form), or None."""
    m = _BTIH_RE.search(link or '')
    if not m:
        return None
    h = m.group(1)
    if len(h) == 40 and re.fullmatch(r'[0-9A-Fa-f]{40}', h):
        return h.lower()
    if len(h) == 32:
        try:
            return base64.b32decode(h.upper()).hex()
        except Exception:
            return None
    return None


def _merge(results, lock, found):
    with lock:
        for h, (s, l) in found.items():
            old = results.get(h)
            if old is None or s > old[0]:
                results[h] = (s, l)


def _udp_scrape(host, port, hashes, deadline):
    found = {}
    try:
        addr = socket.getaddrinfo(host, port, socket.AF_INET, socket.SOCK_DGRAM)[0][4]
    except Exception:
        return found
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        def ask(packet, tid, min_len):
            for wait in (1.5, 2.5):
                left = deadline - time.time()
                if left <= 0.05:
                    return None
                sock.settimeout(min(wait, left))
                try:
                    sock.sendto(packet, addr)
                    while True:
                        data = sock.recv(8192)
                        if len(data) >= min_len and struct.unpack('>I', data[4:8])[0] == tid:
                            return data
                except (socket.timeout, OSError):
                    continue
            return None

        tid = random.getrandbits(32)
        reply = ask(struct.pack('>QII', 0x41727101980, 0, tid), tid, 16)
        if not reply or struct.unpack('>I', reply[:4])[0] != 0:
            return found
        conn = reply[8:16]
        for i in range(0, len(hashes), BATCH):
            part = hashes[i:i + BATCH]
            tid = random.getrandbits(32)
            packet = conn + struct.pack('>II', 2, tid) + b''.join(bytes.fromhex(h) for h in part)
            reply = ask(packet, tid, 8)
            if not reply or struct.unpack('>I', reply[:4])[0] != 2:
                break
            body = reply[8:]
            for n, h in enumerate(part):
                chunk = body[n * 12:n * 12 + 12]
                if len(chunk) < 12:
                    break
                seeds, _done, leech = struct.unpack('>III', chunk)
                found[h] = (seeds, leech)
    finally:
        sock.close()
    return found


def _bdecode(data, i=0):
    c = data[i:i + 1]
    if c == b'i':
        end = data.index(b'e', i)
        return int(data[i + 1:end]), end + 1
    if c in (b'l', b'd'):
        i += 1
        items = []
        while data[i:i + 1] != b'e':
            v, i = _bdecode(data, i)
            items.append(v)
        if c == b'l':
            return items, i + 1
        return dict(zip(items[::2], items[1::2])), i + 1
    colon = data.index(b':', i)
    n = int(data[i:colon])
    return data[colon + 1:colon + 1 + n], colon + 1 + n


def _http_scrape(announce, hashes, deadline):
    found = {}
    url = announce.replace('/announce', '/scrape')
    for i in range(0, len(hashes), BATCH):
        left = deadline - time.time()
        if left <= 0.1:
            break
        part = hashes[i:i + BATCH]
        query = '&'.join('info_hash=' + urllib.parse.quote(bytes.fromhex(h), safe='') for h in part)
        try:
            req = urllib.request.Request(url + ('&' if '?' in url else '?') + query,
                                         headers={'User-Agent': 'qBittorrent/5.0'})
            with urllib.request.urlopen(req, timeout=left) as r:
                files = _bdecode(r.read())[0].get(b'files', {})
        except Exception:
            break
        for raw, stats in files.items():
            if isinstance(stats, dict):
                found[raw.hex()] = (int(stats.get(b'complete', 0)), int(stats.get(b'incomplete', 0)))
    return found


def scrape(hashes, trackers=None, time_limit=None):
    """Return {hex_hash: (seeds, leechers)} for the hashes any tracker answered for.

    trackers: list of (host, port) for UDP, or 'http://.../announce' strings. Default: UDP_TRACKERS.
    Never raises; never runs longer than time_limit seconds (default 5).
    """
    try:
        hashes = sorted({h.lower() for h in hashes if h and len(h) == 40})
        if not hashes:
            return {}
        deadline = time.time() + (TIME_LIMIT if time_limit is None else time_limit)
        results, lock, threads = {}, threading.Lock(), []

        def run(t):
            try:
                if isinstance(t, str):
                    found = _http_scrape(t, hashes, deadline)
                else:
                    found = _udp_scrape(t[0], t[1], hashes, deadline)
                _merge(results, lock, found)
            except Exception:
                pass

        for t in (trackers or UDP_TRACKERS):
            th = threading.Thread(target=run, args=(t,), daemon=True)
            th.start()
            threads.append(th)
        for th in threads:
            th.join(max(0, deadline - time.time()) + 0.2)
        with lock:
            return dict(results)
    except Exception:
        return {}


def fill_counts(rows, trackers=None, time_limit=None):
    """Set 'seeds'/'leech' on result dicts in place from a scrape of their magnet links.

    Rows may carry '_hash' to skip magnet parsing. Rows with no answer keep their values.
    """
    try:
        by_hash = {}
        for row in rows:
            h = row.get('_hash') or info_hash(str(row.get('link', '')))
            if h:
                by_hash.setdefault(h, []).append(row)
        counts = scrape(list(by_hash), trackers, time_limit)
        for h, (s, l) in counts.items():
            for row in by_hash.get(h, []):
                row['seeds'] = s
                row['leech'] = l
    except Exception:
        pass
    for row in rows:
        row.pop('_hash', None)
    return rows
