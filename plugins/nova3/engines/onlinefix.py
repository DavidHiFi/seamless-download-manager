#VERSION: 1.0
# AUTHORS: caiocinel, Bioux1

import json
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


class onlinefix(object):
    url = 'https://online-fix.me/'
    name = 'Online-Fix'
    supported_categories = {'all': ''}

    def search(self, what, cat='all'):
        search_url = 'https://hydralinks.cloud/sources/onlinefix.json'

        response = fetch_source(search_url)
        response_json = json.loads(response)

        what = unquote(what)
        search_terms = what.lower().split()

        rows = []
        for result in response_json['downloads']:
            # Local change 2026-12-11: every search word must be in the title (was: any word,
            # so 'call of duty' matched every title containing 'of').
            if all(term in result['title'].lower() for term in search_terms):
                rows.append({'link': self.download_link(result),
                             'name': result['title'],
                             'size': str(result.get('fileSize') or -1).strip(),
                             'seeds': '-1',
                             'leech': '-1',
                             'engine_url': self.url,
                             'desc_link': '-1'})
        # Local change 2026-12-11: real seed/leech numbers from a quick tracker scrape
        # (nova3\tracker_scrape.py). Missing file or any failure leaves -1.
        try:
            import tracker_scrape
            tracker_scrape.fill_counts(rows)
        except Exception:
            pass
        for res in rows:
            prettyPrinter(res)

    def download_link(self, result):
            return result['uris'][0]
