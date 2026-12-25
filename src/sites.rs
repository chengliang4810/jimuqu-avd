use super::*;
use regex::Regex;
use reqwest::{Client, RequestBuilder, Url, header};
use scraper::{Html, Selector};
use std::collections::HashSet;
use tokio::process::Command;
mod artwork;
mod getav;
mod hls;
mod media;
mod metadata;
mod stills;
mod transfer;
pub use metadata::refresh;
pub use transfer::Progress;
pub const JABLE: &str = "https://jable.tv/categories/chinese-subtitle/";
pub const GETAV: &str = "https://getav.co/zh/hot?uc=1&page=1&sort=daily";
const LANGUAGE: &str = "zh-CN,zh;q=0.9,en;q=0.8";
pub fn identify(link: &str) -> Result<(String, &'static str, String)> {
    let u = Url::parse(link)?;
    let (site, prefix) = match u.host_str() {
        Some("jable.tv" | "www.jable.tv") => ("Jable", "/videos/"),
        Some("getav.co" | "getav.net") => ("GetAV", "/zh/videos/"),
        _ => anyhow::bail!("请输入 Jable 或 GetAV 影片详情页地址"),
    };
    let id = u
        .path()
        .trim_end_matches('/')
        .strip_prefix(prefix)
        .unwrap_or("")
        .to_ascii_uppercase();
    ensure!(
        u.scheme() == "https"
            && u.port().is_none()
            && u.username().is_empty()
            && u.password().is_none()
            && Regex::new("^[A-Z0-9][A-Z0-9_-]{1,95}$")?.is_match(&id),
        "影片地址无效"
    );
    Ok((id, site, u.to_string()))
}
fn sel(s: &str) -> Selector {
    Selector::parse(s).unwrap()
}
#[derive(Debug)]
pub struct AccessDenied {
    status: String,
    reason: &'static str,
}
impl std::fmt::Display for AccessDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} · {}", self.status, self.reason)
    }
}
impl std::error::Error for AccessDenied {}

struct Page {
    url: Url,
    status: String,
    html: String,
}

pub struct CatalogLink {
    pub site: &'static str,
    pub url: String,
    pub title: String,
}
pub struct Catalog {
    pub status: String,
    pub links: Vec<CatalogLink>,
    pub page: u32,
    pub has_next: bool,
}

fn site_request(client: &Client, url: &str, page: Option<&str>) -> Result<RequestBuilder> {
    let source = Url::parse(page.unwrap_or(url))?;
    let origin = source.origin().ascii_serialization();
    Ok(client
        .get(url)
        .header(header::ACCEPT, "*/*")
        .header(header::ACCEPT_LANGUAGE, LANGUAGE)
        .header(header::REFERER, page.unwrap_or(&origin))
        .header(header::ORIGIN, origin))
}

async fn page(client: &Client, url: &str) -> Result<Page> {
    let response = site_request(client, url, None)?
        .send()
        .await
        .map_err(|e| e.without_url())?;
    let status = network::status_line(&response);
    let code = response.status();
    let url = response.url().clone();
    let challenge = response
        .headers()
        .get("cf-mitigated")
        .is_some_and(|v| v == "challenge");
    if challenge {
        return Err(AccessDenied {
            status,
            reason: "Cloudflare 要求浏览器验证",
        }
        .into());
    }
    let denied = matches!(code, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN);
    let html = match response.text().await {
        Ok(html) => html,
        Err(_) if denied => String::new(),
        Err(_) => anyhow::bail!("{status} · 读取页面正文失败"),
    };
    let reason = if html.contains("you have been blocked") || html.contains("Attention Required!") {
        Some("站点拦截了请求")
    } else if html.contains("Just a moment...") {
        Some("页面提示需要浏览器验证")
    } else if denied {
        Some("站点拒绝访问")
    } else {
        None
    };
    if let Some(reason) = reason {
        return Err(AccessDenied { status, reason }.into());
    }
    ensure!(code.is_success(), "{status} · 站点请求失败");
    Ok(Page { url, status, html })
}
fn page_number(url: &Url) -> Option<u32> {
    match url.host_str()? {
        "getav.co" | "getav.net" if url.path().trim_end_matches('/') == "/zh/hot" => url
            .query_pairs()
            .find(|(key, _)| key == "page")
            .map_or(Some(1), |(_, n)| n.parse().ok()),
        "jable.tv" | "www.jable.tv" => {
            let tail = url
                .path()
                .strip_prefix("/categories/chinese-subtitle/")?
                .trim_end_matches('/');
            if tail.is_empty() {
                Some(1)
            } else {
                tail.parse().ok()
            }
        }
        _ => None,
    }
}

pub async fn scan(client: &Client, url: &str) -> Result<Catalog> {
    catalog(page(client, url).await?)
}

fn catalog(page: Page) -> Result<Catalog> {
    let doc = Html::parse_document(&page.html);
    let current = page_number(&page.url).unwrap_or(1);
    // 只信任同一分类的页码。下一次请求用已保存的筛选重新构造，不跟随任意外链。
    let has_next = doc
        .select(&sel("a[href]"))
        .filter_map(|a| {
            let url = page.url.join(a.attr("href")?).ok()?;
            if url.origin() != page.url.origin() {
                return None;
            }
            page_number(&url)
        })
        .any(|number| number == current.saturating_add(1));
    let mut seen = std::collections::HashMap::new();
    let mut links: Vec<CatalogLink> = vec![];
    let images = sel("img[alt]");
    let badge = Regex::new(r"^(?:[\p{L}\s·/]{0,12})\d{1,3}:\d{2}(?::\d{2})?$")?;
    for a in doc.select(&sel("a[href*='/videos/']")) {
        let Ok(u) = page.url.join(a.attr("href").unwrap()) else {
            continue;
        };
        let Ok((raw, site, url)) = identify(u.as_str()) else {
            continue;
        };
        let index = *seen.entry((site, raw.clone())).or_insert_with(|| {
            links.push(CatalogLink {
                site,
                url,
                title: String::new(),
            });
            links.len() - 1
        });
        let item = &mut links[index];
        let text = a.text().collect::<Vec<_>>().join(" ");
        let candidates = [
            a.attr("title"),
            a.select(&images).next().and_then(|i| i.attr("alt")),
            Some(&text),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|v| v.chars().any(char::is_alphabetic) && !badge.is_match(v));
        for title in candidates {
            let contains_code = title.to_ascii_uppercase().contains(&raw);
            if item.title.is_empty()
                || (contains_code && !item.title.to_ascii_uppercase().contains(&raw))
            {
                item.title = title.split_whitespace().collect::<Vec<_>>().join(" ");
            }
        }
    }
    let empty = matches!(page.url.host_str(), Some("getav.co" | "getav.net"))
        && doc
            .select(&sel("h3, p"))
            .any(|p| p.text().any(|s| s.trim() == "暂无视频"));
    ensure!(
        !links.is_empty() || empty,
        "{} · 页面未找到影片链接",
        page.status
    );
    Ok(Catalog {
        status: page.status,
        links,
        page: current,
        has_next,
    })
}
#[derive(Default, Serialize, Deserialize)]
struct Movie {
    #[serde(flatten)]
    version: Version,
    bytes: u64,
    duration: u64,
    title: String,
    plot: String,
    date: String,
    studio: String,
    director: String,
    series: Option<String>,
    genres: Vec<String>,
    actors: Vec<String>,
    #[serde(default)]
    actor_slots: Vec<usize>,
    stills: Vec<stills::Still>,
    #[serde(skip)]
    covers: Vec<(String, String)>,
    #[serde(skip)]
    portraits: Vec<(String, String)>,
}
impl Movie {
    fn add_genre(&mut self, raw: &str) {
        let genre = raw.trim().trim_start_matches('#').trim();
        if !genre.is_empty() && !self.genres.iter().any(|g| g == genre) {
            self.genres.push(genre.to_owned());
        }
    }

    // 历史演员可能重复。保留原文件编号，避免后续演员误用前一人的照片。
    fn restore_actors(&mut self, names: Vec<String>, slots: Vec<usize>, dir: &str) {
        for (i, name) in names.iter().enumerate() {
            let slot = slots.get(i).copied().unwrap_or(i);
            let before = self.actors.len();
            self.add_actor(name, String::new(), "");
            if self.actors.len() > before {
                self.actor_slots[before] = slot;
            } else if let Some(j) = self.actors.iter().position(|a| a == Self::actor_name(name)) {
                let current = self.actor_slots[j];
                if !std::path::Path::new(&format!("{dir}/actors/{current}.jpg")).is_file()
                    && std::path::Path::new(&format!("{dir}/actors/{slot}.jpg")).is_file()
                {
                    self.actor_slots[j] = slot;
                }
            }
        }
    }
    fn actor_name(raw: &str) -> &str {
        raw.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{200b}' | '\u{feff}'))
    }
    fn add_actor(&mut self, raw: &str, portrait: String, referer: &str) {
        let name = Self::actor_name(raw);
        if name.is_empty() {
            return;
        }
        let portrait = if portrait.ends_with("/nowprinting.gif") {
            String::new()
        } else {
            portrait
        };
        if let Some(i) = self.actors.iter().position(|n| n == name) {
            if self.portraits[i].0.is_empty() {
                self.portraits[i] = (portrait, referer.to_string());
            }
            return;
        }
        self.actor_slots
            .push(self.actor_slots.iter().max().map_or(0, |n| n + 1));
        self.actors.push(name.to_owned());
        self.portraits.push((portrait, referer.to_string()));
    }
}

fn parse(html: &str, url: &str, m: &mut Movie) {
    let doc = Html::parse_document(html);
    let attr = |s: &str, k: &str| {
        doc.select(&sel(s))
            .find_map(|n| n.attr(k))
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let txt = |s: &str| {
        doc.select(&sel(s))
            .next()
            .map(|n| n.text().collect::<String>().trim().to_string())
            .unwrap_or_default()
    };
    let base = Url::parse(url).unwrap();
    let absolute = |s: String| {
        if s.is_empty() {
            s
        } else {
            base.join(&s).map(|u| u.to_string()).unwrap_or_default()
        }
    };
    if m.title.is_empty() {
        m.title = attr("meta[property='og:title']", "content");
        if m.title.is_empty() {
            m.title = txt("h1,h4")
        }
        m.plot = txt(".video-info .description,[itemprop='description']");
        if m.plot.is_empty() {
            m.plot = attr(
                "meta[name='description'],meta[property='og:description']",
                "content",
            );
        }
    } else if m.plot.is_empty() {
        m.plot = txt(".movie .description, .movie [itemprop='description']");
    }
    if !valid_plot(&m.plot, &m.title) {
        m.plot.clear()
    }
    let social = attr("meta[property='og:image']", "content");
    // GetAV 的通用分享图可能是站点 Logo，只有路径含当前番号时才采用。
    if !matches!(base.host_str(), Some("getav.co" | "getav.net"))
        || identify(url).is_ok_and(|(code, _, _)| social.to_ascii_uppercase().contains(&code))
    {
        artwork::candidate(m, &base, &social);
    }
    for s in [attr("video", "poster"), attr("a.bigImage", "href")] {
        artwork::candidate(m, &base, &s);
    }
    if let Some(d) = Regex::new(
        r"(?:上市於|發行日期|发行日期|datePublished|发布日期)[^\d]{0,40}(\d{4}-\d\d-\d\d)",
    )
    .unwrap()
    .captures(html)
    {
        m.date = d[1].into()
    }
    for n in doc.select(&sel(
        ".video-info .tags a, .movie .info a[href*='/genre/'],main a[href*='/genres/']",
    )) {
        m.add_genre(&n.text().collect::<String>())
    }
    for n in doc.select(&sel(".models a.model,.star-box a,a[href*='/actors/']")) {
        let img = n.select(&sel("img,[title]")).next();
        let name = img
            .and_then(|i| i.attr("title").or(i.attr("alt")))
            .map(String::from)
            .unwrap_or_else(|| n.text().collect())
            .trim()
            .to_string();
        m.add_actor(
            &name,
            absolute(
                img.and_then(|i| i.attr("data-src").or(i.attr("src")))
                    .unwrap_or("")
                    .to_string(),
            ),
            url,
        )
    }
    let studio = txt(
        ".movie .info a[href*='/studio/'],.movie .info a[href*='/maker/'],main a[href*='/studios/']",
    );
    if !studio.is_empty() {
        m.studio = studio
    }
    let director = txt(".movie .info a[href*='/director/'],main a[href*='/directors/']");
    if !director.is_empty() {
        m.director = director
    }
    let series = txt(".movie .info a[href*='/series/'],main a[href*='/series/']");
    if !series.is_empty() {
        m.series = Some(series)
    }
}
fn valid_plot(text: &str, title: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && text != title.trim()
        && ![
            "此作品曾在本站",
            "免費高清AV在線看",
            "免费高清AV在线看",
            "無需下載看到飽",
            "无需下载看到饱",
        ]
        .iter()
        .any(|phrase| text.contains(phrase))
}
fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
// trim.media 0.10.0 resolves relative actor thumbs through an existing item.
// A new movie may not be in the index yet. Use the published fnOS path,
// never the temporary download directory or a desktop/container path.
fn actor_thumb(target: &std::path::Path, slot: usize) -> String {
    let relative = format!("actors/{slot}.jpg");
    let Some(path) = target.to_str() else {
        return relative;
    };
    if path
        .strip_prefix("/vol")
        .and_then(|s| s.split_once('/'))
        .is_some_and(|(volume, _)| !volume.is_empty() && volume.bytes().all(|b| b.is_ascii_digit()))
    {
        return format!("{path}/{relative}");
    }
    relative
}

fn nfo(m: &Movie, dir: &str, target: &std::path::Path) -> String {
    let resolved = target
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .zip(target.file_name())
        .map(|(parent, file)| parent.join(file));
    let target = if target.is_absolute() {
        target
    } else {
        resolved.as_deref().unwrap_or(target)
    };
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<movie>\n");
    for (tag, v) in [
        ("title", m.title.as_str()),
        ("originaltitle", &m.title),
        ("plot", &m.plot),
        ("outline", &m.plot),
        ("premiered", &m.date),
        ("year", m.date.get(..4).unwrap_or("")),
        ("studio", &m.studio),
        ("director", &m.director),
    ] {
        if !v.is_empty() {
            s += &format!("  <{tag}>{}</{tag}>\n", xml(v))
        }
    }
    let sort = format!("{} {}", m.version.code, m.version.label);
    if !sort.trim().is_empty() {
        s += &format!("  <sorttitle>{}</sorttitle>\n", xml(sort.trim()));
    }
    let mut tags = std::collections::HashSet::new();
    for tag in [
        Some(&m.version.label),
        Some(&m.version.code),
        Some(&m.version.source),
        Some(&m.version.resolution),
        m.series.as_ref(),
    ]
    .into_iter()
    .flatten()
    .chain(&m.genres)
    {
        let tag = tag.trim();
        if !tag.is_empty() && tags.insert(tag) {
            s += &format!("  <tag>{}</tag>\n", xml(tag));
        }
    }
    if m.duration > 0 {
        s += &format!("  <runtime>{}</runtime>\n", ((m.duration + 30) / 60).max(1));
    }
    for tag in ["poster", "fanart"] {
        if fs::exists(format!("{dir}/{tag}.jpg")).unwrap_or(false) {
            s += &format!("  <{tag}>{tag}.jpg</{tag}>\n")
        }
    }
    for g in &m.genres {
        s += &format!("  <genre>{}</genre>\n", xml(g))
    }
    for (i, a) in m.actors.iter().enumerate() {
        s += &format!("  <actor><name>{}</name>", xml(a));
        let i = m.actor_slots.get(i).copied().unwrap_or(i);
        if fs::metadata(format!("{dir}/actors/{i}.jpg")).is_ok_and(|f| f.is_file() && f.len() > 0) {
            s += &format!("<thumb>{}</thumb>", xml(&actor_thumb(target, i)))
        }
        s += "</actor>\n"
    }
    s + "</movie>\n"
}
async fn image(client: &Client, url: &str, path: &str, referer: &str) -> Result<()> {
    let bytes = site_request(client, url, Some(referer))?
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    ensure!(
        bytes.starts_with(&[255, 216])
            || bytes.starts_with(b"RIFF")
            || bytes.starts_with(b"\x89PNG"),
        "图片无效"
    );
    if path.ends_with("/fanart.jpg") {
        ensure!(!artwork::placeholder(&bytes), "站点默认占位图");
    }
    let tmp = format!("{path}.tmp");
    fs::write(&tmp, bytes)?;
    let res = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-i",
            &tmp,
            "-frames:v",
            "1",
            path,
        ])
        .kill_on_drop(true)
        .status()
        .await?;
    fs::remove_file(tmp)?;
    ensure!(res.success(), "图片转换失败");
    Ok(())
}
struct Source<'a> {
    raw: &'a str,
    site: &'static str,
    url: &'a str,
    hint: &'a str,
}

pub struct Detail {
    extra: (String, Vec<stills::Sample>),
    movie: Movie,
    url: String,
    html: String,
    public_stream: Result<Option<String>>,
}
impl Detail {
    pub async fn prepare(&mut self, client: &Client, c: &Config) -> Value {
        self.extra = metadata::supplement(client, c, &mut self.movie).await;
        let m = &self.movie;
        json!({"title":m.title,"code":m.version.code,"kind":m.version.kind,"label":m.version.label,"edition":m.version.edition,"resolution":m.version.resolution,"actors":m.actors,"studio":m.studio,"series":m.series,"genres":m.genres})
    }
}

pub async fn detail(client: &Client, url: &str, hint: &str) -> Result<Detail> {
    let (raw, site, _) = identify(url)?;
    Source {
        raw: &raw,
        site,
        url,
        hint,
    }
    .load(client)
    .await
}

impl Source<'_> {
    async fn load(self, client: &Client) -> Result<Detail> {
        let Self {
            raw,
            site,
            url,
            hint,
        } = self;
        let detail = page(client, url).await?;
        let mut movie = Movie::default();
        parse(&detail.html, detail.url.as_str(), &mut movie);
        let public_stream = if site == "GetAV" {
            getav::load(&detail, &version::standard(raw), hint, &mut movie)
        } else {
            Ok(None)
        };
        movie.version = Version {
            resolution: movie.version.resolution,
            ..Version::detect(raw, site, hint, &movie.title, &movie.genres)
        };
        Ok(Detail {
            extra: Default::default(),
            movie,
            url: url.to_owned(),
            html: detail.html,
            public_stream,
        })
    }
}

pub async fn download(
    client: &Client,
    proxy: &str,
    c: &Config,
    detail: Detail,
    saved: &[(String, Version)],
    progress: &Progress,
) -> Result<Option<Value>> {
    let url = detail.url.as_str();
    let mut m = detail.movie;
    let public_stream = detail.public_stream?;
    let html = detail.html.replace("\\/", "/").replace("\\u0026", "&");
    let hls = Regex::new(r#"https?://[^"'\s<>]+?\.m3u8(?:\?[^"'\s<>]*)?"#)?;
    let mp4 = Regex::new(r#"https?://[^"'\s<>]+?\.mp4(?:\?[^"'\s<>]*)?"#)?;
    let embedded = hls
        .find(&html)
        .or_else(|| {
            mp4.find_iter(&html).find(|m| {
                !["preview", "trailer", "sample"]
                    .iter()
                    .any(|s| m.as_str().to_ascii_lowercase().contains(s))
            })
        })
        .map(|value| value.as_str());
    let stream = public_stream
        .as_deref()
        .or(embedded)
        .ok_or_else(|| anyhow::anyhow!("详情页未提供公开视频地址"))?;

    if c.policy == Policy::Preferred
        && saved.iter().any(|(_, v)| {
            v.edition == m.version.edition && m.version.higher_quality(v) && v.available()
        })
    {
        // 保留已入库文件，高画质副本使用独立目录。
        m.version
            .edition
            .push_str(&format!("~{}", m.version.resolution));
    }
    if saved
        .iter()
        .any(|(_, v)| (v.edition == m.version.edition || v.beats(&m.version, c)) && v.available())
    {
        return Ok(None);
    }
    let id = m.version.code.clone();
    if m.title.is_empty() {
        m.title = id.to_owned()
    }
    match m.version.kind.as_str() {
        "U" | "X" => m.add_genre("无码"),
        "A" => m.add_genre("AI 去码"),
        "M" => m.add_genre("有码"),
        _ => {}
    }
    let (extra_url, gallery) = detail.extra;
    m.version.choose_file(saved);
    let id = m.version.file.as_str();
    m.version.directory.clone_from(&c.directory);
    let target = storage::movie(c.directory.as_deref(), id)?;
    ensure!(!fs::exists(&target)?, "存储位置已有同名目录，请检查后重试");
    let work = storage::workspace()?;
    let dir = work.path().to_string_lossy().into_owned();
    fs::create_dir_all(format!("{dir}/actors"))?;
    artwork::update(client, c, &m, &dir).await?;
    metadata::portraits(client, c, &m, &dir).await;
    let video = format!("{dir}/{id}.mp4");
    let direct = Url::parse(stream)?
        .path()
        .to_ascii_lowercase()
        .ends_with(".mp4");
    let cache = async {
        if direct {
            transfer::mp4(client, stream, url, &video, progress).await?;
            return Ok(None);
        }
        if (public_stream.is_some() || Url::parse(stream)?.path().ends_with(".m3u8"))
            && let Some(vod) = hls::Vod::load(client, stream, url).await?
        {
            // 工作目录随任务结束清理，分片目录按版本固定，暂停或失败后可以续传。
            let cache = format!("{}/{}", storage::TEMP, m.version.edition);
            return Ok::<_, anyhow::Error>(Some(
                vod.cache(client, url, &cache, c.retries, progress).await?,
            ));
        }
        Ok(None)
    };
    let (cached, photos) = tokio::join!(cache, stills::save(client, &extra_url, gallery, &dir));
    let cached = cached?;
    m.stills = photos;
    if !direct {
        let input = cached.as_ref().map_or(stream, |data| data.input.as_str());
        media::merge(input, &video, url, proxy, c.timeout, cached.is_some()).await?;
    }
    media::verify(&video, &mut m, cached.as_ref(), url, proxy, c.timeout).await?;
    let id = m.version.file.as_str();
    fs::write(format!("{dir}/{id}.nfo"), nfo(&m, &dir, &target))?;
    storage::publish(work, &target, id, m.bytes).await?;
    if let Some(data) = cached {
        let _ = data.finish();
    }
    Ok(Some(serde_json::to_value(m)?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn historical_duplicate_keeps_portrait() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().to_str().unwrap();
        fs::create_dir(temp.path().join("actors")).unwrap();
        fs::write(temp.path().join("actors/2.jpg"), b"test").unwrap();
        let mut m = Movie::default();
        m.restore_actors(
            vec![
                "吉野笃史".into(),
                "彩月七緒".into(),
                "彩月七緒".into(),
                "乙".into(),
            ],
            vec![],
            dir,
        );
        m.add_actor(" 彩月七緒\u{200b}", "photo".into(), "");
        m.add_actor("丙", String::new(), "");
        assert_eq!(m.actor_slots, [0, 2, 3, 4]);
        assert_eq!(m.portraits[1].0, "photo");
        let xml = nfo(&m, dir, temp.path());
        let nas = nfo(&m, dir, std::path::Path::new("/vol2/1000/A&B/CJOD-553"));
        assert!(nas.contains("<thumb>/vol2/1000/A&amp;B/CJOD-553/actors/2.jpg</thumb>"));
        assert_eq!(nas.matches("<thumb>").count(), 1);
        let saved: Movie = serde_json::from_value(serde_json::to_value(&m).unwrap()).unwrap();
        let mut refreshed = Movie::default();
        refreshed.restore_actors(saved.actors, saved.actor_slots, dir);
        assert_eq!(nfo(&refreshed, dir, temp.path()), xml);
        fs::write(temp.path().join("actors/2.jpg"), b"").unwrap();
        assert!(!nfo(&refreshed, dir, temp.path()).contains("<thumb>"));
        assert_eq!(xml.matches("彩月七緒").count(), 1);
        assert!(xml.contains("<name>彩月七緒</name><thumb>actors/2.jpg</thumb>"));
    }

    use super::*;
    use tower_http::compression::CompressionLayer;

    async fn collect(
        client: &Client,
        proxy: &str,
        c: &Config,
        source: Source<'_>,
        saved: &[(String, Version)],
        progress: &Progress,
    ) -> Result<Option<Value>> {
        let detail = source.load(client).await?;
        download(client, proxy, c, detail, saved, progress).await
    }

    #[tokio::test]
    async fn public_movie_and_matching_stills() -> Result<()> {
        let root = env::temp_dir().join(format!("avd-gallery-{}", Uuid::new_v4()));
        fs::create_dir(&root)?;
        let code = "TEST-234";
        let movie = json!({
            "id":code,"title":"影片资料","description":"公开页面上的介绍",
            "producer":{"name":"影片制作方"},"director":{"name":"导演"},
            "date":"$D2026-02-17T00:00:00.000Z","genres":[{"name":"剧情"}],
            "videoSources":[
                {"type":"raw_1080p","url":"https://media.example/original","priority":90},
                {"type":"uc-u_720p","url":"https://media.example/low","priority":80},
                {"type":"uc-ltx_1080p","url":"https://media.example/hd","priority":100},
                {"type":"uc_4k","url":"https://media.example/ai","priority":1}
            ]
        });
        let payload = json!([
            1,
            format!(
                "8:{}\n",
                json!([{"movie":{"id":"TEST-2340"}},{"movie":movie}])
            )
        ]);
        fs::write(
            root.join("detail.html"),
            format!("<script>self.__next_f.push({payload})</script>"),
        )?;
        fs::write(
            root.join("extra.html"),
            r#"
            <div class="movie"><div class="info"><p><span>識別碼:</span> TEST-234</p></div></div>
            <div id="sample-waterfall">
            <a href="/image.jpg"><img src="/other.jpg"></a>
            <a href="/image.jpg#duplicate"></a>
            <a href="/missing.jpg"><img data-src="/image.jpg"></a>
            <a href="/detail.html"></a>
            <a href="https://unrelated.example/image.jpg"></a>
            </div>"#,
        )?;
        let status = Command::new("ffmpeg")
            .current_dir(&root)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x90",
                "-frames:v",
                "1",
                "image.jpg",
            ])
            .status()
            .await?;
        ensure!(status.success(), "生成测试图片失败");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let service = Router::new().fallback_service(ServeDir::new(&root));
        let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
        let client = network::open(&Config::default(), None).await?.client;
        let detail = page(&client, &format!("{base}/detail.html")).await?;
        for (hint, path, kind) in [("getav", "ai", "A"), ("raw", "original", "O")] {
            let mut m = Movie::default();
            let link = getav::load(&detail, code, hint, &mut m)?.unwrap();
            assert_eq!(link, format!("https://media.example/{path}"));
            assert_eq!(m.plot, "公开页面上的介绍");
            assert_eq!(m.date, "2026-02-17");
            assert_eq!(
                Version::detect(code, "GetAV", hint, &m.title, &m.genres).kind,
                kind
            );
        }
        assert!(getav::load(&detail, "TEST-23", "getav", &mut Movie::default()).is_err());
        let info = page(&client, &format!("{base}/extra.html")).await?;
        assert!(stills::javbus(&info, "TEST-23").is_none());
        let gallery = stills::javbus(&info, code).unwrap();
        let photos =
            stills::save(&client, info.url.as_str(), gallery, root.to_str().unwrap()).await;
        server.abort();
        assert_eq!(
            json!(photos),
            json!([
                {"file":"stills/01.jpg","thumbnail":false},
                {"file":"stills/02.jpg","thumbnail":true}
            ])
        );
        for file in ["01.jpg", "02.jpg"] {
            assert_eq!(
                fs::read(root.join("image.jpg"))?,
                fs::read(root.join("stills").join(file))?
            );
        }
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn catalog_recognizes_pagination_and_empty_filters() -> Result<()> {
        let parse = |url: &str, html: &str| {
            catalog(Page {
                url: Url::parse(url).unwrap(),
                html: html.to_owned(),
                status: "HTTP/2 200".into(),
            })
        };
        let url = "https://getav.co/zh/hot?page=3&sort=weekly&year=2026";
        let link = r#"<a href="/zh/videos/test-01">示例标题</a>"#;
        let page = parse(
            url,
            &format!(r#"{link}<a href="/zh/hot?page=4&amp;sort=weekly&amp;year=2026">4</a>"#),
        )?;
        assert_eq!(page.page, 3);
        assert!(page.has_next);
        let end = parse(
            url,
            &format!(
                r#"{link}<a href="/zh/hot?page=2">2</a><a href="https://elsewhere.example/zh/hot?page=4">4</a>"#
            ),
        )?;
        assert!(!end.has_next);
        assert!(parse(url, "<h3>暂无视频</h3>")?.links.is_empty());
        assert!(parse(url, "<main>加载失败</main>").is_err());
        let page = parse(
            &format!("{JABLE}2/"),
            r#"<a href="/videos/test-02/">示例</a>
            <a href="/categories/chinese-subtitle/3/">03</a>"#,
        )?;
        assert_eq!(page.page, 2);
        assert!(page.has_next);
        Ok(())
    }

    #[tokio::test]
    async fn redirected_gzip_catalog_keeps_distinct_versions() -> Result<()> {
        let root = env::temp_dir().join(format!("avd-catalog-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("catalog"))?;
        let links = [
            "https://jable.tv/videos/test-01/",
            "https://jable.tv/videos/TEST-01/?ref=home",
            "https://www.jable.tv/videos/test-01/#poster",
            "https://jable.tv/videos/test-01-uc/",
            "https://getav.co/zh/videos/test-01/",
        ];
        let html = links
            .iter()
            .enumerate()
            .map(|(i, url)| match i {
                0 => format!(r#"<a href="{url}"><img><span>中字</span> 1:20:33</a>"#),
                1 => format!(r#"<a href="{url}">示例  标题</a>"#),
                3 => format!(r#"<a href="{url}"><img alt="封面标题"></a>"#),
                _ => format!(r#"<a href="{url}" title="链接标题">影片</a>"#),
            })
            .collect::<String>();
        fs::write(root.join("catalog/index.html"), html)?;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let service = Router::new()
            .fallback_service(ServeDir::new(&root))
            .layer(CompressionLayer::new())
            .layer(middleware::from_fn(move |req: Request, next: Next| {
                let tx = tx.clone();
                async move {
                    let headers = req.headers().clone();
                    let mut response = next.run(req).await;
                    if response.status().is_redirection() {
                        response.headers_mut().insert(
                            header::SET_COOKIE,
                            header::HeaderValue::from_static("language=zh; Path=/"),
                        );
                    }
                    let encoding = response.headers().get(header::CONTENT_ENCODING).cloned();
                    tx.send((response.status(), encoding, headers)).unwrap();
                    response
                }
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let url = format!("{base}/catalog");
        let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
        let net = network::open(&Config::default(), None).await?;
        let result = scan(&net.client, &url).await;
        server.abort();
        fs::remove_dir_all(root)?;
        let catalog = result?;
        let (first, _, headers) = rx.try_recv()?;
        assert!(first.is_redirection());
        assert_eq!(headers[header::USER_AGENT], network::USER_AGENT);
        assert_eq!(headers[header::ACCEPT], "*/*");
        assert_eq!(headers[header::ACCEPT_LANGUAGE], LANGUAGE);
        assert_eq!(headers[header::ORIGIN], base);
        assert_eq!(headers[header::REFERER], base);
        let (status, encoding, redirected) = rx.try_recv()?;
        assert!(!redirected.contains_key(header::COOKIE));
        assert_eq!(status, StatusCode::OK);
        assert_eq!(encoding.unwrap(), "gzip");
        assert_eq!(catalog.status, "HTTP/1.1 200");
        assert_eq!(
            catalog
                .links
                .iter()
                .map(|v| v.url.as_str())
                .collect::<Vec<_>>(),
            [links[0], links[3], links[4]]
        );
        assert_eq!(
            catalog
                .links
                .iter()
                .map(|v| v.title.as_str())
                .collect::<Vec<_>>(),
            ["示例 标题", "封面标题", "链接标题"]
        );
        Ok(())
    }

    #[tokio::test]
    async fn direct_movie_download() -> Result<()> {
        let id = format!("TEST-{}", Uuid::new_v4());
        let root = env::temp_dir().join(&id);
        fs::create_dir(&root)?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let origin = format!("http://{}", listener.local_addr()?);
        let status = Command::new("ffmpeg")
            .current_dir(&root)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=480x240:rate=24",
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-movflags",
                "+faststart",
                "full.mp4",
            ])
            .status()
            .await?;
        ensure!(status.success(), "生成 MP4 失败");
        let original = fs::read(root.join("full.mp4"))?;
        fs::write(
            root.join("index.html"),
            format!(
                r#"<meta property="og:description" content="免費高清AV在線看，無需下載看到飽。"><h1>播放检测</h1><video src="{origin}/full.mp4"></video>"#
            ),
        )?;
        let service = Router::new().fallback_service(ServeDir::new(&root));
        let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
        let selected = root.join("自选 影片目录");
        fs::create_dir(&selected)?;
        let config = Config {
            directory: Some(selected.to_string_lossy().into_owned()),
            enrich: false,
            ..Default::default()
        };
        let net = network::open(&config, None).await?;
        let progress = Progress::default();
        let movie = collect(
            &net.client,
            &net.proxy,
            &config,
            Source {
                raw: &id,
                site: "Jable",
                url: &origin,
                hint: "jable",
            },
            &[],
            &progress,
        )
        .await?
        .unwrap();
        server.abort();
        let transfer = progress.snapshot(true);
        assert_eq!(transfer["file"], true);
        assert_eq!(transfer["total"], original.len());
        assert_eq!(transfer["completed"], original.len());
        assert_eq!(transfer["bytes"], original.len());
        assert_eq!(transfer["bytes_per_second"], 0);
        assert!(transfer["remaining_seconds"].is_null());
        let file = id.clone();
        assert_eq!(movie["file"], file);
        assert_eq!(movie["plot"], "");
        assert_eq!(movie["duration"], 2);
        assert_eq!(movie["directory"], selected.to_string_lossy().as_ref());
        let version: Version = serde_json::from_value(movie)?;
        assert!(version.available());
        let dir = selected.join(&file);
        assert_eq!(fs::read_dir(&selected)?.count(), 1);
        assert!(!fs::read_to_string(dir.join(format!("{file}.nfo")))?.contains("在線看"));
        assert_eq!(fs::read(dir.join(format!("{file}.mp4")))?, original);
        fs::remove_dir_all(dir)?;
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[tokio::test]
    async fn failed_hls_keeps_parts_outside_selected_library() -> Result<()> {
        let root = tempfile::tempdir()?;
        let selected = root.path().join("影片库");
        fs::create_dir(&selected)?;
        let id = format!("TEST-{}", Uuid::new_v4());
        let version = Version::detect(&id, "Jable", "jable", "", &[]);
        let parts = std::path::Path::new(storage::TEMP).join(format!("{}.parts", version.edition));
        let first = || -> Result<_> {
            let folder = fs::read_dir(&parts)?.next().unwrap()?.path();
            Ok(fs::read(folder.join("0.ts"))?)
        };
        let waiting = Arc::new(tokio::sync::Notify::new());
        let seen = waiting.clone();
        let resume = Arc::new(tokio::sync::Notify::new());
        let release = resume.clone();
        let server = Router::new()
            .route(
                "/index.m3u8",
                get(|| async {
                    "#EXTM3U\n#EXTINF:4,\none.ts\n#EXTINF:4,\ntwo.ts\n#EXT-X-ENDLIST\n"
                }),
            )
            .route("/one.ts", get(|| async { vec![0x47; 188] }))
            .route(
                "/two.ts",
                get(move || async move {
                    seen.notify_one();
                    release.notified().await;
                    StatusCode::SERVICE_UNAVAILABLE
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let origin = format!("http://{}", listener.local_addr()?);
        let handle = tokio::spawn(async move { axum::serve(listener, server).await });
        let config = Config {
            directory: Some(selected.to_string_lossy().into_owned()),
            retries: 0,
            enrich: false,
            ..Default::default()
        };
        let detail = Detail {
            extra: Default::default(),
            movie: Movie {
                version,
                ..Default::default()
            },
            url: origin.clone(),
            html: String::new(),
            public_stream: Ok(Some(format!("{origin}/index.m3u8"))),
        };
        let client = Client::builder().no_proxy().build()?;
        let meter = Progress::default();
        let job = download(&client, "", &config, detail, &[], &meter);
        tokio::pin!(job);
        tokio::select! {
            _ = waiting.notified() => {},
            result = &mut job => panic!("分片尚未就绪 {result:?}"),
            _ = tokio::time::sleep(Duration::from_secs(5)) => panic!("等待测试分片超时"),
        }
        assert_eq!(first()?, vec![0x47; 188]);
        assert_eq!(fs::read_dir(&selected)?.count(), 0);
        resume.notify_one();
        assert!(job.await.unwrap_err().to_string().contains("HTTP 503"));
        handle.abort();
        assert_eq!(first()?, vec![0x47; 188]);
        assert_eq!(fs::read_dir(&selected)?.count(), 0);
        fs::remove_dir_all(parts)?;
        Ok(())
    }

    #[tokio::test]
    async fn hls_to_movie_bundle() -> Result<()> {
        let id = format!("TEST-{}", Uuid::new_v4());
        let root = env::temp_dir().join(&id);
        fs::create_dir(&root)?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let status = Command::new("ffmpeg")
            .current_dir(&root)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=480x240:rate=24:duration=2",
                "-c:v",
                "libx264",
                "-g",
                "12",
                "-f",
                "hls",
                "-hls_time",
                "0.5",
                "-hls_segment_filename",
                "video%d.woff2",
                "video.m3u8",
                "-frames:v",
                "1",
                "cover.jpg",
            ])
            .status()
            .await?;
        ensure!(status.success(), "ffmpeg");
        // 只改变第二个 TS 分片的连续计数器，模拟边界不连续但帧数据完好的来源。
        let segment = root.join("video1.woff2");
        let mut packets = fs::read(&segment)?;
        for packet in packets.as_chunks_mut::<188>().0 {
            if packet[0] == 0x47 && packet[1] & 0x1f == 1 && packet[2] == 0 {
                packet[3] = (packet[3] & 0xf0) | (packet[3].wrapping_add(1) & 0x0f);
            }
        }
        fs::write(segment, packets)?;
        let detail = format!("{base}/videos/test-01/");
        fs::create_dir_all(root.join("videos/test-01"))?;
        fs::write(
            root.join("videos/test-01/index.html"),
            format!(
                r#"<meta property="og:title" content="A &amp; B"><meta property="og:image" content="/cover.jpg">
                <nav><a href="/tags/irrelevant/">导航分类</a></nav>
                <div class="video-info"><div class="description">一段 &amp; 简介</div><div class="tags"><a href="/tags/drama">剧情</a></div></div>
                <div class="models"><a class="model"><img title="演员" src="/cover.jpg"></a></div>上市於 2025-02-03 <video src="{base}/video.m3u8"></video>"#
            ),
        )?;
        let progress = Progress::default();
        let meter = progress.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let service =
            Router::new()
                .fallback_service(ServeDir::new(&root))
                .layer(middleware::from_fn(move |request: Request, next: Next| {
                    tx.send((
                        request.uri().path().to_owned(),
                        request.headers().clone(),
                        meter.snapshot(true),
                        meter.snapshot(false),
                    ))
                    .unwrap();
                    next.run(request)
                }));
        let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
        let selected = root.join("自选 影片目录");
        fs::create_dir(&selected)?;
        let c = Config {
            directory: Some(selected.to_string_lossy().into_owned()),
            enrich: false,
            ..Default::default()
        };
        let net = network::open(&c, None).await?;
        fs::create_dir_all("library/videos")?;
        let raw = format!("{id}-UC");
        let first = format!("library/temp/{id}-before");
        let vod = hls::Vod::load(&net.client, &format!("{base}/video.m3u8"), &detail)
            .await?
            .unwrap();
        let cache = vod
            .cache(&net.client, &detail, &first, 0, &Progress::default())
            .await?;
        drop(cache);
        let old = format!("{first}.parts");
        let partial = fs::read_dir(&old)?.next().unwrap()?.path();
        fs::remove_file(partial.join("1.ts"))?;
        fs::remove_file(partial.join("3.ts"))?;
        fs::rename(old, format!("library/temp/{id}-U-C.parts"))?;
        while rx.try_recv().is_ok() {}
        let movie = collect(
            &net.client,
            &net.proxy,
            &c,
            Source {
                raw: &raw,
                url: &detail,
                site: "GetAV",
                hint: "raw",
            },
            &[],
            &progress,
        )
        .await?
        .unwrap();
        let transfer = progress.snapshot(true);
        assert_eq!(transfer["completed"], 4);
        assert_eq!(transfer["total"], 4);
        assert_eq!(transfer["bytes_per_second"], 0);
        assert!(transfer["remaining_seconds"].is_null());
        assert_eq!(movie["duration"], 2);
        assert_eq!(movie["resolution"], "240p");
        assert_eq!(movie["genres"], json!(["剧情", "无码"]));
        assert!(!fs::exists(format!("library/temp/{id}-U-C.parts"))?);
        let requests: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        assert!(!requests.iter().any(|(p, ..)| p == "/video2.woff2"));
        for path in [
            "/videos/test-01/",
            "/cover.jpg",
            "/video.m3u8",
            "/video0.woff2",
            "/video1.woff2",
            "/video3.woff2",
        ] {
            assert!(
                requests.iter().any(|(p, ..)| p == path),
                "未收到请求 {path}"
            );
        }
        for (path, headers, transfer, paused) in requests {
            if path == "/video1.woff2" {
                assert!(transfer["bytes_per_second"].as_u64().unwrap() > 0);
                assert!(transfer["remaining_seconds"].as_u64().unwrap() > 0);
                assert_eq!(paused["bytes_per_second"], 0);
                assert!(paused["remaining_seconds"].is_null());
                assert_eq!(paused["completed"], transfer["completed"]);
            }
            assert_eq!(headers[header::USER_AGENT], network::USER_AGENT, "{path}");
            assert_eq!(headers[header::ACCEPT], "*/*", "{path}");
            assert_eq!(headers[header::ORIGIN], base, "{path}");
            let referer = if path == "/videos/test-01/" {
                &base
            } else {
                &detail
            };
            assert_eq!(headers[header::REFERER], referer.as_str(), "{path}");
            if matches!(path.as_str(), "/videos/test-01/" | "/cover.jpg") {
                assert_eq!(headers[header::ACCEPT_LANGUAGE], LANGUAGE, "{path}");
            }
        }
        let version: Version = serde_json::from_value(movie)?;
        assert_eq!(version.code, id);
        assert_eq!(version.file, id);
        assert_eq!(version.edition, format!("{id}-U-C"));
        let other = format!("{id}-U-C");
        let saved = vec![("getav".into(), version)];
        assert!(
            collect(
                &net.client,
                &net.proxy,
                &c,
                Source {
                    raw: &other,
                    url: &detail,
                    site: "GetAV",
                    hint: "raw"
                },
                &saved,
                &Progress::default(),
            )
            .await?
            .is_none()
        );
        let playlist = root.join("video.m3u8");
        let text = fs::read_to_string(&playlist)?;
        let drifted = Regex::new(r"(?m)^#EXTINF:[0-9.]+,")?.replace_all(&text, "#EXTINF:1.25,");
        assert_eq!(drifted.matches("#EXTINF:1.25,").count(), 4);
        fs::write(playlist, drifted.as_bytes())?;
        let raw = format!("{id}-M-C");
        let second = collect(
            &net.client,
            &net.proxy,
            &Config {
                policy: Policy::All,
                directory: None,
                ..c.clone()
            },
            Source {
                raw: &raw,
                url: &detail,
                site: "Jable",
                hint: "jable",
            },
            &saved,
            &Progress::default(),
        )
        .await?
        .unwrap();
        assert_eq!(second["file"], raw);
        assert_eq!(second["duration"], 2);
        assert_eq!(second["label"], "有码 · 中文字幕");
        fs::remove_dir_all(format!("library/videos/{raw}"))?;
        let base_code = id.clone();
        server.abort();
        assert_eq!(fs::read_dir(&selected)?.count(), 1);
        let dir = selected.join(&id);
        let nfo = fs::read_to_string(dir.join(format!("{id}.nfo")))?;
        assert!(nfo.contains(&format!("<tag>{base_code}</tag>")));
        assert!(!nfo.contains("<uniqueid"));
        assert!(nfo.contains("<tag>无码流出 · 中文字幕</tag>"));
        assert!(nfo.contains("<tag>GetAV</tag>"));
        assert!(nfo.contains("<tag>240p</tag>"));
        for expected in [
            "<title>A &amp; B</title>",
            "<plot>一段 &amp; 简介</plot>",
            "<runtime>1</runtime>",
            "<tag>剧情</tag>",
            "<genre>无码</genre>",
            "<premiered>2025-02-03</premiered>",
            "<poster>poster.jpg</poster>",
            "<fanart>fanart.jpg</fanart>",
            "<thumb>actors/0.jpg</thumb>",
        ] {
            assert!(nfo.contains(expected), "{nfo}")
        }
        assert!(dir.join(format!("{id}.mp4")).metadata()?.len() > 1000);
        fs::remove_dir_all(dir)?;
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
