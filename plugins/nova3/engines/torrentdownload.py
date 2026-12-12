# VERSION: 1.2
# AUTHORS: LightDestory (https://github.com/LightDestory)
# CONTRIBUTORS: YoWhatupGee (https://github.com/YoWhatupGee)

import re
from html import unescape
from time import sleep

from helpers import retrieve_url
from novaprinter import prettyPrinter


class torrentdownload(object):
    url = "https://www.torrentdownload.info"
    name = "TorrentDownload"
    supported_categories = {
        "all": "",
        "anime": "anime",
        "books": "books",
        "games": "games",
        "movies": "movies",
        "music": "music",
        "software": "applications",
        "tv": "tv",
    }
    max_pages = 10
    # Delay between page requests, the site throttles aggressive crawling
    page_delay = 1

    trackers = (
        "&tr=udp%3A%2F%2Ftracker.torrent.eu.org%3A451%2Fannounce"
        "&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce"
        "&tr=udp%3A%2F%2Fopen.demonii.com%3A1337%2Fannounce"
        "&tr=udp%3A%2F%2Fopen.stealth.si%3A80%2Fannounce"
        "&tr=udp%3A%2F%2Fexodus.desync.com%3A6969%2Fannounce"
        "&tr=udp%3A%2F%2Ftracker.birkenwald.de%3A6969%2Fannounce"
        "&tr=udp%3A%2F%2Fexplodie.org%3A6969%2Fannounce"
    )

    class HTMLParser:
        # A result row always starts with "<tr><td" (sponsored rows carry a bgcolor attribute)
        row_re = re.compile(r"<tr><td.+?tt-name.+?</tr>")
        # Cells are matched individually so that an unexpected value in one of them
        # cannot silently discard the whole row
        torrent_re = re.compile(
            r'href="/(?P<hash>[0-9A-Fa-f]{40})/(?P<slug>[^"]*)">(?P<name>.*?)</a>'
            r'(?:\s*<span class="smallish">\s*(?:&raquo;|»)\s*(?P<cat>[^<]*)</span>)?'
            r'.*?<td class="tdnormal">[^<]*</td>'
            r'\s*<td class="tdnormal">(?P<size>[^<]*)</td>'
            r'\s*<td class="tdseed">(?P<seeds>[^<]*)</td>'
            r'\s*<td class="tdleech">(?P<leech>[^<]*)</td>'
        )
        tag_re = re.compile(r"<[^>]+>")
        # "1 - 50 of 1,740 for ..." in the results table header
        total_re = re.compile(r"<h1>[\d,]+ - [\d,]+ of ([\d,]+) for")
        # The site labels rows with its own category names
        category_rules = (
            ("anime", ("anime",)),
            ("books", ("book",)),
            ("movies", ("movie",)),
            ("tv", ("tv", "television")),
            ("music", ("music", "audio", "lossless")),
            ("games", ("game", "xbox", "playstation")),
            ("software", ("applic", "software")),
        )

        def __init__(self, engine):
            self.engine = engine
            self.seen = set()
            self.printed = 0
            self.total = None
            self.pageResSize = 0

        def feed(self, html, category="all"):
            self.pageResSize = 0
            total = self.total_re.search(html)
            if total:
                self.total = int(total.group(1).replace(",", ""))
            for row in self.row_re.findall(html):
                torrent = self.torrent_re.search(row)
                if not torrent:
                    continue
                self.pageResSize += 1
                info_hash = torrent.group("hash").lower()
                # The same torrent can show up on several pages
                if info_hash in self.seen:
                    continue
                self.seen.add(info_hash)
                if not self.__matches(torrent.group("cat"), category):
                    continue
                desc_link = "{0}/{1}/{2}".format(
                    self.engine.url, torrent.group("hash"), torrent.group("slug")
                )
                prettyPrinter({
                    "link": "magnet:?xt=urn:btih:{0}&dn={1}{2}".format(
                        info_hash, torrent.group("slug"), self.engine.trackers
                    ),
                    "name": self.__clean(torrent.group("name")),
                    "size": torrent.group("size").replace(",", "").strip(),
                    "seeds": self.__count(torrent.group("seeds")),
                    "leech": self.__count(torrent.group("leech")),
                    "engine_url": self.engine.url,
                    "desc_link": desc_link,
                })
                self.printed += 1

        def __clean(self, name):
            return unescape(self.tag_re.sub("", name)).strip()

        def __count(self, value):
            value = value.replace(",", "").strip()
            return value if value.isdigit() else "-1"

        def __matches(self, label, category):
            if category == "all":
                return True
            if not label:
                return False
            label = label.lower()
            for name, needles in self.category_rules:
                if any(needle in label for needle in needles):
                    return name == category
            return False

    def download_torrent(self, download_url):
        # Results are magnet links, qBittorrent handles them without a temporary file
        print(download_url + " " + download_url)

    # Local change 2026-12-11: the search pages now sit behind a Cloudflare check (HTTP 403,
    # FlareSolverr times out on it), but the site's RSS feed is open. It gives one page of up to
    # about 50 results with size, seeds and peers, and no category labels.
    feed_item_re = re.compile(r"<item>(.*?)</item>", re.S)
    feed_field_re = {
        "title": re.compile(r"<title>(.*?)</title>", re.S),
        "link": re.compile(r"<link>(.*?)</link>", re.S),
        "date": re.compile(r"<pubDate>(.*?)</pubDate>", re.S),
        "desc": re.compile(r"<description>(.*?)</description>", re.S),
    }
    feed_desc_re = re.compile(
        r"Size:\s*(?P<size>[\d.,]+\s*[KMGTP]?i?B).*?Seeds:\s*(?P<seeds>[\d,]+).*?"
        r"Peers:\s*(?P<leech>[\d,]+).*?Hash:\s*(?P<hash>[0-9A-Fa-f]{40})", re.S | re.I)

    def search_feed(self, what):
        from email.utils import parsedate_to_datetime
        from urllib.parse import quote
        xml = retrieve_url("{0}/feed?q={1}".format(self.url, what))
        for item in self.feed_item_re.findall(xml):
            fields = {k: (r.search(item).group(1).strip() if r.search(item) else "")
                      for k, r in self.feed_field_re.items()}
            m = self.feed_desc_re.search(unescape(fields["desc"]))
            if not m:
                continue
            name = unescape(re.sub(r"<!\[CDATA\[|\]\]>", "", fields["title"]))
            try:
                pub_date = int(parsedate_to_datetime(fields["date"]).timestamp())
            except Exception:
                pub_date = -1
            prettyPrinter({
                "link": "magnet:?xt=urn:btih:{0}&dn={1}{2}".format(
                    m.group("hash").lower(), quote(name), self.trackers),
                "name": name,
                "size": m.group("size").replace(",", ""),
                "seeds": m.group("seeds").replace(",", ""),
                "leech": m.group("leech").replace(",", ""),
                "engine_url": self.url,
                "desc_link": unescape(fields["link"]) or "-1",
                "pub_date": pub_date,
            })

    def search(self, what, cat="all"):
        what = what.replace("%20", "+")
        parser = self.HTMLParser(self)
        for currPage in range(1, self.max_pages + 1):
            url = "{0}/search?q={1}&p={2}".format(self.url, what, currPage)
            # Collapse the whitespace so that the row patterns can rely on a single layout
            try:
                html = re.sub(r"\s+", " ", retrieve_url(url)).strip()
            except Exception:
                html = ""
            if currPage == 1 and "tt-name" not in html:
                # Blocked or changed: use the open RSS feed instead
                self.search_feed(what)
                return
            parser.feed(html, cat)
            if parser.pageResSize <= 0:
                break
            if parser.total is not None and len(parser.seen) >= parser.total:
                break
            sleep(self.page_delay)
