use super::*;
use axum::extract::Query;
use rusqlite::OpenFlags;

const CODE: &str = "cast(json_extract(meta,'$.code') as text)";
const TITLE: &str =
    "lower(printf('%s %s',json_extract(meta,'$.code'),json_extract(meta,'$.title')))";
const MOVIE: &str = "lower(printf('%s %s %s %s %s %s %s %s',json_extract(meta,'$.code'),json_extract(meta,'$.title'),
    json_extract(meta,'$.label'),json_extract(meta,'$.studio'),json_extract(meta,'$.director'),
    json_extract(meta,'$.series'),json_extract(meta,'$.actors'),json_extract(meta,'$.genres')))";

pub fn create_indexes(db: &Connection) -> Result<()> {
    db.execute_batch(&format!(
        "create index if not exists visible_jobs on jobs((status!='removed'));
         create index if not exists task_titles on jobs({TITLE}) where status!='removed';
         create index if not exists task_order on jobs((status='cancelled') desc) where status!='removed';
         create index if not exists movie_terms on jobs({CODE},{MOVIE}) where status='done';"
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
}

pub async fn read(Query(query): Query<ListQuery>) -> Response {
    let result = tokio::task::spawn_blocking(move || query.run()).await;
    reply(result.unwrap_or_else(|e| Err(e.into())))
}

impl ListQuery {
    fn run(self) -> Result<Value> {
        ensure!(
            self.page > 0 && (1..=100).contains(&self.size),
            "分页参数无效"
        );
        let q = self.q.trim();
        ensure!(q.chars().count() <= 200, "搜索内容最多 200 个字符");
        let mut db = Connection::open_with_flags(DATABASE, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let tx = db.transaction()?;
        let (count, from) = match self.view {
            View::Tasks if q.is_empty() => (
                "count(*)".to_owned(),
                "jobs where status!='removed' and ?1=''".to_owned(),
            ),
            View::Tasks => (
                "count(*)".to_owned(),
                format!(
                    "jobs indexed by task_titles where status!='removed' and instr({TITLE},lower(?1))"
                ),
            ),
            View::Library => (
                format!("count(distinct {CODE})"),
                format!(
                    "jobs indexed by movie_terms where status='done' and (?1='' or instr({MOVIE},lower(?1)))"
                ),
            ),
        };
        let total: u64 = tx.query_row(&format!("select {count} from {from}"), [q], |row| {
            row.get(0)
        })?;
        let pages = total.div_ceil(u64::from(self.size)).max(1);
        let page = u64::from(self.page).min(pages);
        let offset = (page - 1) * u64::from(self.size);
        let args = params![q, self.size, offset];
        let items = match self.view {
            View::Tasks => {
                let mut stmt = tx.prepare(&format!(
                    "select id,site,url,status,error,json_extract(meta,'$.code'),
                            json_extract(meta,'$.title'),json_extract(meta,'$.label'),
                            case when status='paused' then json_extract(meta,'$.progress') end,
                            json_extract(meta,'$.resolution')
                     from jobs where rowid in (
                       select rowid from {from} order by (status='cancelled'),rowid desc limit ?2 offset ?3
                     ) order by (status='cancelled'),rowid desc"
                ))?;
                let rows = stmt.query_map(args, |r| {
                    let text = |i| r.get::<_, String>(i);
                    let field = |i| r.get::<_, Option<String>>(i);
                    let progress = field(8)?.and_then(|s| serde_json::from_str::<Value>(&s).ok());
                    Ok(json!({
                        "id":text(0)?, "site":text(1)?, "url":text(2)?, "status":text(3)?,
                        "error":text(4)?, "code":text(5)?, "title":field(6)?, "label":field(7)?,
                        "progress":progress, "resolution":field(9)?
                    }))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            }
            View::Library => {
                let mut stmt = tx.prepare(&format!(
                    "with page as (
                        select {CODE} as code, max(rowid) as latest from {from}
                        group by {CODE} order by latest desc limit ?2 offset ?3
                     )
                     select j.id,json_extract(j.meta,'$.code'),json_extract(j.meta,'$.title'),
                            json_extract(j.meta,'$.file'),
                            (select json_group_array(json_extract(meta,'$.label') order by {order}, rowid desc)
                             from jobs where status='done' and json_extract(meta,'$.code')=page.code),
                            json_extract(j.meta,'$.resolution')
                     from page join jobs j on j.rowid=(
                        select rowid from jobs where status='done' and json_extract(meta,'$.code')=page.code
                            and (?1='' or instr({MOVIE},lower(?1)))
                        order by {order}, rowid desc limit 1
                     ) order by page.latest desc",
                     order = version::PREFERRED_ORDER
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
        Ok(json!({"items":items,"total":total,"page":page,"size":self.size}))
    }
}

pub fn versions(db: &Connection, code: &str) -> Result<Value> {
    let mut stmt = db.prepare(&format!(
        "select id,site,meta from jobs where status='done' and json_extract(meta,'$.code')=?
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

pub fn queue_preview(db: &Connection, v: &Value) -> Result<Value> {
    let q = v["q"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("缺少搜索条件"))?
        .trim();
    let limit = v["limit"].as_u64().unwrap_or(0);
    ensure!(
        q.chars().count() <= 200 && (1..=5000).contains(&limit),
        "请输入 1 到 5000 的整数"
    );
    let mut stmt = db.prepare(&format!("select id from jobs where status='queued' and (?1='' or instr({TITLE},lower(?1))) order by rowid desc limit ?2"))?;
    let ids = stmt
        .query_map(params![q, limit], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!(ids))
}

pub fn cancel_batch(db: &Connection, ids: &Value) -> Result<Value> {
    ensure!(
        ids.as_array()
            .is_some_and(|a| (1..=5000).contains(&a.len()) && a.iter().all(Value::is_string)),
        "无效的任务列表"
    );
    // Only cancel rows from the confirmed preview that are still queued.
    let count = db.execute(
        "update jobs set status='cancelled',attempts=0,error='',meta=json_remove(meta,'$.progress')
        where status='queued' and id in (select value from json_each(?))",
        [ids.to_string()],
    )?;
    Ok(json!(count))
}

#[test]
fn batch_cancel_preserves_started_and_new_jobs() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db.execute_batch("create table jobs(id text primary key,status text default 'queued',attempts integer,error text,meta text default '{}');
        insert into jobs(id) values('a'),('b'),('c'),('d');
        update jobs set meta=json_object('title','Test%_') where id!='d';")?;
    let ids = queue_preview(&db, &json!({"q":"test%_","limit":2}))?;
    assert_eq!(ids, json!(["c", "b"]));
    db.execute_batch(
        "update jobs set status='running' where id='b'; insert into jobs(id) values('e');",
    )?;
    assert_eq!(cancel_batch(&db, &ids)?, 1);
    assert_eq!(cancel_batch(&db, &ids)?, 0);
    assert_eq!(
        queue_preview(&db, &json!({"q":"","limit":5000}))?,
        json!(["e", "d", "a"])
    );
    assert!(cancel_batch(&db, &json!([])).is_err());
    Ok(())
}
