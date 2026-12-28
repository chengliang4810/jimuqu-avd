use super::*;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
};
use tokio::task::JoinSet;

pub(super) struct Vod {
    manifest: String,
    segments: Vec<Url>,
    pub duration: f64,
}

pub(super) struct Cached {
    pub input: String,
    pub duration: f64,
    folder: PathBuf,
    _server: JoinSet<()>,
}

impl Cached {
    pub fn finish(self) -> Result<()> {
        drop(self._server);
        fs::remove_dir_all(self.folder)?;
        Ok(())
    }
}

async fn fetch(
    client: &Client,
    url: &Url,
    referer: &str,
    limit: usize,
    meter: Option<&Progress>,
) -> Result<Vec<u8>> {
    let mut response = site_request(client, url.as_str(), Some(referer))?
        .send()
        .await
        .map_err(|e| e.without_url())?;
    if matches!(
        response.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        return Err(AccessDenied {
            status: network::status_line(&response),
            reason: "视频来源拒绝访问",
        }
        .into());
    }
    ensure!(
        response.status() == StatusCode::OK,
        "视频来源返回 HTTP {}",
        response.status().as_u16()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
        if let Some(counter) = meter {
            counter.receive(chunk.len() as u64);
        }
        ensure!(bytes.len() + chunk.len() <= limit, "视频响应过大");
        bytes.extend_from_slice(&chunk);
    }
    ensure!(
        !bytes.is_empty()
            && !bytes.trim_ascii_start().starts_with(b"<!DOCTYPE")
            && !bytes.trim_ascii_start().starts_with(b"<html"),
        "视频来源返回了无效内容"
    );
    Ok(bytes)
}

fn part_error(error: anyhow::Error, index: usize, total: usize) -> anyhow::Error {
    if error.is::<AccessDenied>() {
        return error;
    }
    anyhow::anyhow!(
        "第 {}/{total} 个分片下载失败，{}，已保留已有分片",
        index + 1,
        network::error_message(error)
    )
}

async fn part(
    client: &Client,
    url: &Url,
    referer: &str,
    tries: u32,
    meter: &Progress,
) -> Result<Vec<u8>> {
    let mut attempt = 0;
    loop {
        match fetch(client, url, referer, 64 * 1024 * 1024, Some(meter)).await {
            Ok(data) if data.len() >= 188 && !data.starts_with(b"#EXTM3U") => return Ok(data),
            Err(e) if e.is::<AccessDenied>() || attempt >= tries => return Err(e),
            Ok(_) if attempt >= tries => anyhow::bail!("分片内容不完整"),
            _ => {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt))).await;
            }
        }
    }
}

impl Vod {
    pub async fn load(client: &Client, stream: &str, referer: &str) -> Result<Option<Self>> {
        let base = Url::parse(stream)?;
        let data = fetch(client, &base, referer, 8 * 1024 * 1024, None).await?;
        let text = std::str::from_utf8(&data)?.trim_start_matches('\u{feff}');
        ensure!(text.starts_with("#EXTM3U"), "视频来源未返回 HLS 清单");
        if !text.lines().any(|l| l.trim() == "#EXT-X-ENDLIST") {
            return Ok(None);
        }
        let mut manifest = String::new();
        let mut segments = Vec::new();
        let mut duration = 0.0;
        let mut pending = false;
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if let Some(info) = line.strip_prefix("#EXTINF:") {
                let seconds = info.split(',').next().unwrap_or_default().parse::<f64>()?;
                ensure!(
                    !pending && seconds.is_finite() && seconds > 0.0,
                    "分片时长无效"
                );
                duration += seconds;
                pending = true;
            } else if line.starts_with("#EXT-X-KEY:") {
                if !line.contains("METHOD=NONE") {
                    let Some((_, rest)) = line.split_once("URI=\"") else {
                        return Ok(None);
                    };
                    let Some((value, _)) = rest.split_once('"') else {
                        return Ok(None);
                    };
                    let absolute = base.join(value)?;
                    ensure!(absolute.scheme() == "https", "不支持的 HLS 资源地址");
                    manifest.push_str(&line.replacen(value, absolute.as_str(), 1));
                    manifest.push('\n');
                    continue;
                }
            } else if line.starts_with('#') {
                if !matches!(
                    line.split(':').next(),
                    Some(
                        "#EXTM3U"
                            | "#EXT-X-VERSION"
                            | "#EXT-X-TARGETDURATION"
                            | "#EXT-X-MEDIA-SEQUENCE"
                            | "#EXT-X-ENDLIST"
                            | "#EXT-X-PLAYLIST-TYPE"
                            | "#EXT-X-INDEPENDENT-SEGMENTS"
                            | "#EXT-X-DISCONTINUITY"
                    )
                ) {
                    return Ok(None);
                }
            } else {
                if !pending {
                    return Ok(None);
                }
                let address = base.join(line)?;
                if address.origin() != base.origin()
                    || !address.username().is_empty()
                    || address.password().is_some()
                    || !(address.path().ends_with(".ts") || address.path().ends_with(".woff2"))
                {
                    return Ok(None);
                }
                manifest.push_str(&format!("{}.ts\n", segments.len()));
                segments.push(address);
                pending = false;
                continue;
            }
            manifest.push_str(line);
            manifest.push('\n');
        }
        ensure!(!pending && !segments.is_empty(), "分片清单不完整");
        Ok(Some(Self {
            manifest,
            segments,
            duration,
        }))
    }

    pub async fn cache(
        self,
        client: &Client,
        referer: &str,
        dir: &str,
        retries: u32,
        progress: &Progress,
    ) -> Result<Cached> {
        let Self {
            manifest,
            segments,
            duration,
        } = self;
        let total = segments.len();
        progress.start(total as u64, false);
        let first = part(client, &segments[0], referer, retries, progress)
            .await
            .map_err(|e| part_error(e, 0, total))?;
        let mut fingerprint = DefaultHasher::new();
        first.hash(&mut fingerprint);
        for line in manifest.lines().filter(|s| s.starts_with("#EXTINF:")) {
            line.hash(&mut fingerprint);
        }
        let root = PathBuf::from(format!("{dir}.parts"));
        let folder = root.join(format!("{:016x}", fingerprint.finish()));
        fs::create_dir_all(&folder)?;
        let first_path = folder.join("0.ts");
        if !first_path.is_file() {
            save(&first_path, &first)?;
        }
        progress.advance(first.len() as u64);
        let mut work = Vec::new();
        for (i, url) in segments.into_iter().enumerate().skip(1) {
            let path = folder.join(format!("{i}.ts"));
            if let Ok(meta) = fs::metadata(&path)
                && meta.len() >= 188
            {
                progress.advance(meta.len());
            } else {
                work.push((i, path, url));
            }
        }
        let mut jobs = JoinSet::new();
        for (index, path, url) in work {
            if jobs.len() >= 5
                && let Some(result) = jobs.join_next().await
            {
                result??;
            }
            let client = client.clone();
            let referer = referer.to_owned();
            let traffic = progress.clone();
            jobs.spawn(async move {
                let data = part(&client, &url, &referer, retries, &traffic)
                    .await
                    .map_err(|e| part_error(e, index, total))?;
                traffic.advance(save(&path, &data)?);
                Ok::<_, anyhow::Error>(())
            });
        }
        while let Some(result) = jobs.join_next().await {
            result??;
        }

        let routes = Router::new()
            .route(
                "/index.m3u8",
                get(move || {
                    std::future::ready((
                        [("content-type", "application/vnd.apple.mpegurl")],
                        manifest.clone(),
                    ))
                }),
            )
            .fallback_service(ServeDir::new(folder));
        let prefix = format!("/{}", Uuid::new_v4());
        let service = Router::new().nest(&prefix, routes);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let input = format!("http://{}{prefix}/index.m3u8", listener.local_addr()?);
        let mut server = JoinSet::new();
        server.spawn(async move {
            let _ = axum::serve(listener, service).await;
        });
        Ok(Cached {
            input,
            duration,
            folder: root,
            _server: server,
        })
    }
}

fn save(path: &std::path::Path, data: &[u8]) -> Result<u64> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)?;
    fs::rename(tmp, path)?;
    Ok(data.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn segment_failure_reports_position_and_keeps_cache() -> Result<()> {
        let routes = Router::new()
            .route("/one.ts", get(|| async { vec![0x47; 188] }))
            .route("/two.ts", get(|| async { StatusCode::SERVICE_UNAVAILABLE }))
            .route("/blocked.ts", get(|| async { StatusCode::FORBIDDEN }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = Url::parse(&format!("http://{}/", listener.local_addr()?))?;
        let server = tokio::spawn(async move { axum::serve(listener, routes).await });
        let client = Client::builder().no_proxy().build()?;
        let temp = env::temp_dir().join(Uuid::new_v4().to_string());
        let dir = temp.to_str().unwrap();
        for failed in ["two.ts", "blocked.ts"] {
            let vod = Vod {
                segments: vec![base.join("one.ts")?, base.join(failed)?],
                duration: 12.0,
                manifest: String::new(),
            };
            let result = vod
                .cache(&client, base.as_str(), dir, 0, &Progress::default())
                .await;
            let Err(error) = result else {
                panic!("不完整的分片不应进入合并")
            };
            if failed == "two.ts" {
                assert!(error.to_string().contains("第 2/2 个分片"));
                assert!(error.to_string().contains("HTTP 503"));
            } else {
                assert!(error.is::<AccessDenied>());
            }
        }
        let cache = temp.with_extension("parts");
        let folder = fs::read_dir(&cache)?.next().unwrap()?.path();
        assert_eq!(fs::read(folder.join("0.ts"))?, vec![0x47; 188]);
        assert!(!folder.join("1.ts").exists());
        fs::remove_dir_all(cache)?;
        server.abort();
        Ok(())
    }
}
