# VERSION: 1.3
# AUTHORS: Bioux

import json
from datetime import datetime, timezone
from urllib.parse import unquote
from helpers import retrieve_url
from novaprinter import prettyPrinter


def fetch_source(search_url):
    # Local change 2026-10-24: hydralinks.cloud sits behind a Cloudflare check (403 to plain
    # requests), so fetch through the local FlareSolverr and cache the list for 6 hours.
    import html, os, re, tempfile, time, urllib.request
    cache = os.path.join(tempfile.gettempdir(), 'qbt-' + search_url.rsplit('/', 1)[-1])
    if os.path.exists(cache) and time.time() - os.path.getmtime(cache) < 6 * 3600:
        with open(cache, encoding='utf-8') as f:
            return f.read()
    body = json.dumps({'cmd': 'request.get', 'url': search_url, 'maxTimeout': 90000}).encode()
    req = urllib.request.Request(os.environ.get('SDM_FLARESOLVERR_URL', 'http://127.0.0.1:8191/v1'), body, {'Content-Type': 'application/json'})
    page = json.loads(urllib.request.urlopen(req, timeout=120).read())['solution']['response']
    m = re.search(r'<pre[^>]*>(.*)</pre>', page, re.S)
    text = html.unescape(m.group(1) if m else page)
    json.loads(text)
    with open(cache, 'w', encoding='utf-8') as f:
        f.write(text)
    return text


def parse_date(value):
    # Local change 2026-12-11: some entries carry 'N/A' or other odd dates; never crash on them.
    for fmt in ("%Y-%m-%dT%H:%M:%S.%fZ", "%Y-%m-%dT%H:%M:%SZ", "%Y-%m-%d"):
        try:
            return int(datetime.strptime(str(value), fmt).replace(tzinfo=timezone.utc).timestamp())
        except (TypeError, ValueError):
            pass
    return -1


def add_counts(rows):
    # Local change 2026-12-11: real seed/leech numbers from a quick tracker scrape (nova3\tracker_scrape.py).
    # Missing file or any failure leaves -1.
    try:
        import tracker_scrape
        tracker_scrape.fill_counts(rows)
    except Exception:
        pass


ALIASES = {'gta': 'grand theft auto', 'cod': 'call of duty', 'rdr': 'red dead redemption',
           'botw': 'breath of the wild', 'totk': 'tears of the kingdom', 'ff': 'final fantasy',
           're': 'resident evil', 'ac': "assassin's creed", 'nfs': 'need for speed', 'gow': 'god of war'}
ROMAN = {'1': 'i', '2': 'ii', '3': 'iii', '4': 'iv', '5': 'v', '6': 'vi', '7': 'vii', '8': 'viii',
         '9': 'ix', '10': 'x', '11': 'xi', '12': 'xii', '13': 'xiii', '14': 'xiv', '15': 'xv', '16': 'xvi'}
UNROMAN = {v: k for k, v in ROMAN.items()}


def _words(text):
    import re
    return re.sub(r"[^a-z0-9]+", " ", text.lower().replace("'", "")).split()


def title_matches(title, what):
    # Local change 2026-12-04: every search word must match a word in the title (was: any word),
    # with short names (gta) and numbers (6 = VI) understood both ways.
    import re
    title = re.sub(r'\bv?\d+(?:\.\d+)+\S*|\bbuild\s*\d+|\bmulti\d+|\(from [^)]*\)', ' ', title, flags=re.I)
    words = _words(title)
    joined = ' ' + ' '.join(words) + ' '
    for term in _words(what):
        options = {term}
        if term in ALIASES:
            options.add(' '.join(_words(ALIASES[term])))
        if term in ROMAN:
            options.add(ROMAN[term])
        if term in UNROMAN:
            options.add(UNROMAN[term])
        if not any((' ' + o + ' ') in joined or (len(o) > 3 and ' ' + o in joined) for o in options):
            return False
    return True


class fitgirl_repacks(object):
    url = 'https://fitgirl-repacks.site/'
    name = 'FitGirl Repacks'
    supported_categories = {'all': ''}

    def search(self, what, cat='all'):
        search_url = 'https://hydralinks.cloud/sources/fitgirl.json'

        response = fetch_source(search_url)
        response_json = json.loads(response)

        what = unquote(what)
        search_terms = what.lower().split()

        rows = []
        for result in response_json['downloads']:
            if title_matches(unquote(result['title']), what):
                rows.append({'link': self.download_link(result),
                             'name': unquote(result['title']),
                             'size': str(result.get('fileSize') or -1).strip(),
                             'seeds': '-1',
                             'leech': '-1',
                             'engine_url': self.url,
                             'desc_link': '-1',
                             'pub_date': parse_date(result.get('uploadDate'))})
        add_counts(rows)
        for res in rows:
            prettyPrinter(res)

    def download_link(self, result):
            return result['uris'][0]
