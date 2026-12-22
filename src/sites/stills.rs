use super::*;
use tokio::task::JoinSet;

#[derive(Serialize, Deserialize)]
pub(super) struct Still {
    pub file: String,
    pub thumbnail: bool,
}

pub(super) struct Sample {
    large: Option<Url>,
    thumb: Option<Url>,
}

fn photo(base: &Url, link: &str) -> Option<Url> {
    let link = link.trim();
    if link.is_empty() {
        return None;
    }
    let mut url = base.join(link).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if url.origin() != base.origin() {
        let host = url.host_str()?;
        if url.scheme() != "https"
            || url.port().is_some()
            || ![".javbus.com", ".dmm.co.jp", ".dmm.com"]
                .iter()
                .any(|d| host.ends_with(d))
        {
            return None;
        }
    }
    url.set_fragment(None);
    Some(url)
}

pub(super) fn javbus(page: &Page, code: &str) -> Option<Vec<Sample>> {
    let doc = Html::parse_document(&page.html);
    let matches = doc.select(&sel(".movie .info p")).any(|p| {
        let label = p.text().collect::<String>();
        let Some((key, value)) = label.split_once([':', '：']) else {
            return false;
        };
        matches!(key.trim(), "識別碼" | "识别码" | "番號" | "番号")
            && value.trim().eq_ignore_ascii_case(code)
    });
    if !matches {
        return None;
    }
    let mut seen = HashSet::new();
    let image = sel("img");
    Some(
        doc.select(&sel("#sample-waterfall a"))
            .filter_map(|a| {
                let large = a.attr("href").and_then(|s| photo(&page.url, s));
                let thumb = a.select(&image).next().and_then(|img| {
                    ["data-src", "src"]
                        .iter()
                        .find_map(|attr| photo(&page.url, img.attr(attr)?))
                });
                let key = large.as_ref().or(thumb.as_ref())?;
                seen.insert(key.clone()).then_some(Sample { large, thumb })
            })
            .take(50)
            .collect(),
    )
}

async fn download(
    client: &Client,
    image: &Url,
    referer: &str,
    dir: &str,
    index: usize,
    thumbnail: bool,
) -> Result<Still> {
    let mut response = site_request(client, image.as_str(), Some(referer))?
        .timeout(Duration::from_secs(if thumbnail { 12 } else { 6 }))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(part) = response.chunk().await? {
        ensure!(bytes.len() + part.len() <= 12 * 1024 * 1024, "剧照过大");
        bytes.extend_from_slice(&part);
    }
    let extension = if bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9]) {
        "jpg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        anyhow::bail!("无效的剧照文件")
    };
    let file = format!("stills/{index:02}.{extension}");
    fs::write(format!("{dir}/{file}"), bytes)?;
    Ok(Still { file, thumbnail })
}

pub(super) async fn save(
    client: &Client,
    page: &str,
    images: Vec<Sample>,
    dir: &str,
) -> Vec<Still> {
    if images.is_empty() || fs::create_dir_all(format!("{dir}/stills")).is_err() {
        return Vec::new();
    }
    let mut tasks = JoinSet::new();
    let mut result = Vec::new();
    let mut images = images.into_iter().enumerate();
    loop {
        while tasks.len() < 3 {
            let Some((i, sample)) = images.next() else {
                break;
            };
            let client = client.clone();
            let page = page.to_owned();
            let dir = dir.to_owned();
            tasks.spawn(async move {
                if let Some(ref large) = sample.large
                    && let Ok(file) = download(&client, large, &page, &dir, i + 1, false).await
                {
                    return Some(file);
                }
                let thumb = sample.thumb.filter(|t| Some(t) != sample.large.as_ref())?;
                download(&client, &thumb, &page, &dir, i + 1, true)
                    .await
                    .ok()
            });
        }
        match tasks.join_next().await {
            Some(Ok(Some(file))) => result.push(file),
            Some(_) => continue,
            None => break,
        }
    }
    result.sort_unstable_by(|a, b| a.file.cmp(&b.file));
    result
}
