# VERSION: 1.5
# AUTHORS: LightDestory (https://github.com/LightDestory)
# CONTRIBUTORS: YoWhatupGee (https://github.com/YoWhatupGee)

import re
import urllib.parse

from html import unescape

from helpers import retrieve_url
from novaprinter import prettyPrinter

# Local change 2026-12-11: the site's search returns "Nothing Found!" whenever the query holds
# a common short word ("call of duty", "the witcher"), so those words are left out of the query.
STOP_WORDS = {"a", "an", "and", "at", "by", "for", "from", "in", "is", "of", "on", "or",
              "the", "to", "with"}


def _count(value):
    # Local change 2026-12-11: counts over 999 show as "1k" / "1.2k"; the old pattern dropped those rows.
    value = value.replace(",", "").strip().lower()
    mult = 1000 if value.endswith("k") else 1000000 if value.endswith("m") else 1
    try:
        return str(int(float(value.rstrip("km")) * mult))
    except ValueError:
        return "-1"


class pirateiro(object):
    url = "https://pirateiro.io/"
    name = "Pirateiro"
    supported_categories = {
        "all": "0",
        "anime": "2",
        "games": "3",
        "movies": "1",
        "music": "4",
        "software": "6",
        "tv": "5",
    }
    max_pages = 10

    class HTMLParser:
        def __init__(self, url):
            self.url = url
            self.noTorrents = False

        def feed(self, html):
            self.noTorrents = False
            torrents = self.__findTorrents(html)
            resultSize = len(torrents)
            if resultSize == 0:
                self.noTorrents = True
                return
            for torrent in range(resultSize):
                data = {
                    "link": torrents[torrent][0],
                    "name": torrents[torrent][1],
                    "size": torrents[torrent][2],
                    "seeds": torrents[torrent][3],
                    "leech": torrents[torrent][4],
                    "engine_url": self.url,
                    "desc_link": torrents[torrent][5],
                }
                prettyPrinter(data)

        def __findTorrents(self, html):
            torrents = []
            # The site renders the same results twice, as a table and as a mobile
            # list, so the search is limited to the table rows to avoid duplicates
            for row in re.findall(r"<tr[^>]*>(?:(?!</tr>).)*?</tr>", html):
                a = re.search(
                    r"<a href=\"([^\"]*?/torrent/\d+)\"><h6[^>]*>(.*?)</h6></a>"
                    r".*?btn-seed-home[^>]*>([\d.,]+[kKmM]?)</span>"
                    r".*?btn-leech-home[^>]*>([\d.,]+[kKmM]?)</span>",
                    row,
                )
                if a:
                    torrents.append(
                        [a.group(1), unescape(a.group(2)), -1, _count(a.group(3)),
                         _count(a.group(4)), a.group(1)]
                    )
            return torrents

    def download_torrent(self, info):
        torrent_page = retrieve_url(urllib.parse.unquote(info))
        magnet_match = re.search(r"\"(magnet:.*?)\"", torrent_page)
        if magnet_match and magnet_match.groups():
            print("{0} {1}".format(magnet_match.groups()[0], info))
        else:
            dl_link = re.search(
                r"<a class=\"btn-down\".+?href=\"(.+?)\".+>.+?</a>",
                torrent_page.replace("	", "").replace("\n", "").replace("\r", ""),
            )
            if dl_link and dl_link.groups():
                self.download_torrent(
                    dl_link.groups()[0].replace("kickasstorrents", "katcr")
                )
            else:
                raise Exception("Error, please fill a bug report!")

    def search(self, what, cat="all"):
        words = urllib.parse.unquote(what.replace("+", " ")).split()
        kept = [w for w in words if w.lower() not in STOP_WORDS] or words
        what = "+".join(urllib.parse.quote(w) for w in kept)
        parser = self.HTMLParser(self.url)
        cat_str = (
            ""
            if cat == "all"
            else "&category={0}".format(self.supported_categories[cat])
        )
        for currPage in range(1, self.max_pages):
            url = "{0}search?query={1}&page={2}{3}".format(
                self.url, what, currPage, cat_str
            )
            html = re.sub(r"\s+", " ", retrieve_url(url)).strip()
            parser.feed(html)
            if parser.noTorrents:
                break
