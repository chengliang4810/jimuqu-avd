mod exclusions;
mod version;
use version::{Policy, Version};
mod auth;
mod console;
mod list;
mod network;
mod queue;
mod sites;
mod storage;
mod subscriptions;
use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{Local, SecondsFormat};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{env, fs, sync::Arc, time::Duration};
use tokio::sync::Mutex;
use tower_http::services::ServeDir;
use uuid::Uuid;

const DATABASE: &str = "library/avd.db";

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Config {
    jable: bool,
    getav: bool,
    #[serde(default)]
    getav_filters: subscriptions::Filters,
    #[serde(default)]
    paging: subscriptions::Paging,
    minutes: u32,
    parallel: usize,
    retries: u32,
    #[serde(default = "queue::default_retries")]
    task_retries: u32,
    retain: usize,
    directory: Option<String>,
    #[serde(default)]
    policy: Policy,
    #[serde(default = "version::order")]
    order: Vec<String>,
    enrich: bool,
    mode: String,
    proxy: String,
    subscription: String,
    node: String,
    timeout: u64,
    avatars: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            jable: false,
            getav: false,
            getav_filters: Default::default(),
            paging: Default::default(),
            minutes: 10,
            parallel: 3,
            retries: 2,
            task_retries: queue::default_retries(),
            retain: 0,
            directory: None,
            policy: Policy::Preferred,
            order: version::order(),
            enrich: true,
            mode: "direct".into(),
            proxy: String::new(),
            subscription: String::new(),
            node: String::new(),
            timeout: 40,
            avatars: true,
        }
    }
}
#[derive(Serialize)]
struct LogEntry {
    timestamp: String,
    message: String,
}
impl LogEntry {
    fn record(message: String) -> Self {
        let timestamp = Local::now().to_rfc3339_opts(SecondsFormat::Millis, false);
        eprintln!("[{timestamp}] {message}");
        Self { timestamp, message }
    }
}
struct App {
    db: Connection,
    c: Config,
    auth: auth::Access,
    net: network::Net,
    preview: Option<Arc<network::Subscription>>,
    scan: bool,
    scanning: bool,
    logs: Vec<LogEntry>,
    running: std::collections::HashMap<String, ActiveJob>,
}
struct ActiveJob {
    task: tokio::task::JoinHandle<()>,
    progress: sites::Progress,
}
type Shared = Arc<Mutex<App>>;
impl App {
    fn log(&mut self, message: String) {
        self.logs.insert(0, LogEntry::record(message));
        self.logs.truncate(80);
    }
    fn add(&self, url: &str, subscription: &str, title: &str) -> Result<usize> {
        let (raw, site, url) = sites::identify(url)?;
        let code = version::standard(&raw);
        let manual = subscription.is_empty();
        if exclusions::excluded(&self.db, &json!({"code":code,"title":title}))? {
            ensure!(!manual, "该影片已屏蔽，请先解除屏蔽");
            return Ok(0);
        }
        let hint = if site == "GetAV" && manual {
            if reqwest::Url::parse(&url)?
                .query_pairs()
                .any(|(key, value)| key == "uc" && value == "0")
            {
                "raw"
            } else {
                "getav"
            }
        } else {
            subscription
        };
        let version = Version::detect(&raw, site, hint, "", &[]);
        // 不同筛选和手动添加可能指向同一个原版，复用同一个任务。
        let key = if matches!(hint, "censored" | "uncensored") {
            Version::detect(&raw, site, "raw", "", &[]).kind
        } else {
            version.kind.clone()
        };
        let id = format!("{code}~{site}~{raw}~{key}");
        let added = self.db.execute(
            "insert into jobs(id,site,url,status,meta) values(?,?,?,'queued',?)
             on conflict(id) do update set status='queued',attempts=0,error='',meta=excluded.meta,url=excluded.url
             where jobs.status in ('removed','skipped') and ?",
            params![id, site, url, json!({"code":code,"hint":hint,"kind":version.kind,"label":version.label,"title":title}).to_string(),manual],
        )?;
        if added == 0 && !manual && !title.is_empty() {
            self.db.execute(
                "update jobs set meta=json_set(meta,'$.title',?1) where id=?2
                 and status in ('queued','retrying','paused','failed','blocked')
                 and coalesce(json_extract(meta,'$.title'),'')=''",
                params![title, id],
            )?;
        }
        Ok(added)
    }
    fn snapshot(&self) -> Value {
        let progress = self
            .running
            .iter()
            .map(|(id, job)| (id.clone(), job.progress.snapshot(true)))
            .collect::<serde_json::Map<_, _>>();
        let mut config = self.c.clone();
        if !config.subscription.is_empty() {
            config.subscription = "••••••".into()
        }
        let nodes = self
            .net
            .subscription
            .as_ref()
            .map_or(&[][..], |s| s.nodes.as_slice());
        json!({"offline":self.net.offline,"now":Local::now().timestamp(),"config":config,"revision":self.db.total_changes(),"progress":progress,
            "logs":self.logs,"nodes":nodes,"scanning":self.scanning,
            "next_pages":subscriptions::next_pages(&self.db)})
    }
    fn remove_version(&self, id: &str, version: &Version) -> Result<()> {
        storage::remove(version)?;
        self.db
            .execute("update jobs set status='removed' where id=?", [id])?;
        Ok(())
    }
    fn prune(&self, changed: Option<&str>) -> Result<()> {
        if !matches!(self.c.policy, Policy::All | Policy::Preferred) {
            let mut st=self.db.prepare("select distinct json_extract(meta,'$.code') from jobs where status='done' and json_extract(meta,'$.code') is not null and (?1 is null or json_extract(meta,'$.code')=?1)")?;
            for code in st.query_map([changed], |r| r.get::<_, String>(0))? {
                let versions = version::saved(&self.db, &code?)?;
                for (id, v) in &versions {
                    if versions
                        .iter()
                        .any(|(_, other)| other.beats(v, &self.c) && other.available())
                    {
                        self.remove_version(id, v)?;
                    }
                }
            }
        }
        if self.c.retain == 0 {
            return Ok(());
        }
        let mut st=self.db.prepare("select id,meta from jobs where status='done' order by finished desc,rowid desc limit -1 offset ?")?;
        for row in st.query_map([self.c.retain], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (id, meta) = row?;
            self.remove_version(&id, &serde_json::from_str(&meta)?)?;
        }
        Ok(())
    }
}
fn reply(r: Result<Value>) -> Response {
    match r {
        Ok(v) => ([("cache-control", "no-store")], Json(v)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}
async fn command(
    State(a): State<Shared>,
    Path(op): Path<String>,
    Json(v): Json<Value>,
) -> Response {
    reply(action(a, &op, v).await)
}
async fn action(a: Shared, op: &str, v: Value) -> Result<Value> {
    if op == "folders" {
        return storage::folders().await;
    }
    if op == "test" {
        return network::trial(&a, serde_json::from_value(v)?).await;
    }
    if op == "subscription" {
        let source = match v.as_str() {
            Some("••••••") => a.lock().await.c.subscription.clone(),
            Some(source) => source.to_owned(),
            None => anyhow::bail!("请填写订阅地址或 Clash YAML"),
        };
        let preview = network::Subscription::load(&source).await?;
        let result = json!({"id":preview.id,"nodes":preview.nodes});
        a.lock().await.preview = Some(preview);
        return Ok(result);
    }
    if op == "save" {
        let preview_id = v.get("preview").and_then(Value::as_str).map(str::to_owned);
        let mut c: Config = serde_json::from_value(v)?;
        c.getav_filters.validate()?;
        c.paging.validate()?;
        ensure!(
            (1..=16).contains(&c.parallel)
                && c.minutes > 0
                && c.minutes <= 1440
                && c.retries <= 10
                && c.task_retries <= 10
                && (5..=300).contains(&c.timeout),
            "请检查并发、间隔、重试次数和超时范围"
        );
        ensure!(
            c.order.len() == 6
                && version::OPTIONS
                    .iter()
                    .all(|o| c.order.iter().any(|v| v == o)),
            "版本顺序无效"
        );
        let (cached, reconnect, previous) = {
            let app = a.lock().await;
            let (cached, reconnect) = app.network_plan(&mut c, preview_id.as_deref())?;
            (cached, reconnect, app.c.clone())
        };
        if let Some(directory) = &c.directory
            && previous.directory != c.directory
        {
            storage::check(directory).await?;
        }
        let net = if reconnect {
            Some(network::open(&c, cached).await?)
        } else {
            None
        };
        let mut app = a.lock().await;
        ensure!(app.c == previous, "设置已变更，请刷新页面后重试");
        if let Some(net) = &net {
            ensure!(
                app.running.is_empty() || (!app.net.uses_core() && !net.uses_core()),
                "请暂停下载再切换内置代理"
            );
        }
        subscriptions::save(&app.db, &previous, &c)?;
        let prune =
            c.policy != previous.policy || c.order != previous.order || c.retain != previous.retain;
        app.scan |= reconnect
            || c.jable != previous.jable
            || c.getav != previous.getav
            || c.getav_filters != previous.getav_filters
            || c.paging != previous.paging
            || c.minutes != previous.minutes;
        app.c = c;
        if let Some(net) = net {
            app.net = net;
        }
        if let Some(id) = preview_id
            && app.preview.as_ref().is_some_and(|s| s.id == id)
        {
            app.preview = None;
        }
        if prune {
            app.prune(None)?;
        }
        return Ok(json!(true));
    }
    let mut app = a.lock().await;
    let id = v.as_str().unwrap_or_default();
    match op {
        "movie" => return list::versions(&app.db, id),
        "rules" | "unblock" | "cleanup-preview" | "cleanup" => {
            return exclusions::action(&mut app, op, v).await;
        }
        "lookup" => {
            let (url,hint):(String,String)=app.db.query_row("select url,coalesce(json_extract(meta,'$.hint'),'raw') from jobs where id=? and status!='removed'",[id],|r| Ok((r.get(0)?,r.get(1)?)))?;
            let client = app.net.client.clone();
            let config = app.c.clone();
            drop(app);
            let mut detail = sites::detail(&client, &url, &hint)
                .await
                .map_err(|e| anyhow::anyhow!(network::error_message(e)))?;
            let info = detail.prepare(&client, &config).await;
            let app = a.lock().await;
            app.db.execute("update jobs set meta=json_patch(meta,?1) where id=?2 and status not in ('done','removed','running')",params![info.to_string(),id])?;
            return Ok(info);
        }
        "choices" => return exclusions::choices(&app.db, id),
        "retry-batch" => return list::batch(&app.db, &v),
        "refresh" => {
            ensure!(!app.net.offline, "请先检查网络设置");
            let (url, meta) = app.db.query_row(
                "select url,meta from jobs where id=? and status='done'",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?;
            let client = app.net.client.clone();
            let config = app.c.clone();
            drop(app);
            let (next, artwork) = sites::refresh(&client, &config, &url, &meta)
                .await
                .map_err(|e| anyhow::anyhow!(network::error_message(e)))?;
            let app = a.lock().await;
            ensure!(
                app.db.execute(
                    "update jobs set meta=case when json_extract(meta,'$.task_hidden')=1 then json_set(?1,'$.task_hidden',1) else ?1 end where id=?2 and status='done' ",
                    params![next.to_string(), id]
                )? == 1,
                "影片已移出媒体库"
            );
            return Ok(json!({"artwork":artwork}));
        }
        "scan" => {
            ensure!(app.c.jable || app.c.getav, "请先在站点订阅中启用分类");
            ensure!(!app.net.offline, "请先检查网络设置");
            ensure!(!app.scanning, "正在扫描，请稍后再试");
            app.scan = true
        }
        "add" => {
            ensure!(app.add(id.trim(), "", "")? == 1, "任务已存在")
        }
        "retry" => {
            ensure!(
                queue::retry(&app.db, &json!([id]))? > 0,
                "任务状态已变化，请刷新列表"
            );
        }
        "pause" => {
            let progress = app
                .running
                .get(id)
                .map(|job| job.progress.snapshot(false).to_string());
            app.db.execute("update jobs set status='paused',attempts=0,error='',
                meta=json_remove(case when ?1 is null then meta else json_set(meta,'$.progress',json(?1)) end,'$.priority','$.retry_at')
                where id=?2 and status in ('queued','retrying','running')",params![progress,id])?;
            if let Some(h) = app.running.remove(id) {
                h.task.abort()
            }
        }
        _ => anyhow::bail!("未知操作"),
    }
    Ok(json!(true))
}
fn retryable_subscription(c: &Config, error: &anyhow::Error) -> bool {
    c.mode == "internal"
        && error
            .downcast_ref::<reqwest::Error>()
            .is_some_and(|e| e.is_timeout() || e.is_connect())
}

async fn retry_subscription(a: Shared) {
    for delay in [30, 90, 180] {
        tokio::time::sleep(Duration::from_secs(delay)).await;
        let config = {
            let app = a.lock().await;
            if !app.net.offline {
                return;
            }
            app.c.clone()
        };
        let result = network::open(&config, None).await;
        let mut app = a.lock().await;
        if !app.net.offline || app.c != config {
            return;
        }
        match result {
            Ok(net) => {
                app.net = net;
                app.scan = true;
                app.log("订阅已恢复，继续处理下载队列".into());
                return;
            }
            Err(e) => {
                app.log(format!("订阅重连失败 · {e}"));
                if !retryable_subscription(&config, &e) {
                    return;
                }
            }
        }
    }
}

async fn worker(a: Shared) -> Result<()> {
    let next_sql = queue::next_sql();
    let mut next = tokio::time::Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut app = a.lock().await;
        if app.net.offline {
            continue;
        }
        if !app.scanning && (app.scan || next <= tokio::time::Instant::now()) {
            app.scan = false;
            next = tokio::time::Instant::now() + Duration::from_secs(60 * app.c.minutes as u64);
            if app.c.getav || app.c.jable {
                app.scanning = true;
                tokio::spawn(subscriptions::run(
                    a.clone(),
                    app.c.clone(),
                    app.net.client.clone(),
                ));
            }
        }
        while app.running.len() < app.c.parallel {
            let job = app.db.query_row(&next_sql, [&app.c.directory], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u32>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            });
            let (id, url, n, code, hint, directory) = match job {
                Ok(j) => j,
                Err(rusqlite::Error::QueryReturnedNoRows) => break,
                Err(e) => return Err(e.into()),
            };
            app.db.execute(
                "update jobs set status='running',error='',attempts=attempts+1,meta=json_set(json_remove(meta,'$.priority','$.retry_at'),'$.directory',?2) where id=?1",
                params![id, directory],
            )?;
            let state = a.clone();
            let client = app.net.client.clone();
            let proxy = app.net.proxy.clone();
            let mut c = app.c.clone();
            c.directory = directory;
            let saved = version::saved(&app.db, &code)?;
            let key = id.clone();
            let progress = sites::Progress::default();
            let updates = progress.clone();
            let h = tokio::spawn(async move {
                let result = async {
                    if let Some(path) = &c.directory {
                        storage::check(path).await?;
                    }
                    let mut detail = sites::detail(&client, &url, &hint).await?;
                    let info=detail.prepare(&client,&c).await;
                    {
                        let app=state.lock().await;
                        if exclusions::excluded(&app.db,&info)? {
                            exclusions::parts(&info)?;
                            exclusions::remember(&app.db,&info)?;
                            app.db.execute("delete from jobs where id=?",[&id])?;
                            return Ok(None)
                        }
                        app.db.execute("update jobs set meta=json_patch(meta,?1) where id=?2 and status='running'",params![info.to_string(),id])?;
                    }
                    sites::download(&client, &proxy, &c, detail, &saved, &updates).await
                }
                .await;
                let mut app = state.lock().await;
                app.running.remove(&id);
                let saved = match result {
                    Ok(movie) => {
                        let (status, error) = if movie.is_some() {
                            ("done", "")
                        } else {
                            ("skipped", "已有相同或优先版本")
                        };
                        app.db.execute("update jobs set status=?,meta=coalesce(?,meta),error=?,finished=unixepoch() where id=? and status='running'",
                            params![status,movie.map(|m|m.to_string()),error,id]).map(|_|(status,error.to_owned())).map_err(anyhow::Error::from)
                    }
                    Err(e) => {
                        let blocked = e.is::<sites::AccessDenied>();
                        let error = network::error_message(e);
                        queue::failure(
                            &app.db,
                            &id,
                            n,
                            app.c.task_retries,
                            blocked,
                            &error,
                            updates.snapshot(false),
                        )
                        .map(|status| (status, error))
                    }
                };
                let (status, error) = match saved {
                    Ok(pair) => pair,
                    Err(e) => {
                        app.log(e.to_string());
                        return;
                    }
                };
                app.log(format!("{id} · {status} {error}"));
                if status == "done"
                    && let Err(e) = app.prune(Some(&code))
                {
                    app.log(e.to_string())
                }
            });
            app.running.insert(key, ActiveJob { task: h, progress });
        }
    }
}
fn open_database(path: &std::path::Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch("create table if not exists exclusion_hits(code text,kind text,value text collate nocase,primary key(code,kind,value));
 create table if not exists exclusions(kind text,value text collate nocase,unique(kind,value));
 create table if not exists settings(id integer primary key,value text);
 create table if not exists jobs(id text primary key,site text,url text,status text,meta text default '{}',error text default '',attempts integer default 0,finished integer default 0);
 create index if not exists movie_file on jobs(json_extract(meta,'$.file')) where status='done';
 create index if not exists job_queue on jobs(status,json_extract(meta,'$.code'));
 update jobs set status='queued',attempts=max(0,attempts-1),meta=json_set(meta,'$.priority',1,'$.directory',json_extract(meta,'$.directory')) where status='running';")?;
    queue::restore(&db, storage::TEMP.as_ref())?;
    list::create_indexes(&db)?;
    subscriptions::init(&db)?;
    Ok(db)
}

#[tokio::main]
async fn main() -> Result<()> {
    if env::args().nth(1).as_deref() == Some("--ssh-proxy") {
        return console::ssh_proxy();
    }
    let arg = |key: &str| env::args().skip_while(|s| s != key).nth(1);
    let password = match arg("--password").or_else(|| env::var("AVD_PASSWORD").ok()) {
        Some(password) => password,
        None if env::args().nth(1).as_deref() == Some("--interactive") => {
            rpassword::prompt_password("设置 AVD 访问密码（至少 6 位）：")?
        }
        None => String::new(),
    };
    ensure!(
        password.trim().chars().count() >= 6,
        "请用 --password 或 AVD_PASSWORD 设置至少 6 位访问密码"
    );
    let bind = arg("--bind").unwrap_or("127.0.0.1:9860".into());
    fs::create_dir_all("library/videos")?;
    fs::create_dir_all(storage::TEMP)?;
    let db = open_database(DATABASE.as_ref())?;
    let auth = auth::Access::new(password, &db)?;
    use rusqlite::OptionalExtension;
    let mut c: Config = db
        .query_row("select value from settings where id=1", [], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    if let Some(proxy) = arg("--proxy") {
        c.mode = "external".into();
        c.proxy = proxy
    }
    let mut logs = vec![];
    let mut reconnect = false;
    let net = match network::open(&c, None).await {
        Ok(n) => n,
        Err(e) => {
            reconnect = retryable_subscription(&c, &e);
            let action = if reconnect {
                "将自动重试订阅"
            } else {
                "请重新保存网络设置"
            };
            logs.push(LogEntry::record(format!(
                "代理初始化失败，任务已暂停，{action} · {e}"
            )));
            network::offline()?
        }
    };
    let app = Arc::new(Mutex::new(App {
        db,
        c,
        auth,
        net,
        preview: None,
        scan: true,
        scanning: false,
        logs,
        running: Default::default(),
    }));
    if reconnect {
        tokio::spawn(retry_subscription(app.clone()));
    }
    let router = Router::new()
        .route(
            "/api/state",
            get(|State(a): State<Shared>| async move { reply(Ok(a.lock().await.snapshot())) }),
        )
        .route("/api/list", get(list::read))
        .route("/api/{op}", post(command))
        .route("/media/{file}/{*asset}", get(storage::media))
        .route("/logout", post(auth::logout))
        .layer(middleware::from_fn_with_state(app.clone(), auth::require))
        .route("/login", post(auth::login))
        .fallback_service(ServeDir::new(
            env::var("AVD_WEB").unwrap_or("web/dist".into()),
        ))
        .with_state(app.clone());
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    println!("http://{bind}");
    tokio::select! {r=worker(app)=>r,r=axum::serve(listener,router).into_future()=>Ok(r?),_=shutdown()=>Ok(())}
}

async fn shutdown() {
    #[cfg(unix)]
    {
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! {_=term.recv()=>{},_=tokio::signal::ctrl_c()=>{}}
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
