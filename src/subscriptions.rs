use super::*;
use reqwest::{Client, Url};
use rusqlite::OptionalExtension;
use std::collections::HashSet;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Filters {
    censorship: String,
    solo: bool,
    ai: bool,
    subtitles: String,
    uhd: bool,
    year: Option<u16>,
    duration: String,
    sort: String,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            censorship: "all".into(),
            solo: false,
            ai: true,
            subtitles: "off".into(),
            uhd: false,
            year: None,
            duration: "all".into(),
            sort: "daily".into(),
        }
    }
}

impl Filters {
    pub fn validate(&self) -> Result<()> {
        use chrono::Datelike;
        ensure!(
            matches!(self.censorship.as_str(), "all" | "censored" | "uncensored")
                && matches!(self.subtitles.as_str(), "off" | "exact" | "all")
                && matches!(
                    self.duration.as_str(),
                    "all" | "short" | "medium" | "long" | "veryLong"
                )
                && matches!(self.sort.as_str(), "daily" | "weekly" | "monthly" | "total"),
            "GetAV 筛选条件无效"
        );
        ensure!(
            self.year
                .is_none_or(|y| (2019..=Local::now().year()).contains(&i32::from(y))),
            "发行年份应为 2019 年至今年，或选择全部"
        );
        Ok(())
    }

    fn url(&self, page: u32) -> String {
        let mut url = Url::parse("https://getav.co/zh/hot").unwrap();
        {
            let mut query = url.query_pairs_mut();
            if self.ai {
                query.append_pair("uc", "1");
            }
            query
                .append_pair("page", &page.to_string())
                .append_pair("sort", &self.sort);
            if self.censorship != "all" {
                query.append_pair("censorship", &self.censorship);
            }
            if self.solo {
                query.append_pair("solo", "1");
            }
            if self.subtitles != "off" {
                query.append_pair("sub", "1");
                if self.subtitles == "all" {
                    query.append_pair("subMode", "all");
                }
            }
            if self.uhd {
                query.append_pair("4k", "1");
            }
            if let Some(year) = self.year {
                query.append_pair("year", &year.to_string());
            }
            if self.duration != "all" {
                query.append_pair("duration", &self.duration);
            }
        }
        url.into()
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Paging {
    per_scan: u32,
    limit: u32,
}

impl Default for Paging {
    fn default() -> Self {
        Self {
            per_scan: 2,
            limit: 0,
        }
    }
}

impl Paging {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=20).contains(&self.per_scan),
            "每轮扫描页数应为 1 至 20"
        );
        ensure!(self.limit <= 100_000, "扫描截止页应为 0 至 100000");
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Feed<'a> {
    GetAv(&'a Filters),
    Jable,
}

impl Feed<'_> {
    fn name(self) -> &'static str {
        match self {
            Self::GetAv(_) => "GetAV",
            Self::Jable => "Jable",
        }
    }

    fn url(self, page: u32) -> String {
        match self {
            Self::GetAv(f) => f.url(page),
            Self::Jable if page == 1 => sites::JABLE.to_owned(),
            Self::Jable => format!("{}{page}/", sites::JABLE),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Jable => "jable",
            Self::GetAv(f) if f.ai => "getav",
            Self::GetAv(f) => match f.censorship.as_str() {
                "uncensored" => "uncensored",
                "censored" => "censored",
                _ => "raw",
            },
        }
    }
}

pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "create table if not exists scan_progress(
        site text primary key, next_page integer not null check(next_page>=2)
    )",
    )?;
    Ok(())
}

pub fn save(db: &Connection, previous: &Config, c: &Config) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.execute(
        "insert or replace into settings values(1,?)",
        [serde_json::to_string(c)?],
    )?;
    if c.task_retries < previous.task_retries {
        tx.execute(
            "update jobs set status='failed',meta=json_remove(meta,'$.retry_at')
            where status='retrying' and attempts>?",
            [c.task_retries],
        )?;
    }
    if c.getav_filters != previous.getav_filters {
        tx.execute("delete from scan_progress where site='GetAV'", [])?;
    }
    if c.paging.limit != 0 && c.paging.limit != previous.paging.limit {
        tx.execute(
            "delete from scan_progress where next_page>?",
            [c.paging.limit],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn cursor(db: &Connection, site: &str) -> Result<u32> {
    Ok(db
        .query_row(
            "select next_page from scan_progress where site=?",
            [site],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(2))
}

pub fn next_pages(db: &Connection) -> Value {
    json!({"getav": cursor(db, "GetAV").ok(), "jable": cursor(db, "Jable").ok()})
}

// 只在整页入队成功后推进进度。即使所有影片都已入队，仍要继续检查下一页。
fn commit_page(
    app: &mut App,
    feed: Feed,
    page: u32,
    limit: u32,
    seen: &mut HashSet<String>,
    mut catalog: sites::Catalog,
) -> Result<Option<u32>> {
    let name = feed.name();
    let empty = catalog.links.is_empty();
    catalog.links.retain(|link| link.site == name);
    ensure!(empty || !catalog.links.is_empty(), "页面未找到本站影片链接");
    let (next, note) = if empty {
        (None, " · 没有符合条件的影片")
    } else if catalog.page != page || catalog.links.iter().all(|l| seen.contains(&l.url)) {
        catalog.links.clear();
        (None, " · 站点返回重复页，已停止翻页")
    } else if !catalog.has_next {
        (None, " · 已到末页")
    } else if limit != 0 && page >= limit {
        (None, " · 已到截止页")
    } else if page == 1 {
        (Some(cursor(&app.db, name)?), "")
    } else {
        (page.checked_add(1), "")
    };
    let tx = app.db.unchecked_transaction()?;
    let added = catalog
        .links
        .iter()
        .map(|link| app.add(&link.url, feed.hint(), &link.title))
        .sum::<Result<usize>>()?;
    tx.execute(
        "insert into scan_progress values(?,?) on conflict(site) do update set next_page=excluded.next_page
        where next_page!=excluded.next_page", params![name, next.unwrap_or(2)]
    )?;
    tx.commit()?;
    seen.extend(catalog.links.into_iter().map(|l| l.url));
    app.log(format!(
        "{name} · 第 {page} 页 · {} · 新增 {added} 项{note}",
        catalog.status
    ));
    Ok(next)
}

async fn scan_feed<F, Fut>(state: &Shared, feed: Feed<'_>, paging: Paging, mut fetch: F)
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = Result<sites::Catalog>>,
{
    let mut page = 1;
    let mut seen = HashSet::new();
    for _ in 0..paging.per_scan {
        if state.lock().await.scan {
            return;
        }
        let result = fetch(feed.url(page)).await;
        let mut app = state.lock().await;
        // 保存订阅或切换网络后，丢弃旧请求，交给下一轮使用新条件。
        if app.scan {
            return;
        }
        match result
            .and_then(|catalog| commit_page(&mut app, feed, page, paging.limit, &mut seen, catalog))
        {
            Ok(Some(next)) => page = next,
            Ok(None) => return,
            Err(e) => {
                app.log(format!(
                    "{} · 第 {page} 页 · {}",
                    feed.name(),
                    network::error_message(e)
                ));
                return;
            }
        }
    }
}

pub async fn run(state: Shared, c: Config, client: Client) {
    for (enabled, feed) in [
        (c.getav, Feed::GetAv(&c.getav_filters)),
        (c.jable, Feed::Jable),
    ] {
        if enabled {
            let client = &client;
            scan_feed(&state, feed, c.paging, |url| async move {
                sites::scan(client, &url).await
            })
            .await;
        }
    }
    state.lock().await.scanning = false;
}

#[cfg(test)]
mod tests;
