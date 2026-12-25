use super::*;
use std::path::Path as FilePath;

pub(super) fn candidate(m: &mut Movie, base: &Url, link: &str) {
    let link = link.trim();
    if link.is_empty() {
        return;
    }
    let Ok(url) = base.join(link) else { return };
    if (url.scheme() != "https" && url.origin() != base.origin())
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return;
    }
    let path = url.path().to_ascii_lowercase();
    let name = path.rsplit('/').next().unwrap_or("");
    if [
        "logo",
        "placeholder",
        "default",
        "noimage",
        "no-image",
        "no_image",
        "nowprinting",
        "og-image",
        "og_image",
        "favicon",
    ]
    .iter()
    .any(|v| name.contains(v))
    {
        return;
    }
    if matches!(base.host_str(), Some("getav.co" | "getav.net")) && url.origin() != base.origin() {
        let host = url.host_str().unwrap_or("");
        if ![".getav.co", ".getav.net", ".dmm.co.jp", ".dmm.com"]
            .iter()
            .any(|s| host.ends_with(s))
        {
            return;
        }
    }
    if !m.covers.iter().any(|(u, _)| u == url.as_str()) {
        m.covers.insert(0, (url.into(), base.to_string()));
    }
}

pub(super) fn placeholder(data: &[u8]) -> bool {
    use ring::digest::{SHA256, digest};
    // DMM 缺图响应、GetAV 默认分享图（已转 JPEG）。
    let hash = digest(&SHA256, data);
    let key: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    matches!(
        key.as_str(),
        "ecb1841dd147c6b7e0b092ea390a17ebee3ab0965f5e88a610965769214f5a75"
            | "0e5fde34547a76d2d15910c070334a5e3acdedfd93bb51c178105f8c5fa7079c"
    )
}

fn jacket(code: &str) -> Option<String> {
    let (prefix, num) = code.split_once('-')?;
    if !prefix.bytes().all(|b| b.is_ascii_alphabetic())
        || !(2..=5).contains(&prefix.len())
        || !(2..=5).contains(&num.len())
        || !num.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let maker = if prefix == "DLDSS" { "1" } else { "" };
    let id = format!("{maker}{}{num:0>5}", prefix.to_ascii_lowercase());
    Some(format!(
        "https://pics.dmm.co.jp/digital/video/{id}/{id}pl.jpg"
    ))
}

pub(super) async fn update(client: &Client, c: &Config, m: &Movie, dir: &str) -> Result<bool> {
    let mut sources = m.covers.clone();
    if c.enrich
        && let Some(url) = jacket(&m.version.code)
    {
        sources.push((url, "https://pics.dmm.co.jp/".into()));
    }
    for (url, referer) in sources {
        let tmp = tempfile::tempdir_in(dir)?;
        let fanart = tmp.path().join("fanart.jpg");
        let poster = tmp.path().join("poster.jpg");
        if image(client, &url, &fanart.to_string_lossy(), &referer)
            .await
            .is_err()
            || placeholder(&fs::read(&fanart)?)
        {
            continue;
        }
        let result = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-y", "-i"])
            .arg(&fanart)
            .args([
                "-vf",
                "crop=min(iw\\,ih*2/3):min(ih\\,iw*3/2):iw-ow:0",
                "-frames:v",
                "1",
            ])
            .arg(&poster)
            .kill_on_drop(true)
            .status()
            .await?;
        if !result.success() || !poster.metadata().is_ok_and(|s| s.len() > 0) {
            continue;
        }
        let root = FilePath::new(dir);
        let old = root.join("fanart.jpg");
        let backup = tmp.path().join("original.jpg");
        if old.exists() {
            fs::copy(&old, &backup)?;
        }
        fs::rename(fanart, &old)?;
        if let Err(err) = fs::rename(poster, root.join("poster.jpg")) {
            if backup.exists() {
                fs::rename(backup, old)?;
            } else {
                fs::remove_file(old)?;
            }
            return Err(err.into());
        }
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn invalid_share_image_keeps_local_pair() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut m = Movie::default();
        parse(
            r#"<meta property="og:image" content="/static/social.jpg">"#,
            "https://getav.co/zh/videos/dldss-592",
            &mut m,
        );
        assert!(m.covers.is_empty());
        for name in ["poster.jpg", "fanart.jpg"] {
            fs::write(dir.path().join(name), b"original")?;
        }
        assert!(
            !update(
                &Client::new(),
                &Config::default(),
                &m,
                dir.path().to_str().unwrap()
            )
            .await?
        );
        for name in ["poster.jpg", "fanart.jpg"] {
            assert_eq!(fs::read(dir.path().join(name))?, b"original");
        }
        Ok(())
    }
    #[test]
    fn candidates_filter_branding_and_match_product() {
        let base = Url::parse("https://getav.co/zh/videos/dldss-592").unwrap();
        let mut movie = Movie::default();
        for link in [
            "/logo.jpg",
            "/og-image.png",
            "/placeholder.webp",
            "/default.jpg",
            "/covers/DLDSS-592.jpg",
        ] {
            candidate(&mut movie, &base, link);
        }
        assert_eq!(movie.covers.len(), 1);
        assert!(
            jacket("DLDSS-592")
                .unwrap()
                .ends_with("/1dldss00592/1dldss00592pl.jpg")
        );
        assert!(jacket("../other").is_none());
    }
}
