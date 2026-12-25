use super::*;

fn movie<'a>(tree: &'a Value, code: &str) -> Option<&'a Value> {
    match tree {
        Value::Array(items) => items.iter().find_map(|item| movie(item, code)),
        Value::Object(map) => {
            if let Some(item) = map.get("movie")
                && item["id"]
                    .as_str()
                    .is_some_and(|id| id.eq_ignore_ascii_case(code))
            {
                return Some(item);
            }
            map.values().find_map(|item| movie(item, code))
        }
        _ => None,
    }
}

fn text<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or_default().trim()
}

fn read_metadata(item: &Value, base: &Url, m: &mut Movie) {
    for key in ["poster", "cover", "localCover"] {
        artwork::candidate(m, base, text(item, key));
    }
    let title = text(item, "title");
    if !title.is_empty() {
        m.title = title.to_owned();
    }
    m.plot = ["plot", "description", "plotEn"]
        .iter()
        .map(|k| text(item, k))
        .find(|p| valid_plot(p, &m.title))
        .unwrap_or_default()
        .to_owned();
    m.date = text(item, "date")
        .trim_start_matches("$D")
        .get(..10)
        .unwrap_or_default()
        .to_owned();
    m.studio = text(&item["producer"], "name").to_owned();
    m.director = text(&item["director"], "name").to_owned();
    m.series = item["series"]["name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    m.duration = item["durationSeconds"].as_u64().unwrap_or_default();
    if let Some(genres) = item["genres"].as_array() {
        for genre in genres {
            m.add_genre(text(genre, "name"));
        }
    }
    if let Some(people) = item["stars"].as_array() {
        for person in people {
            let avatar = text(person, "localAvatar");
            let portrait = if avatar.is_empty() {
                String::new()
            } else {
                base.join(avatar).map(String::from).unwrap_or_default()
            };
            m.add_actor(text(person, "name"), portrait, base.as_str());
        }
    }
}

fn source(item: &Value, ai: bool) -> Option<(String, u16)> {
    item["videoSources"]
        .as_array()?
        .iter()
        .filter_map(|entry| {
            let (version, quality) = text(entry, "type").rsplit_once('_')?;
            let uc = version == "uc" || version.starts_with("uc-");
            if (ai && !uc) || (!ai && version != "raw") {
                return None;
            }
            let url = Url::parse(text(entry, "url")).ok()?;
            if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
                return None;
            }
            let quality = match quality.to_ascii_lowercase().as_str() {
                "4k" | "2160p" => 2160,
                "1080p" => 1080,
                "720p" => 720,
                "480p" => 480,
                "360p" => 360,
                "240p" => 240,
                _ => return None,
            };
            Some((
                (quality, entry["priority"].as_i64().unwrap_or_default()),
                url,
            ))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|((height, _), url)| (url.into(), height))
}

pub(super) fn details(page: &Page, code: &str, m: &mut Movie) -> Option<Value> {
    let document = Html::parse_document(&page.html);
    for script in document.select(&sel("script:not([src])")) {
        let body = script.inner_html();
        if !body.contains("videoSources") {
            continue;
        }
        let Some((_, args)) = body.split_once("self.__next_f.push(") else {
            continue;
        };
        let Some((args, _)) = args.rsplit_once(')') else {
            continue;
        };
        let Ok((1, payload)) = serde_json::from_str::<(u8, String)>(args) else {
            continue;
        };
        for line in payload.lines().filter(|line| line.contains("videoSources")) {
            let Some((_, data)) = line.split_once(':') else {
                continue;
            };
            let Ok(tree) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            let Some(item) = movie(&tree, code) else {
                continue;
            };
            read_metadata(item, &page.url, m);
            return Some(item.clone());
        }
    }
    None
}
pub(super) fn load(page: &Page, code: &str, hint: &str, m: &mut Movie) -> Result<Option<String>> {
    let ai = hint == "getav";
    let Some(item) = details(page, code, m) else {
        ensure!(!ai, "GetAV 未找到与番号匹配的 AI 去码片源");
        return Ok(None);
    };
    let (stream, height) = source(&item, ai).ok_or_else(|| {
        anyhow::anyhow!(
            "GetAV 未提供{}正片来源",
            if ai { "AI 去码版" } else { "原版" }
        )
    })?;
    m.version.resolution = format!("{height}p");
    Ok(Some(stream))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_4k_in_requested_edition_then_highest_available() {
        for spelling in ["uc_4K", "uc_2160p", "uc-ltx_4k"] {
            let mut item = json!({"videoSources":[
                {"type":"uc_720p","url":"https://media.example/sd","priority":99},
                {"type":"uc_1080p","url":"https://media.example/hd","priority":8},
                {"type":"raw_4k","url":"https://media.example/raw","priority":100},
                {"type":spelling,"url":"https://media.example/4k","priority":1}
            ]});
            assert_eq!(
                source(&item, true),
                Some(("https://media.example/4k".into(), 2160))
            );
            assert_eq!(
                source(&item, false),
                Some(("https://media.example/raw".into(), 2160))
            );
            item["videoSources"].as_array_mut().unwrap().pop();
            assert_eq!(
                source(&item, true),
                Some(("https://media.example/hd".into(), 1080))
            );
        }
    }
}
