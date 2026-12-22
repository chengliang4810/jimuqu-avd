use super::*;

pub(super) async fn supplement(
    client: &Client,
    c: &Config,
    m: &mut Movie,
) -> (String, Vec<stills::Sample>) {
    if c.enrich
        && let Ok(extra) = page(
            client,
            &format!("https://www.javbus.com/{}", m.version.code),
        )
        .await
        && let Some(samples) = stills::javbus(&extra, &m.version.code)
    {
        parse(&extra.html, extra.url.as_str(), m);
        return (extra.url.to_string(), samples);
    }
    (String::new(), Vec::new())
}

pub(super) async fn portraits(client: &Client, c: &Config, m: &Movie, dir: &str) {
    if !c.avatars {
        return;
    }
    for (i, (url, referer)) in m.portraits.iter().enumerate() {
        let path = format!("{dir}/actors/{i}.jpg");
        if !url.is_empty() && !std::path::Path::new(&path).is_file() {
            let _ = image(client, url, &path, referer).await;
        }
    }
}

fn number(photo: &stills::Still) -> &str {
    photo.file.split('.').next().unwrap_or_default()
}

pub async fn refresh(client: &Client, c: &Config, url: &str, saved: &str) -> Result<Value> {
    let old: Movie = serde_json::from_str(saved)?;
    let (raw, site, _) = identify(url)?;
    ensure!(
        old.version.available() && version::standard(&raw) == old.version.code,
        "本地影片与番号不匹配"
    );
    let detail = page(client, url).await?;
    let (actual, source, _) = identify(detail.url.as_str())?;
    ensure!(
        site == source && version::standard(&actual) == old.version.code,
        "详情页与影片番号不匹配"
    );
    let mut m = Movie {
        version: old.version,
        bytes: old.bytes,
        resolution: old.resolution,
        duration: old.duration,
        portraits: vec![Default::default(); old.actors.len()],
        actors: old.actors,
        stills: old.stills,
        ..Default::default()
    };
    parse(&detail.html, detail.url.as_str(), &mut m);
    if site == "GetAV" {
        let code = m.version.code.clone();
        ensure!(
            getav::details(&detail, &code, &mut m).is_some(),
            "未找到对应的影片资料"
        );
        m.duration = old.duration;
    }
    ensure!(!m.title.is_empty(), "未获取到影片标题");
    let (referer, samples) = supplement(client, c, &mut m).await;
    if m.plot.is_empty() && valid_plot(&old.plot, &old.title) {
        m.plot = old.plot
    }
    if m.date.is_empty() {
        m.date = old.date
    }
    if m.studio.is_empty() {
        m.studio = old.studio
    }
    if m.director.is_empty() {
        m.director = old.director
    }
    m.series = m.series.or(old.series);
    for genre in old.genres {
        m.add_genre(&genre)
    }
    let root = m.version.directory.as_deref();
    if let Some(directory) = root {
        storage::check(directory).await?;
    }
    let dir = storage::movie(root, &m.version.file)?
        .to_string_lossy()
        .into_owned();
    let temp = storage::temporary(root)?;
    portraits(client, c, &m, &dir).await;
    if !samples.is_empty() {
        let staging = format!("{temp}/refresh-{}", Uuid::new_v4());
        let images = stills::save(client, &referer, samples, &staging).await;
        let result = merge_stills(&mut m.stills, images, &staging, &dir);
        let _ = fs::remove_dir_all(staging);
        result?;
    }
    let file = &m.version.file;
    let path = format!("{dir}/{file}.nfo");
    let tmp = format!("{temp}/{}.nfo", Uuid::new_v4());
    fs::write(&tmp, nfo(&m, file, site, &dir))?;
    fs::rename(tmp, path)?;
    Ok(serde_json::to_value(m)?)
}

fn merge_stills(
    saved: &mut Vec<stills::Still>,
    images: Vec<stills::Still>,
    staging: &str,
    dir: &str,
) -> Result<()> {
    if images.is_empty() {
        return Ok(());
    }
    ensure!(fs::exists(dir)?, "影片目录不存在");
    fs::create_dir_all(format!("{dir}/stills"))?;
    for image in images {
        let existing = saved.iter_mut().find(|p| number(p) == number(&image));
        if let Some(old) = &existing
            && (!old.thumbnail || image.thumbnail)
            && fs::exists(format!("{dir}/{}", old.file))?
        {
            continue;
        }
        fs::rename(
            format!("{staging}/{}", image.file),
            format!("{dir}/{}", image.file),
        )?;
        match existing {
            Some(old) => *old = image,
            None => saved.push(image),
        }
    }
    saved.sort_unstable_by(|a, b| a.file.cmp(&b.file));
    Ok(())
}
