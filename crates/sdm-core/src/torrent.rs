//! Built-in torrent search: asks public indexers and returns plain results the app
//! can turn into download items in one click. Only public trackers, nothing shady.

use std::time::Duration;

use serde::{Deserialize, Serialize};

const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TorrentCategory {
    Software,
    Audio,
    Video,
    Games,
    Other,
}

impl TorrentCategory {
    fn parse(text: &str) -> TorrentCategory {
        let t = text.to_ascii_lowercase();
        if t.contains("software") || t.contains("application") || t.contains("pc") && t.contains("iso") {
            TorrentCategory::Software
        } else if t.contains("audio") || t.contains("music") {
            TorrentCategory::Audio
        } else if t.contains("games") {
            TorrentCategory::Games
        } else if t.contains("anime") || t.contains("movie") || t.contains("tv") || t.contains("video") || t.contains("live action") {
            TorrentCategory::Video
        } else {
            TorrentCategory::Other
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TorrentResult {
    pub name: String,
    /// Ready-to-open magnet link; every source provides or builds one.
    pub magnet: String,
    /// Bytes, 0 when the source did not say.
    pub size: u64,
    pub seeders: u32,
    pub leechers: u32,
    pub category: TorrentCategory,
    /// Which indexer answered, shown to the user.
    pub site: &'static str,
    /// Description page URL, if available.
    pub page: String,
    /// Publish date string, if available.
    pub published: String,
}

fn client() -> Result<reqwest::Client, anyhow::Error> {
    Ok(reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36")
        .connect_timeout(TIMEOUT)
        .timeout(TIMEOUT)
        .build()?)
}

fn magnet(hash: &str, name: &str) -> String {
    let trackers = [
        "udp://tracker.opentrackr.org:1337/announce",
        "udp://open.tracker.cl:1337/announce",
        "udp://tracker.openbittorrent.com:6969/announce",
        "udp://exodus.desync.com:6969/announce",
    ];
    let mut m = format!("magnet:?xt=urn:btih:{}&dn={}", hash, urlencoding(name));
    for t in trackers {
        m.push_str("&tr=");
        m.push_str(&urlencoding(t));
    }
    m
}

fn urlencoding(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Ask every indexer at once, then merge what came back. A source that fails or is
/// slow never blanks the page; its errors are logged and the rest is shown.
pub async fn search(query: &str, category: Option<TorrentCategory>, limit: usize) -> Result<Vec<TorrentResult>, anyhow::Error> {
    let query = query.trim();
    anyhow::ensure!(!query.is_empty(), "type what to look for first");
    let http = client()?;
    let mut jobs = Vec::new();
    jobs.push(("apibay", http.clone(), apibay_url(query, category)));
    for url in yts_urls(query) {
        jobs.push(("yts", http.clone(), url));
    }
    jobs.push(("eztv", http.clone(), eztv_url(query)));
    for (_, url) in nyaa_search_urls(query) {
        jobs.push(("nyaa", http.clone(), url));
    }

    let mut handles = Vec::new();
    for (site, http, url) in jobs {
        let category = category;
        handles.push(tokio::spawn(async move {
            match site {
                "apibay" => apibay(&http, &url).await,
                "yts" => yts(&http, &url).await,
                "eztv" => eztv(&http, &url).await,
                _ => nyaa(&http, &url).await,
            }
            .map(|results| results.into_iter().filter(|r| category.is_none_or(|c| r.category == c)).collect::<Vec<_>>())
        }));
    }

    let mut all = Vec::new();
    for handle in handles {
        match handle.await {
            Ok(Ok(mut list)) => all.append(&mut list),
            Ok(Err(e)) => tracing::debug!("a torrent site did not answer: {e}"),
            Err(e) => tracing::debug!("a torrent search task crashed: {e}"),
        }
    }
    anyhow::ensure!(!all.is_empty(), "no results came back from any site (or they are all unreachable)");
    let mut seen = std::collections::HashSet::new();
    all.retain(|r| {
        let hash = crate::search_plugins::extract_info_hash(&r.magnet);
        let key = if !hash.is_empty() { hash } else { r.magnet.clone() };
        seen.insert(key)
    });
    all.sort_by(|a, b| b.seeders.cmp(&a.seeders).then_with(|| b.size.cmp(&a.size)));
    all.truncate(limit.max(1));
    Ok(all)
}

// ---- APiBay (The Pirate Bay's open API, the general pool) ----

fn apibay_url(query: &str, category: Option<TorrentCategory>) -> String {
    let cat = match category {
        Some(TorrentCategory::Software) => 300,
        Some(TorrentCategory::Audio) => 100,
        Some(TorrentCategory::Video) => 200,
        Some(TorrentCategory::Games) => 400,
        Some(TorrentCategory::Other) => 600,
        None => 0,
    };
    format!("https://apibay.org/q.php?q={}&cat={}", urlencoding(query), cat)
}

#[derive(Deserialize)]
struct ApibayHit {
    #[serde(default)]
    name: String,
    #[serde(default)]
    info_hash: String,
    #[serde(default)]
    seeders: String,
    #[serde(default)]
    leechers: String,
    #[serde(default)]
    size: String,
    #[serde(default)]
    category: String,
}

async fn apibay(http: &reqwest::Client, url: &str) -> Result<Vec<TorrentResult>, anyhow::Error> {
    let text = http.get(url).send().await?.error_for_status()?.text().await?;
    // The API says "No results" in plain text instead of an empty list.
    if !text.trim_start().starts_with('[') {
        return Ok(Vec::new());
    }
    let hits: Vec<ApibayHit> = serde_json::from_str(&text)?;
    let mut out = Vec::new();
    for h in hits {
        if h.info_hash.is_empty() || h.name.is_empty() || h.info_hash.chars().all(|c| c == '0') {
            continue;
        }
        let tpb_cat: u32 = h.category.trim().parse().unwrap_or(0);
        // The adult section stays out of a general search.
        if (500..600).contains(&tpb_cat) {
            continue;
        }
        let category = match tpb_cat / 100 {
            1 => TorrentCategory::Audio,
            2 => TorrentCategory::Video,
            3 => TorrentCategory::Software,
            4 => TorrentCategory::Games,
            _ => TorrentCategory::Other,
        };
        let link = magnet(&h.info_hash, &h.name);
        out.push(TorrentResult {
            name: h.name,
            magnet: link,
            size: h.size.trim().parse().unwrap_or(0),
            seeders: h.seeders.trim().parse().unwrap_or(0),
            leechers: h.leechers.trim().parse().unwrap_or(0),
            category,
            site: "the pirate bay",
            page: String::new(),
            published: String::new(),
        });
    }
    Ok(out)
}

// ---- YTS (movies, video) ----

fn yts_urls(query: &str) -> Vec<String> {
    ["https://yts.mx", "https://yts.bz"]
        .iter()
        .map(|host| format!("{host}/api/v2/list_movies.json?query_term={}&limit=50&sort_by=seeds", urlencoding(query)))
        .collect()
}

#[derive(Deserialize)]
struct YtsResponse {
    data: Option<YtsData>,
}

#[derive(Deserialize)]
struct YtsData {
    movies: Option<Vec<YtsMovie>>,
}

#[derive(Deserialize)]
struct YtsMovie {
    #[serde(default)]
    title_long: String,
    #[serde(default)]
    torrents: Vec<YtsTorrent>,
}

#[derive(Deserialize)]
struct YtsTorrent {
    #[serde(default)]
    hash: String,
    #[serde(default)]
    quality: String,
    #[serde(default)]
    seeds: u32,
    #[serde(default)]
    peers: u32,
    #[serde(default)]
    size: String,
}

async fn yts(http: &reqwest::Client, url: &str) -> Result<Vec<TorrentResult>, anyhow::Error> {
    let resp: YtsResponse = http.get(url).send().await?.error_for_status()?.json().await?;
    let mut out = Vec::new();
    for movie in resp.data.and_then(|d| d.movies).unwrap_or_default() {
        for t in &movie.torrents {
            if t.hash.is_empty() {
                continue;
            }
            let name = if movie.title_long.is_empty() { format!("{} (yts)", t.quality) } else { format!("{} - {}", movie.title_long, t.quality) };
            out.push(TorrentResult {
                name,
                magnet: magnet(&t.hash, &movie.title_long),
                size: parse_size(&t.size),
                seeders: t.seeds,
                leechers: t.peers,
                category: TorrentCategory::Video,
                site: "yts",
                page: String::new(),
                published: String::new(),
            });
        }
    }
    Ok(out)
}

// ---- EZTV (TV shows, video) ----

fn eztv_url(query: &str) -> String {
    format!("https://eztv.re/api/get-torrents?search_string={}&limit=50", urlencoding(query))
}

#[derive(Deserialize)]
struct EztvResponse {
    #[serde(default)]
    torrents: Vec<EztvTorrent>,
}

#[derive(Deserialize)]
struct EztvTorrent {
    #[serde(default)]
    title: String,
    #[serde(default)]
    magnet_uri: String,
    #[serde(default, rename = "seeds")]
    seeders: u32,
    #[serde(default, rename = "peers")]
    leechers: u32,
    #[serde(default, rename = "size_bytes")]
    size_bytes: u64,
}

async fn eztv(http: &reqwest::Client, url: &str) -> Result<Vec<TorrentResult>, anyhow::Error> {
    let resp: EztvResponse = http.get(url).send().await?.error_for_status()?.json().await?;
    Ok(resp
        .torrents
        .into_iter()
        .filter(|t| !t.magnet_uri.is_empty())
        .map(|t| TorrentResult {
            name: t.title,
            magnet: t.magnet_uri,
            size: t.size_bytes,
            seeders: t.seeders,
            leechers: t.leechers,
            category: TorrentCategory::Video,
            site: "eztv",
            page: String::new(),
            published: String::new(),
        })
        .collect())
}

// ---- Nyaa (anime, audio, software, games) ----

fn nyaa_search_urls(query: &str) -> Vec<(TorrentCategory, String)> {
    // One request per category keeps the filter honest: Nyaa's own categories map
    // cleanly onto the app's, and a plain query search would miss the filter.
    [
        ("2_1", TorrentCategory::Audio),
        ("2_3", TorrentCategory::Audio),
        ("3_2", TorrentCategory::Software),
        ("3_3", TorrentCategory::Games),
    ]
    .iter()
    .map(|(code, cat)| {
        (
            *cat,
            format!("https://nyaa.si/?page=rss&c={code}&q={}", urlencoding(query)),
        )
    })
    .collect()
}

async fn nyaa(http: &reqwest::Client, url: &str) -> Result<Vec<TorrentResult>, anyhow::Error> {
    let text = http.get(url).send().await?.error_for_status()?.text().await?;
    Ok(parse_nyaa_rss(&text))
}

/// Pull items out of Nyaa's RSS by hand; the fields it needs never nest.
fn parse_nyaa_rss(text: &str) -> Vec<TorrentResult> {
    let mut out = Vec::new();
    for item in text.split("<item>").skip(1) {
        let tag = |name: &str| -> String {
            let open = format!("<{name}>");
            let close = format!("</{name}>");
            item.split(&open).nth(1).and_then(|rest| rest.split(&close).next()).unwrap_or("").trim().to_string()
        };
        let title = tag("title");
        let link = tag("link");
        let seeders = tag("nyaa:seeders").parse().unwrap_or(0);
        let leechers = tag("nyaa:leechers").parse().unwrap_or(0);
        let size = parse_size(&tag("nyaa:size"));
        let nyaa_category = tag("nyaa:category");
        if title.is_empty() {
            continue;
        }
        let magnet = if link.starts_with("magnet:") {
            link
        } else if let Some(hash) = item.split("<nyaa:infoHash>").nth(1).and_then(|r| r.split("</nyaa:infoHash>").next()) {
            magnet(hash.trim(), &title)
        } else {
            continue;
        };
        out.push(TorrentResult {
            name: decode_entities(&title),
            magnet,
            size,
            seeders,
            leechers,
            category: TorrentCategory::parse(&nyaa_category),
            site: "nyaa",
            page: tag("guid"),
            published: tag("pubDate"),
        });
    }
    out
}

fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

/// "1.4 GiB", "700.00 MB", "2048 bytes" to bytes. 0 when it does not parse.
fn parse_size(text: &str) -> u64 {
    let text = text.trim();
    let (number, unit) = text.split_at(text.find(|c: char| c.is_alphabetic()).unwrap_or(text.len()));
    let value: f64 = number.trim().parse().unwrap_or(0.0);
    let unit_lower = unit.trim().to_ascii_lowercase();
    let mib = if unit_lower.starts_with("gib") || unit_lower.starts_with("gb") {
        1024.0 * 1024.0 * 1024.0
    } else if unit_lower.starts_with("mib") || unit_lower.starts_with("mb") {
        1024.0 * 1024.0
    } else if unit_lower.starts_with("kib") || unit_lower.starts_with("kb") {
        1024.0
    } else {
        1.0
    };
    (value * mib) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nyaa_rss_items_parse() {
        let rss = r#"<rss><channel>
        <item><title>Some &amp; Game</title><link>https://nyaa.si/download/x.torrent</link>
        <nyaa:seeders>42</nyaa:seeders><nyaa:leechers>3</nyaa:leechers>
        <nyaa:infoHash>abcdef0123456789</nyaa:infoHash><nyaa:size>1.4 GiB</nyaa:size>
        <nyaa:category>Games</nyaa:category></item>
        <item><title>Only Magnet</title><link>magnet:?xt=urn:btih:ff</link>
        <nyaa:seeders>7</nyaa:seeders><nyaa:leechers>1</nyaa:leechers>
        <nyaa:size>200.00 MB</nyaa:size><nyaa:category>Software</nyaa:category></item>
        </channel></rss>"#;
        let results = parse_nyaa_rss(rss);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].name, "Some & Game");
        assert_eq!(results[0].seeders, 42);
        assert_eq!(results[0].size, 1_503_238_553);
        assert!(results[0].magnet.starts_with("magnet:?xt=urn:btih:abcdef"));
        assert_eq!(results[1].magnet, "magnet:?xt=urn:btih:ff");
        assert_eq!(results[0].category, TorrentCategory::Games);
    }

    #[test]
    fn sizes_parse() {
        assert_eq!(parse_size("1.4 GiB"), 1_503_238_553);
        assert_eq!(parse_size("512 KiB"), 524_288);
        assert_eq!(parse_size("100 B"), 100);
        assert_eq!(parse_size(""), 0);
    }

    #[test]
    fn magnets_carry_trackers() {
        let m = magnet("abc", "a b");
        assert!(m.starts_with("magnet:?xt=urn:btih:abc&dn=a%20b&tr="));
        assert_eq!(m.matches("&tr=").count(), 4);
    }

    /// Run by hand: `cargo test -p sdm-core -- --ignored --nocapture live_search`.
    /// Needs the internet; proves the indexers still answer in the shapes we parse.
    #[tokio::test]
    #[ignore]
    async fn live_search() {
        let results = search("ubuntu", None, 20).await.expect("search");
        println!("{} results", results.len());
        for r in results.iter().take(5) {
            println!("{:>3} seeds  {:>10}  [{}] {}", r.seeders, r.size, r.site, r.name);
        }
        assert!(!results.is_empty(), "the indexers returned nothing");
        assert!(results.iter().all(|r| r.magnet.starts_with("magnet:?xt=urn:btih:")));
    }
}
