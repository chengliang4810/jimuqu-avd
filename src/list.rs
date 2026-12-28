use super::*;
use axum::extract::Query;
use rusqlite::OpenFlags;

const CODE: &str = "cast(json_extract(meta,'$.code') as text)";
const VISIBLE: &str = "status!='removed' and coalesce(json_extract(meta,'$.task_hidden'),0)=0";
const TITLE: &str =
    "lower(printf('%s %s',json_extract(meta,'$.code'),json_extract(meta,'$.title')))";
const MOVIE: &str = "lower(printf('%s %s %s %s %s %s %s %s',json_extract(meta,'$.code'),json_extract(meta,'$.title'),
    json_extract(meta,'$.label'),json_extract(meta,'$.studio'),json_extract(meta,'$.director'),
    json_extract(meta,'$.series'),json_extract(meta,'$.actors'),json_extract(meta,'$.genres')))";

pub fn create_indexes(db: &Connection) -> Result<()> {
    db.execute_batch(&format!(
        "create index if not exists task_page on jobs((status='cancelled') desc) where {VISIBLE};
         create index if not exists task_filters on jobs(status,site,json_extract(meta,'$.kind'),{TITLE}) where {VISIBLE};
         create index if not exists movie_filters on jobs({CODE},site,json_extract(meta,'$.kind'),{MOVIE}) where status='done';
         drop index if exists visible_jobs;
         drop index if exists task_titles;
         drop index if exists task_order;
         drop index if exists movie_terms;"
    ))?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum View {
    Tasks,
    Library,
}

#[derive(Deserialize)]
pub struct ListQuery {
    view: View,
    page: u32,
    size: u32,
    #[serde(default)]
    q: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    site: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    sort: String,
}

pub async fn read(Query(query): Query<ListQuery>) -> Response {
    let result = tokio::task::spawn_blocking(move || query.run()).await;
    reply(result.unwrap_or_else(|e| Err(e.into())))
}

impl ListQuery {
    fn run(self) -> Result<Value> {
        let mut db = Connection::open_with_flags(DATABASE, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        self.read_page(&mut db)
    }

    fn read_page(self, db: &mut Connection) -> Result<Value> {
        ensure!(
            self.page > 0 && (1..=100).contains(&self.size),
            "分页参数无效"
        );
        let q = self.q.trim();
        ensure!(q.chars().count() <= 200, "搜索内容最多 200 个字符");
        let mut filters = String::new();
        if !self.site.is_empty() {
            ensure!(matches!(self.site.as_str(), "GetAV" | "Jable"), "未知站点");
            filters.push_str(&format!(" and site='{}'", self.site));
        }
        if !self.kind.is_empty() {
            ensure!(
                matches!(self.kind.as_str(), "U" | "M" | "A" | "O" | "X"),
                "未知版本"
            );
            filters.push_str(&format!(" and json_extract(meta,'$.kind')='{}'", self.kind));
        }

        let tx = db.transaction()?;
        let mut counts = std::collections::BTreeMap::<String, u64>::new();
        let (from, total, order) = match self.view {
            View::Tasks => {
                let order = match self.sort.as_str() {
                    "" => "(status='cancelled'),rowid desc",
                    "active" => {
                        "case status when 'running' then 0 when 'queued' then 1 when 'retrying' then 1 when 'cancelled' then 3 else 2 end,rowid desc"
                    }
                    "oldest" => "rowid",
                    _ => anyhow::bail!("未知排序方式"),
                };
                ensure!(
                    matches!(
                        self.status.as_str(),
                        "" | "running"
                            | "queued"
                            | "retrying"
                            | "paused"
                            | "done"
                            | "failed"
                            | "blocked"
                            | "skipped"
                            | "cancelled"
                    ),
                    "任务状态无效"
                );
                // 统计口径包含搜索、站点和版本。切换状态时仍能看到其他状态的数量。
                let predicate =
                    format!("{VISIBLE} and (?1='' or instr({TITLE},lower(?1))){filters}");
                let mut stmt = tx.prepare(&format!(
                    "select status,count(*) from jobs indexed by task_filters where {predicate} group by status"
                ))?;
                let rows = stmt.query_map([q], |row| Ok((row.get(0)?, row.get(1)?)))?;
                for row in rows {
                    let (status, total) = row?;
                    counts.insert(status, total);
                }
                let source = if self.sort == "active" || !q.is_empty() || !filters.is_empty() {
                    "jobs indexed by task_filters"
                } else {
                    "jobs"
                };
                let mut from = format!("{source} where {predicate}");
                let total = if self.status.is_empty() {
                    counts.values().sum()
                } else {
                    from.push_str(&format!(" and status='{}'", self.status));
                    counts.get(&self.status).copied().unwrap_or_default()
                };
                (from, total, order)
            }
            View::Library => {
                let order = match self.sort.as_str() {
                    "" => "latest desc",
                    "oldest" => "latest",
                    "code" => "page.code",
                    _ => anyhow::bail!("未知排序方式"),
                };
                let from = format!(
                    "jobs indexed by movie_filters where status='done' and (?1='' or instr({MOVIE},lower(?1))){filters}"
                );
                let total = tx.query_row(
                    &format!("select count(distinct {CODE}) from {from}"),
                    [q],
                    |row| row.get(0),
                )?;
                (from, total, order)
            }
        };
        let pages = total.div_ceil(u64::from(self.size)).max(1);
        let page = u64::from(self.page).min(pages);
        let offset = (page - 1) * u64::from(self.size);
        let args = params![q, self.size, offset];
        let items = match self.view {
            View::Tasks => {
                let mut stmt = tx.prepare(&format!(
                    "select id,site,url,status,error,json_extract(meta,'$.code'),
                            json_extract(meta,'$.title'),json_extract(meta,'$.label'),
                            case when status in ('paused','queued','retrying','failed','blocked') then json_extract(meta,'$.progress') end,
                            json_extract(meta,'$.resolution'), attempts,json_extract(meta,'$.retry_at'),json_extract(meta,'$.priority')
                     from jobs where rowid in (
                       select rowid from {from} order by {order} limit ?2 offset ?3
                     ) order by {order}"
                ))?;
                let rows = stmt.query_map(args, |r| {
                    let text = |i| r.get::<_, String>(i);
                    let field = |i| r.get::<_, Option<String>>(i);
                    let progress = field(8)?.and_then(|s| serde_json::from_str::<Value>(&s).ok());
                    Ok(json!({
                        "id":text(0)?, "site":text(1)?, "url":text(2)?, "status":text(3)?,
                        "error":text(4)?, "code":text(5)?, "title":field(6)?, "label":field(7)?,
                        "attempts":r.get::<_,u32>(10)?, "retry_at":r.get::<_,Option<i64>>(11)?, "priority":r.get::<_,Option<i32>>(12)?, "progress":progress, "resolution":field(9)?
                    }))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            }
            View::Library => {
                // 番号排序直接读索引。按添加顺序时先分页，再取本页番号，避免逐行解析影片 JSON。
                let page_query = if self.sort == "code" {
                    format!(
                        "select distinct {CODE} as code from {from}
                             order by code collate binary limit ?2 offset ?3"
                    )
                } else {
                    format!(
                        "select {CODE} as code, latest from (
                                select max(rowid) as latest from {from}
                                group by {CODE} order by {order} limit ?2 offset ?3
                             ) selected join jobs on jobs.rowid=selected.latest"
                    )
                };
                let mut stmt = tx.prepare(&format!(
                    "with page as ({page_query})
                     select j.id,json_extract(j.meta,'$.code'),json_extract(j.meta,'$.title'),
                            json_extract(j.meta,'$.file'),
                            (select json_group_array(json_extract(meta,'$.label') order by {preferred}, rowid desc)
                             from jobs indexed by movie_filters where status='done' and {CODE}=page.code),
                            json_extract(j.meta,'$.resolution')
                     from page join jobs j on j.rowid=(
                        select rowid from jobs indexed by movie_filters where status='done' and {CODE}=page.code
                            and (?1='' or instr({MOVIE},lower(?1))){filters}
                        order by {preferred}, rowid desc limit 1
                     ) order by {order}",
                     preferred = version::PREFERRED_ORDER
                ))?;
                let rows = stmt.query_map(args, |r| {
                    let text = |i| r.get::<_, String>(i);
                    Ok((
                        text(0)?,
                        text(1)?,
                        text(2)?,
                        text(3)?,
                        text(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                })?;
                rows.map(|row| {
                    let (id, code, title, file, labels, resolution) = row?;
                    let labels = serde_json::from_str::<Vec<String>>(&labels)?;
                    Ok(json!({"id":id,"code":code,"title":title,"file":file,"labels":labels,"resolution":resolution}))
                })
                .collect::<Result<Vec<_>>>()?
            }
        };
        Ok(json!({"items":items,"total":total,"page":page,"size":self.size,"counts":counts}))
    }
}

pub fn versions(db: &Connection, code: &str) -> Result<Value> {
    let mut stmt = db.prepare(&format!(
        "select id,site,meta from jobs indexed by movie_filters where status='done' and {CODE}=?
         order by {},rowid desc",
        version::PREFERRED_ORDER
    ))?;
    let entries = stmt
        .query_map([code], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .map(|row| {
            let (id, site, meta) = row?;
            let meta = serde_json::from_str::<Value>(&meta)?;
            Ok(json!({"id":id,"site":site,"meta":meta}))
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(!entries.is_empty(), "影片已移出媒体库");
    Ok(Value::Array(entries))
}

pub fn batch(db: &Connection, ids: &Value) -> Result<Value> {
    ensure!(
        ids.as_array()
            .is_some_and(|a| (1..=5000).contains(&a.len()) && a.iter().all(Value::is_string)),
        "无效的任务列表"
    );
    let count = queue::retry(db, ids)?;
    Ok(json!(count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Result<Connection> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("create table jobs(id text primary key, status text, site text, url text default '', attempts integer default 0, error text default '', meta text);")?;
        create_indexes(&db)?;
        for (i, (code, site, kind, status, hidden)) in [
            ("B-02", "Jable", "M", "done", false),
            ("A-01", "Jable", "M", "done", false),
            ("B-02", "GetAV", "A", "done", false),
            ("C-03", "Jable", "M", "running", false),
            ("D-04", "Jable", "M", "failed", false),
            ("E-05", "Jable", "M", "failed", true),
            ("F-06", "Jable", "M", "removed", false),
        ]
        .into_iter()
        .enumerate()
        {
            let meta = json!({"code":code,"label":kind,"kind":kind,"file":code,"title":"样片","task_hidden": hidden});
            db.execute(
                "insert into jobs(id,status,site,meta) values(?1,?2,?3,?4)",
                params![i.to_string(), status, site, meta.to_string()],
            )?;
        }
        Ok(db)
    }

    fn read(db: &mut Connection, options: Value) -> Result<Value> {
        let mut query = json!({"view":"tasks","page":1,"size":1});
        query
            .as_object_mut()
            .unwrap()
            .extend(options.as_object().unwrap().clone());
        serde_json::from_value::<ListQuery>(query)?.read_page(db)
    }

    #[test]
    fn counts_follow_search_site_and_kind_across_pages() -> Result<()> {
        let db = &mut sample()?;
        let page = read(
            db,
            json!({"status":"failed","site":"Jable","kind":"M","q":"样片"}),
        )?;
        assert_eq!(page["total"], 1);
        assert_eq!(page["counts"], json!({"failed":1,"done":2,"running":1}));
        assert_eq!(page["items"][0]["code"], "D-04");
        assert_eq!(
            read(db, json!({"sort":"active"}))?["items"][0]["code"],
            "C-03"
        );
        assert_eq!(
            read(db, json!({"q":"b-02","kind":"A"}))?["counts"],
            json!({"done":1})
        );
        assert_eq!(read(db, json!({"q":"C-03","status":"done"}))?["total"], 0);
        assert!(read(db, json!({"sort":"foo"})).is_err());
        Ok(())
    }

    #[test]
    fn library_matches_a_version_and_preserves_other_editions() -> Result<()> {
        let db = &mut sample()?;
        let page = read(
            db,
            json!({"view":"library","sort":"code","page":2,"kind":"M"}),
        )?;
        assert_eq!(page["total"], 2);
        assert_eq!(page["items"][0]["code"], "B-02");
        assert_eq!(page["items"][0]["id"], "0");
        assert_eq!(page["items"][0]["labels"], json!(["A", "M"]));
        assert_eq!(
            read(db, json!({"view":"library","site":"GetAV"}))?["items"][0]["id"],
            "2"
        );
        assert_eq!(
            read(db, json!({"view":"library","sort":"oldest"}))?["items"][0]["code"],
            "A-01"
        );
        assert_eq!(
            read(db, json!({"view":"library","kind":"A","site":"Jable"}))?["total"],
            0
        );
        assert!(read(db, json!({"view":"library","sort":"bad"})).is_err());
        Ok(())
    }
}
