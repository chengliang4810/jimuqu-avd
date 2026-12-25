use super::*;
use regex::Regex;

#[derive(Clone, Serialize, Deserialize, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    #[default]
    Preferred,
    All,
    Uncensored,
    Chinese,
    Custom,
}
// 队列和媒体库使用相同的版本、画质顺序。
pub const PREFERRED_ORDER: &str =
    "case json_extract(meta,'$.kind')
       when 'U' then 4 when 'A' then 3 when 'X' then 2 when 'M' then 0
       else case json_extract(meta,'$.hint') when 'getav' then 3 when 'jable' then 0 else 1 end end desc,
     cast(json_extract(meta,'$.resolution') as integer) desc";
pub const OPTIONS: [&str; 6] = ["U-C", "M-C", "A-C", "U", "M", "A"];
pub fn order() -> Vec<String> {
    OPTIONS.iter().map(|s| s.to_string()).collect()
}

#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Version {
    pub code: String,
    pub kind: String,
    pub sub: String,
    pub file: String,
    #[serde(default)]
    pub edition: String,
    #[serde(default)]
    pub source: String,
    pub directory: Option<String>,
    #[serde(default)]
    pub resolution: String,
    pub label: String,
}
fn split(raw: &str) -> (&str, &str) {
    let Some((base, tail)) = raw.rsplit_once('-') else {
        return (raw, "");
    };
    if !matches!(
        tail,
        "C" | "CH" | "UC" | "U" | "AI" | "AIUC" | "UNCENSORED" | "LEAK" | "AIC" | "M"
    ) {
        return (raw, "");
    }
    let mut code = base;
    if matches!(tail, "C" | "CH")
        && let Some((stem, k)) = base.rsplit_once('-')
        && matches!(k, "U" | "AI" | "M" | "LEAK" | "UNCENSORED")
    {
        code = stem
    }
    if !code.bytes().any(|c| c.is_ascii_digit()) {
        return (raw, "");
    }
    (code, &raw[code.len() + 1..])
}
pub fn standard(raw: &str) -> String {
    let normalized = raw.replace('_', "-");
    let code = split(&normalized).0;
    let re = Regex::new(r"^([A-Z]{2,12})(\d{2,6})$").unwrap();
    re.replace(code, "$1-$2").into_owned()
}
impl Version {
    pub fn detect(raw: &str, site: &str, hint: &str, title: &str, tags: &[String]) -> Self {
        let raw = raw.replace('_', "-");
        let code = standard(&raw);
        let suffix = split(&raw).1;
        let text = format!("{} {}", title, tags.join(" "))
            .to_uppercase()
            .replace('無', "无")
            .replace('碼', "码")
            .replace('洩', "泄")
            .replace('馬', "马")
            .replace('賽', "赛")
            .replace('體', "体")
            .replace('簡', "简");
        let has = |keys: &[&str]| keys.iter().any(|key| text.contains(key));
        let (kind, name) = if site == "Jable" || hint == "censored" {
            ("M", "有码")
        } else if hint == "uncensored" {
            ("U", "无码")
        } else if hint == "getav"
            || suffix.starts_with("AI")
            || has(&[
                "AI去码",
                "AI 去码",
                "AI无码",
                "AI 无码",
                "AI解码",
                "AI 解码",
                "AI修复",
                "AI 修复",
                "去马赛克",
                "DECENSORED",
                "AI-UNCENSORED",
            ])
        {
            ("A", "AI 去码")
        } else if matches!(suffix, "U" | "U-C" | "UC" | "U-CH" | "LEAK" | "LEAK-C")
            || has(&["无码流出", "流出无码", "无码泄露", "無修正流出", "LEAKED"])
        {
            ("U", "无码流出")
        } else if suffix.starts_with('M')
            || has(&["有码", "有修正"])
            || (text.contains("CENSORED") && !text.contains("UNCENSORED"))
        {
            ("M", "有码")
        } else if suffix.starts_with("UNCENSORED") || has(&["无码", "无修正", "UNCENSORED"]) {
            ("X", "无码（类型待确认）")
        } else {
            ("O", "原版")
        };
        let (sub, subtitle) = if has(&["无字幕", "无字版", "无中字", "NO SUB", "RAW ONLY"])
        {
            ("R", "无字幕")
        } else if suffix.ends_with('C')
            || suffix.ends_with("CH")
            || has(&[
                "中字",
                "中文字幕",
                "中文翻译",
                "CHINESE SUB",
                "CHINESE-SUB",
                "简体中文",
                "繁体中文",
            ])
            || hint == "jable"
        {
            ("C", "中文字幕")
        } else {
            ("Q", "")
        };
        let label = if subtitle.is_empty() {
            name.to_string()
        } else {
            format!("{name} · {subtitle}")
        };
        let mut edition = format!("{code}-{kind}-{sub}");
        if kind == "X" || sub == "Q" {
            edition.push_str(&format!("~{site}~{raw}"))
        }
        Self {
            file: code.clone(),
            code,
            kind: kind.into(),
            sub: sub.into(),
            edition,
            source: site.to_owned(),
            directory: None,
            resolution: String::new(),
            label,
        }
    }
    // 分片和去重使用 edition。成片路径仅在同番号已有副本时加后缀。
    pub fn choose_file(&mut self, saved: &[(String, Version)]) {
        let used = |name: &str| saved.iter().any(|(_, v)| v.file == name);
        if !used(&self.code) {
            self.file.clone_from(&self.code);
            return;
        }
        let mut stem = format!("{}-{}", self.code, self.kind);
        if self.sub != "Q" {
            stem.push_str(&format!("-{}", self.sub));
        }
        if used(&stem) && !self.resolution.is_empty() {
            stem.push_str(&format!("-{}", self.resolution));
        }
        self.file.clone_from(&stem);
        let mut n = 2;
        while used(&self.file) {
            self.file = format!("{stem}-{n}");
            n += 1;
        }
    }
    pub fn available(&self) -> bool {
        storage::movie(self.directory.as_deref(), &self.file).is_ok_and(|dir| {
            fs::symlink_metadata(dir.join(format!("{}.mp4", self.file)))
                .is_ok_and(|f| f.is_file() && f.len() > 0)
        })
    }
    fn preference(&self, c: &Config) -> Option<usize> {
        if self.sub == "Q" || matches!(self.kind.as_str(), "O" | "X") {
            return None;
        }
        match c.policy {
            Policy::All | Policy::Preferred => None,
            Policy::Uncensored => Some(usize::from(self.kind == "U")),
            Policy::Chinese => Some(usize::from(self.sub == "C")),
            Policy::Custom => {
                let token = format!("{}{}", self.kind, if self.sub == "C" { "-C" } else { "" });
                c.order.iter().rev().position(|s| *s == token)
            }
        }
    }
    fn quality(&self) -> Option<u16> {
        self.resolution.strip_suffix('p')?.parse().ok()
    }

    pub fn higher_quality(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self
                .quality()
                .zip(other.quality())
                .is_some_and(|(a, b)| a > b)
    }

    pub fn beats(&self, other: &Self, c: &Config) -> bool {
        if self.code != other.code {
            return false;
        }
        if c.policy == Policy::Preferred {
            let rank = |v: &Self| match v.kind.as_str() {
                "U" => Some(3),
                "A" => Some(2),
                "M" => Some(1),
                _ => None,
            };
            return rank(self)
                .zip(rank(other))
                .is_some_and(|(a, b)| a > b || (a == b && self.higher_quality(other)));
        }
        self.preference(c)
            .zip(other.preference(c))
            .is_some_and(|(a, b)| a > b)
    }
}
pub fn saved(db: &Connection, code: &str) -> Result<Vec<(String, Version)>> {
    let mut stmt = db.prepare(
        "select id,meta from jobs where status='done' and json_extract(meta,'$.code')=?",
    )?;
    let rows = stmt.query_map([code], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    rows.map(|row| {
        let (id, meta) = row?;
        Ok((id, serde_json::from_str(&meta)?))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_names_keep_cache_identity_and_avoid_collisions() {
        let mut movie = Version::detect("MIDA-039", "GetAV", "getav", "", &[]);
        assert_eq!(movie.file, "MIDA-039");
        assert_eq!(movie.edition, "MIDA-039-A-Q~GetAV~MIDA-039");
        movie.resolution = "1080p".into();
        let mut saved = vec![];
        for name in [
            "MIDA-039",
            "MIDA-039-A",
            "MIDA-039-A-1080p",
            "MIDA-039-A-1080p-2",
        ] {
            movie.choose_file(&saved);
            assert_eq!(movie.file, name);
            assert_eq!(movie.edition, "MIDA-039-A-Q~GetAV~MIDA-039");
            saved.push((name.to_string(), movie.clone()));
        }
    }

    #[test]
    fn preferred_ranks_edition_then_resolution() {
        let c = Config::default();
        let video = |kind: &str, quality: &str| Version {
            code: "TEST-01".into(),
            kind: kind.into(),
            sub: "Q".into(),
            resolution: quality.into(),
            ..Default::default()
        };
        let uncensored = video("U", "720p");
        let ai_4k = video("A", "2160p");
        let ai_hd = video("A", "1080p");
        let other = video("M", "2160p");
        assert!(uncensored.beats(&ai_4k, &c));
        assert!(ai_4k.beats(&ai_hd, &c));
        assert!(ai_hd.beats(&other, &c));
        assert!(!other.beats(&ai_hd, &c));
        assert!(!ai_hd.beats(&ai_4k, &c));
        assert!(!ai_hd.beats(&ai_hd, &c));
        assert!(!ai_hd.beats(&video("A", ""), &c));
        assert!(!ai_hd.beats(
            &other,
            &Config {
                policy: Policy::All,
                ..c.clone()
            }
        ));
        assert!(!ai_4k.beats(
            &Version {
                code: "TEST-02".into(),
                ..other
            },
            &c
        ));
    }
}
