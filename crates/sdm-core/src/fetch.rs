//! Model and release fetching: turn a Hugging Face repo page or a GitHub release page
//! into the plain files it offers, with sizes and checksums where the service gives
//! them, so the app can add the picks to the download list and prove what landed.

use serde::{Deserialize, Serialize};

const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

#[derive(Clone, Debug, Serialize)]
pub struct RemoteFile {
    pub name: String,
    pub url: String,
    /// Bytes, 0 when the service did not say.
    pub size: u64,
    /// Hex digest ("sha256" when it came from an lfs pointer or GitHub's digest field).
    pub digest: Option<String>,
}

/// Where a link points. The app shows this next to each result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FetchSource {
    HuggingFace,
    GitHub,
}

fn client() -> Result<reqwest::Client, anyhow::Error> {
    Ok(reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36")
        .connect_timeout(TIMEOUT)
        .timeout(TIMEOUT)
        .build()?)
}

/// Ask the service behind the link what it offers. Model repos list their files;
/// release pages list their assets. A single-file link lists just that file.
pub async fn discover(url: &str) -> Result<(FetchSource, Vec<RemoteFile>), anyhow::Error> {
    let parsed = url::Url::parse(url.trim()).map_err(|_| anyhow::anyhow!("that is not a link we can read"))?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    match host.as_str() {
        "huggingface.co" => {
            let hf = HfPage::parse(&parsed).ok_or_else(|| anyhow::anyhow!("that is not a Hugging Face model or file link"))?;
            Ok((FetchSource::HuggingFace, hf.list().await?))
        }
        "github.com" | "www.github.com" => {
            let gh = GhPage::parse(&parsed).ok_or_else(|| anyhow::anyhow!("that is not a GitHub release link"))?;
            Ok((FetchSource::GitHub, gh.list().await?))
        }
        other => Err(anyhow::anyhow!("{other} is not a page we can list; paste the file link itself to download it")),
    }
}

// ---- Hugging Face ----

/// A parsed Hugging Face link: who owns the repo, which branch, and whether the link
/// was for one file or a folder of them.
struct HfPage {
    owner: String,
    repo: String,
    branch: String,
    /// Only files under this path, when the link was a tree or blob link.
    folder: Option<String>,
    /// The link was one file; list only it.
    single: Option<String>,
}

impl HfPage {
    fn parse(url: &url::Url) -> Option<HfPage> {
        let segs: Vec<String> = url.path().split('/').filter(|s| !s.is_empty()).map(str::to_string).collect();
        // huggingface.co/{owner}/{repo}[/tree|blob|resolve/{branch}[/{path...}]]
        if segs.len() < 2 {
            return None;
        }
        let mut page = HfPage { owner: segs[0].clone(), repo: segs[1].clone(), branch: "main".into(), folder: None, single: None };
        if segs.len() >= 3 {
            match segs[2].as_str() {
                "tree" | "blob" | "resolve" => {
                    if segs.len() < 4 {
                        return None;
                    }
                    page.branch = segs[3].clone();
                    if segs.len() > 4 {
                        let path = segs[4..].join("/");
                        if segs[2] == "blob" || segs[2] == "resolve" {
                            page.single = Some(path.clone());
                        }
                        page.folder = Some(path);
                    }
                }
                _ => return None, // dataset pages, discussions and so on are not file listings
            }
        }
        Some(page)
    }

    async fn list(&self) -> Result<Vec<RemoteFile>, anyhow::Error> {
        let http = client()?;
        let api = format!("https://huggingface.co/api/models/{}/{}/tree/{}?recursive=true", self.owner, self.repo, self.branch);
        let items: Vec<HfTreeItem> = http.get(&api).send().await?.error_for_status()?.json().await?;
        let mut out = Vec::new();
        for item in items {
            if item.item_type != "file" {
                continue;
            }
            if let Some(single) = &self.single
                && item.path != *single
            {
                continue;
            }
            if let Some(folder) = &self.folder {
                let inside = item.path == *folder || item.path.starts_with(&format!("{folder}/"));
                if !inside {
                    continue;
                }
            }
            let digest = item.lfs.as_ref().map(|l| l.oid.clone()).filter(|d| !d.is_empty());
            out.push(RemoteFile {
                name: item.path.rsplit('/').next().unwrap_or(&item.path).to_string(),
                url: format!("https://huggingface.co/{}/{}/resolve/{}/{}", self.owner, self.repo, self.branch, item.path),
                size: item.size.unwrap_or(item.lfs.as_ref().map_or(0, |l| l.size)),
                digest,
            });
        }
        Ok(out)
    }
}

#[derive(Deserialize)]
struct HfTreeItem {
    #[serde(rename = "type")]
    item_type: String,
    path: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    lfs: Option<HfLfs>,
}

#[derive(Deserialize)]
struct HfLfs {
    #[serde(default)]
    oid: String,
    #[serde(default)]
    size: u64,
}

// ---- GitHub releases ----

/// A parsed GitHub release link: the repo and which release to ask for.
struct GhPage {
    owner: String,
    repo: String,
    tag: Option<String>,
}

impl GhPage {
    fn parse(url: &url::Url) -> Option<GhPage> {
        let segs: Vec<String> = url.path().split('/').filter(|s| !s.is_empty()).map(str::to_string).collect();
        // github.com/{owner}/{repo}[/releases[/tag/{tag}|latest]]
        if segs.len() < 2 {
            return None;
        }
        let mut page = GhPage { owner: segs[0].clone(), repo: segs[1].clone(), tag: None };
        if segs.len() >= 3 && segs[2] != "releases" {
            return None; // code trees, file blobs and other pages are not release listings
        }
        if segs.len() >= 4 {
            match segs[3].as_str() {
                "tag" if segs.len() >= 5 => page.tag = Some(segs[4..].join("/")),
                "latest" => {}
                _ => return None,
            }
        }
        Some(page)
    }

    async fn list(&self) -> Result<Vec<RemoteFile>, anyhow::Error> {
        let http = client()?;
        let api = match &self.tag {
            Some(tag) => format!("https://api.github.com/repos/{}/{}/releases/tags/{}", self.owner, self.repo, tag),
            None => format!("https://api.github.com/repos/{}/{}/releases/latest", self.owner, self.repo),
        };
        let release: GhRelease = http
            .get(&api)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(release
            .assets
            .into_iter()
            .filter(|a| !a.browser_download_url.is_empty())
            .map(|a| RemoteFile {
                digest: a.digest.and_then(|d| d.strip_prefix("sha256:").map(str::to_string)),
                name: a.name,
                url: a.browser_download_url,
                size: a.size,
            })
            .collect())
    }
}

#[derive(Deserialize)]
struct GhRelease {
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hf_links_parse() {
        let repo = HfPage::parse(&url::Url::parse("https://huggingface.co/meta-llama/Llama-3-8B").unwrap()).unwrap();
        assert_eq!((repo.owner.as_str(), repo.branch.as_str(), repo.single.as_deref()), ("meta-llama", "main", None));
        let sub = HfPage::parse(&url::Url::parse("https://huggingface.co/o/r/tree/v2/weights/").unwrap()).unwrap();
        assert_eq!(sub.branch, "v2");
        assert_eq!(sub.folder.as_deref(), Some("weights"));
        let file = HfPage::parse(&url::Url::parse("https://huggingface.co/o/r/blob/main/model.safetensors").unwrap()).unwrap();
        assert_eq!(file.single.as_deref(), Some("model.safetensors"));
        assert!(HfPage::parse(&url::Url::parse("https://huggingface.co/just-a-page").unwrap()).is_none());
    }

    #[test]
    fn gh_links_parse() {
        let latest = GhPage::parse(&url::Url::parse("https://github.com/yt-dlp/yt-dlp/releases/latest").unwrap()).unwrap();
        assert!(latest.tag.is_none());
        let tag = GhPage::parse(&url::Url::parse("https://github.com/o/r/releases/tag/v1.2.3").unwrap()).unwrap();
        assert_eq!(tag.tag.as_deref(), Some("v1.2.3"));
        let repo = GhPage::parse(&url::Url::parse("https://github.com/o/r").unwrap()).unwrap();
        assert!(repo.tag.is_none());
        assert!(GhPage::parse(&url::Url::parse("https://github.com/o/r/tree/main").unwrap()).is_none());
    }
}
