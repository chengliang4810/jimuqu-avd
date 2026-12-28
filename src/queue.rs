use super::*;

pub fn default_retries() -> u32 {
    4
}

fn delay(attempt: u32) -> i64 {
    match attempt {
        0 => 60,
        1 => 300,
        2 => 900,
        _ => 1800,
    }
}

pub fn next_sql() -> String {
    format!("select id,coalesce(url,''),attempts,coalesce(json_extract(meta,'$.code'),''),coalesce(json_extract(meta,'$.hint'),''),
      case when json_type(meta,'$.directory') is null and attempts=0 and json_type(meta,'$.progress') is null
      then ?1 else json_extract(meta,'$.directory') end
      from jobs j where status in ('queued','retrying')
      and coalesce(json_extract(meta,'$.retry_at'),0)<=unixepoch()
      and not exists(select 1 from jobs r where r.status='running' and json_extract(r.meta,'$.code')=json_extract(j.meta,'$.code'))
      order by coalesce(json_extract(meta,'$.priority'),0) desc,
      coalesce(1.0*json_extract(meta,'$.progress.completed')/nullif(json_extract(meta,'$.progress.total'),0),0) desc,
      {},rowid limit 1",version::PREFERRED_ORDER)
}

// 只有调度线程能把任务变为 running，手动重试不能中断正在下载的任务。
pub fn retry(db: &Connection, ids: &Value) -> Result<usize> {
    Ok(db.execute(
        "update jobs set status='queued',attempts=0,error='',
       meta=json_set(json_remove(meta,'$.retry_at'),'$.priority',2)
       where status in ('retrying','failed','blocked','paused','cancelled','skipped')
       and id in (select value from json_each(?))",
        [ids.to_string()],
    )?)
}

pub fn failure(
    db: &Connection,
    id: &str,
    attempt: u32,
    limit: u32,
    blocked: bool,
    error: &str,
    progress: Value,
) -> Result<&'static str> {
    let status = if blocked {
        "blocked"
    } else if attempt < limit {
        "retrying"
    } else {
        "failed"
    };
    let wait = (status == "retrying").then(|| delay(attempt));
    // 连接失败时可能还没读取清单。保留上次有效的分片快照。
    let snapshot = (!progress["file"].as_bool().unwrap_or(false)
        && progress["completed"].as_u64().unwrap_or(0) > 0)
        .then(|| progress.to_string());
    db.execute(
        "update jobs set status=?1,error=?2,finished=unixepoch(),
        meta=json_set(case when ?3 is null then meta else json_set(meta,'$.progress',json(?3)) end,
        '$.retry_at',unixepoch()+?4) where id=?5 and status='running'",
        params![status, error, snapshot, wait, id],
    )?;
    Ok(status)
}

// 老队列只记录了错误文本和上次结束时间，升级时一次性恢复缓存统计。
pub fn restore(db: &Connection, root: &std::path::Path) -> Result<()> {
    let mut stmt = db.prepare(
        "select id,attempts,error,finished,json_extract(meta,'$.edition') from jobs
        where status='queued' and ((attempts>0 and error!='') or
           (json_extract(meta,'$.edition') is not null and json_extract(meta,'$.progress') is null))",
    )?;
    let old = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, u32>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, n, error, finished, edition) in old {
        let total = error
            .strip_prefix("第 ")
            .and_then(|s| s.split_once('/'))
            .and_then(|(_, s)| s.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0);
        let progress = edition.and_then(|e| cached(root, &e, total));
        if let Some(progress) = progress {
            db.execute(
                "update jobs set meta=json_set(meta,'$.progress',json(?)) where id=?",
                params![progress.to_string(), id],
            )?;
        }
        if n > 0 && !error.is_empty() {
            db.execute(
                "update jobs set status='retrying',meta=json_set(meta,'$.retry_at',?) where id=?",
                params![finished + delay(n - 1), id],
            )?;
        }
    }
    Ok(())
}

fn cached(root: &std::path::Path, edition: &str, total: u64) -> Option<Value> {
    if edition.is_empty() || edition.contains(['/', '\\', ':']) {
        return None;
    }
    let path = root.join(format!("{edition}.parts"));
    if path.is_symlink() {
        return None;
    }
    let mut folders = fs::read_dir(path)
        .ok()?
        .flatten()
        .filter(|f| f.file_type().is_ok_and(|t| t.is_dir()));
    let folder = folders.next()?;
    if folders.next().is_some() {
        return None;
    }
    let mut completed = 0;
    let mut bytes = 0;
    for part in fs::read_dir(folder.path()).ok()?.flatten() {
        let path = part.path();
        if path.extension().is_some_and(|x| x == "ts")
            && path
                .file_stem()?
                .to_str()?
                .parse::<u64>()
                .is_ok_and(|i| total == 0 || i < total)
            && !path.is_symlink()
            && let Ok(m) = part.metadata()
            && m.is_file()
            && m.len() >= 188
        {
            completed += 1;
            bytes += m.len();
        }
    }
    (completed > 0).then(|| json!({"file":false,"completed":completed,"total":total,"bytes":bytes}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::OptionalExtension;

    fn next(db: &Connection) -> Result<Option<String>> {
        Ok(db
            .query_row(&next_sql(), [None::<String>], |row| row.get(0))
            .optional()?)
    }

    #[test]
    fn delay_exhaustion_and_access_denied() -> Result<()> {
        let db = open_database(":memory:".as_ref())?;
        db.execute(
            "insert into jobs(id,status,meta) values('a','running','{\"code\":\"A\"}')",
            [],
        )?;
        for (attempt, wait) in [60, 300, 900, 1800, 1800].into_iter().enumerate() {
            db.execute(
                "update jobs set status='running', attempts=?",
                [attempt + 1],
            )?;
            assert_eq!(
                failure(&db, "a", attempt as u32, 5, false, "503", json!({}))?,
                "retrying"
            );
            assert_eq!(
                db.query_row(
                    "select json_extract(meta,'$.retry_at')-finished from jobs",
                    [],
                    |r| r.get::<_, i32>(0)
                )?,
                wait
            );
            assert_eq!(next(&db)?, None);
        }
        for (n, max, blocked, status) in [
            (4, 4, false, "failed"),
            (0, 0, false, "failed"),
            (0, 4, true, "blocked"),
        ] {
            db.execute("update jobs set status='running'", [])?;
            assert_eq!(
                failure(&db, "a", n, max, blocked, "test", json!({}))?,
                status
            );
            assert_eq!(next(&db)?, None);
        }
        Ok(())
    }

    #[test]
    fn lowering_limit_stops_pending_retries() -> Result<()> {
        let db = open_database(":memory:".as_ref())?;
        db.execute("insert into jobs(id,status,attempts) values('a','retrying',2),('b','queued',0),('c','retrying',1)",[])?;
        let c = Config {
            task_retries: 1,
            ..Config::default()
        };
        subscriptions::save(&db, &Config::default(), &c)?;
        let states = || {
            db.query_row(
                "select group_concat(status,',') from (select status from jobs order by id)",
                [],
                |r| r.get::<_, String>(0),
            )
        };
        assert_eq!(states()?, "failed,queued,retrying");
        subscriptions::save(
            &db,
            &c,
            &Config {
                task_retries: 0,
                ..c.clone()
            },
        )?;
        assert_eq!(states()?, "failed,queued,failed");
        Ok(())
    }

    #[test]
    fn resume_priority_and_manual_override() -> Result<()> {
        let db = open_database(":memory:".as_ref())?;
        for (id, completed) in [("a", 0), ("b", 90), ("c", 60)] {
            db.execute(
                "insert into jobs(id,status,meta) values(?,'running',?)",
                params![id, json!({"code":id}).to_string()],
            )?;
            failure(
                &db,
                id,
                0,
                4,
                false,
                "503",
                json!({"completed":completed,"total":100,"bytes":completed*188}),
            )?;
        }
        db.execute(
            "update jobs set status='queued',meta=json_remove(meta,'$.retry_at') where id='a'",
            [],
        )?;
        assert_eq!(next(&db)?.as_deref(), Some("a"));
        db.execute(
            "update jobs set meta=json_set(meta,'$.retry_at',unixepoch()) where id='b'",
            [],
        )?;
        assert_eq!(next(&db)?.as_deref(), Some("b"));
        db.execute(
            "insert into jobs(id,status,meta) values('dup','running','{\"code\":\"b\"}')",
            [],
        )?;
        assert_eq!(next(&db)?.as_deref(), Some("a"));
        assert_eq!(retry(&db, &json!(["c", "dup"]))?, 1);
        assert_eq!(next(&db)?.as_deref(), Some("c"));
        assert_eq!(
            db.query_row(
                "select json_extract(meta,'$.progress.completed') from jobs where id='c'",
                [],
                |r| r.get::<_, i32>(0)
            )?,
            60
        );
        Ok(())
    }

    #[test]
    fn restore_real_segments_once_and_keep_deadline() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("queue.db");
        let db = open_database(&path)?;
        let parts = dir.path().join("AB-1.parts/source");
        fs::create_dir_all(&parts)?;
        for i in [0, 2, 4, 15] {
            fs::write(parts.join(format!("{i}.ts")), [0x47; 188])?;
        }
        fs::write(parts.join("1.ts"), [1])?;
        db.execute("insert into jobs(id,status,meta,attempts,error,finished) values('a','queued',?,2,'第 2/10 个分片下载失败',unixepoch())",
         [json!({"code":"AB-1","edition":"AB-1"}).to_string()])?;
        restore(&db, dir.path())?;
        let read = |db: &Connection| {
            db.query_row("select json_extract(meta,'$.progress.bytes'),json_extract(meta,'$.progress.completed'),json_extract(meta,'$.retry_at')-finished from jobs where status='retrying'",[],|r| Ok((r.get::<_,i32>(0)?,r.get::<_,i32>(1)?,r.get::<_,i32>(2)?)))
        };
        assert_eq!(read(&db)?, (564, 3, 300));
        drop(db);
        let db = open_database(&path)?;
        assert_eq!(read(&db)?, (564, 3, 300));
        assert_eq!(next(&db)?, None);
        Ok(())
    }
}
