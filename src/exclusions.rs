use super::*;
use std::collections::HashSet;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
struct Rule {
    kind: String,
    value: String,
}

impl Rule {
    fn matches(&self, m: &Value) -> bool {
        let field = &m[&self.kind];
        let equals = |s: &str| s.trim().to_lowercase() == self.value.to_lowercase();
        match self.kind.as_str() {
            "title" => field
                .as_str()
                .is_some_and(|s| s.to_lowercase().contains(&self.value.to_lowercase())),
            "actors" | "genres" => field
                .as_array()
                .is_some_and(|items| items.iter().filter_map(Value::as_str).any(equals)),
            _ => field.as_str().is_some_and(equals),
        }
    }
}
fn rules(db: &Connection) -> Result<Vec<Rule>> {
    let mut st = db.prepare("select kind,value from exclusions order by rowid desc")?;
    Ok(st
        .query_map([], |r| {
            Ok(Rule {
                kind: r.get(0)?,
                value: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn excluded(db: &Connection, m: &Value) -> Result<bool> {
    if db.query_row(
        "select exists(select 1 from exclusion_hits where code=?)",
        [m["code"].as_str().unwrap_or("")],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(true);
    }
    Ok(rules(db)?.iter().any(|r| r.matches(m)))
}
pub fn remember(db: &Connection, m: &Value) -> Result<()> {
    for r in rules(db)?.iter().filter(|r| r.matches(m)) {
        db.execute(
            "insert or ignore into exclusion_hits values(?,?,?)",
            params![m["code"].as_str(), r.kind, r.value],
        )?;
    }
    Ok(())
}
pub fn parts(m: &Value) -> Result<()> {
    let Some(code) = m["code"].as_str() else {
        return Ok(());
    };
    if code.is_empty()
        || !code
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
    {
        return Ok(());
    }
    let root = std::path::Path::new(storage::TEMP);
    if !root.is_dir() {
        return Ok(());
    }
    for item in fs::read_dir(root)? {
        let item = item?;
        let name = item.file_name();
        let Some(stem) = name.to_str().and_then(|s| s.strip_suffix(".parts")) else {
            continue;
        };
        let Some(rest) = stem.strip_prefix(&format!("{code}-")) else {
            continue;
        };
        let suffix = rest.split('~').next().unwrap_or("");
        if !matches!(
            suffix.as_bytes(),
            [b'A' | b'M' | b'X' | b'U' | b'O', b'-', b'C' | b'R' | b'Q']
        ) {
            continue;
        }
        if let Some(key) = m["edition"].as_str().filter(|s| !s.is_empty()) {
            if key != stem {
                continue;
            }
        } else if !rest.starts_with(&format!("{}-", m["kind"].as_str().unwrap_or("?"))) {
            continue;
        }
        if item.file_type()?.is_dir() {
            // Only remove AVD segment files under a manifest fingerprint.
            let dir = item.path();
            for child in fs::read_dir(&dir)? {
                let child = child?;
                let key = child.file_name();
                let key = key.to_string_lossy();
                if !child.file_type()?.is_dir()
                    || key.len() != 16
                    || !key.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    continue;
                }
                let folder = child.path();
                for piece in fs::read_dir(&folder)? {
                    let piece = piece?;
                    let name = piece.file_name();
                    let name = name.to_string_lossy();
                    if piece.file_type()?.is_file()
                        && name.split_once('.').is_some_and(|(n, e)| {
                            !n.is_empty()
                                && n.bytes().all(|b| b.is_ascii_digit())
                                && matches!(e, "ts" | "tmp")
                        })
                    {
                        fs::remove_file(piece.path())?;
                    }
                }
                if fs::read_dir(&folder)?.next().is_none() {
                    fs::remove_dir(folder)?;
                }
            }
            if fs::read_dir(&dir)?.next().is_none() {
                fs::remove_dir(dir)?;
            }
        }
    }
    Ok(())
}

pub fn choices(db: &Connection, id: &str) -> Result<Value> {
    let s: String = db.query_row("select meta from jobs where id=?", [id], |r| r.get(0))?;
    let m: Value = serde_json::from_str(&s)?;
    Ok(
        json!({"actors":m["actors"],"genres":m["genres"],"studio":m["studio"],"series":m["series"],"code":m["code"]}),
    )
}

pub async fn action(app: &mut App, op: &str, v: Value) -> Result<Value> {
    if op == "rules" {
        return Ok(json!(rules(&app.db)?));
    }
    if op == "unblock" {
        let r: Rule = serde_json::from_value(v)?;
        app.db.execute(
            "delete from exclusions where kind=? and value=?",
            params![r.kind, r.value],
        )?;
        app.db.execute(
            "delete from exclusion_hits where kind=? and value=?",
            params![r.kind, r.value],
        )?;
        return Ok(json!(true));
    }
    let ids: HashSet<String> = serde_json::from_value(v["ids"].clone())?;
    let mut add: Vec<Rule> = serde_json::from_value(v["rules"].clone())?;
    ensure!(
        ids.len() + add.len() > 0 && ids.len() + add.len() <= 5000,
        "请选择任务或屏蔽条件"
    );
    for r in &mut add {
        r.value = r.value.trim().to_string();
        ensure!(
            matches!(
                r.kind.as_str(),
                "actors" | "code" | "studio" | "series" | "genres" | "title"
            ) && !r.value.is_empty()
                && r.value.chars().count() <= 200,
            "屏蔽条件无效"
        )
    }
    let mut targets = vec![];
    let mut preview = vec![];
    {
        let mut stmt = app.db.prepare(
            "select id,status,meta,site from jobs where status!='removed' order by rowid",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let m: Value = serde_json::from_str(&row.get::<_, String>(2)?)?;
            if !ids.contains(&id) && !add.iter().any(|r| r.matches(&m)) {
                continue;
            }
            let status: String = row.get(1)?;
            preview.push(json!({"id":id,"code":m["code"],"file":m["file"],"status":status,"site":row.get::<_,String>(3)?,"bytes":m["bytes"]}));
            targets.push((id, status, m));
        }
    }
    if op == "cleanup-preview" {
        return Ok(json!(preview));
    }
    ensure!(v["confirmed"] == json!(preview), "任务已变化，请重新预览");
    ensure!(!targets.is_empty() || !add.is_empty(), "任务已不存在");
    for (_, status, m) in &targets {
        if status == "done" {
            let version: Version = serde_json::from_value(m.clone())?;
            let dir = storage::movie(version.directory.as_deref(), &version.file)?;
            ensure!(
                dir.parent().is_some_and(std::path::Path::is_dir),
                "影片存储目录不可用"
            );
            if dir.try_exists()? {
                let video = dir.join(format!("{}.mp4", version.file));
                ensure!(
                    version.available()
                        && m["bytes"]
                            .as_u64()
                            .is_none_or(|n| video.metadata().is_ok_and(|v| v.len() == n)),
                    "影片文件已变更，已停止清理"
                );
            }
        }
    }
    for (id, status, m) in &targets {
        if let Some(h) = app.running.remove(id) {
            h.task.abort();
            let _ = h.task.await;
            app.db
                .execute("update jobs set status='paused' where id=?", [id])?;
        }
        parts(m)?;
        if status == "done" {
            storage::remove(&serde_json::from_value(m.clone())?)?;
        }
        app.db.execute("delete from jobs where id=?", [id])?;
    }
    let tx = app.db.transaction()?;
    for r in &add {
        tx.execute(
            "insert or ignore into exclusions(kind,value) values(?,?)",
            params![r.kind, r.value],
        )?;
    }
    for (_, _, m) in &targets {
        for r in add.iter().filter(|r| r.kind != "code" && r.matches(m)) {
            tx.execute(
                "insert or ignore into exclusion_hits values(?,?,?)",
                params![m["code"].as_str(), r.kind, r.value],
            )?;
        }
    }
    tx.commit()?;
    Ok(json!(targets.len()))
}
