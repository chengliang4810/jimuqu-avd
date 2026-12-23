use super::*;
use axum::{
    Extension,
    extract::Query,
    http::{HeaderMap, header},
};
use ring::hmac;
use std::time::Instant;

const DAY: i64 = 86400;
const REMEMBER: i64 = 30 * DAY;
const COOKIE: &str = "Path=/; HttpOnly; SameSite=Strict";

pub struct Access {
    password: String,
    attempts: Vec<Instant>,
}

impl Access {
    pub fn new(password: String, db: &Connection) -> Result<Self> {
        db.execute_batch(
            "create table if not exists sessions(
            digest blob primary key, expires integer not null
        ) without rowid;
        delete from sessions where expires<=unixepoch();",
        )?;
        Ok(Self {
            password,
            attempts: Vec::new(),
        })
    }

    fn digest(&self, token: &str) -> hmac::Tag {
        let key = hmac::Key::new(hmac::HMAC_SHA256, self.password.as_bytes());
        hmac::sign(&key, token.as_bytes())
    }
}

fn cookie(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|s| s.split(';'))
        .find_map(|s| s.trim().strip_prefix("avd="))
        .filter(|s| s.len() == 36)
}

fn failure() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "无法读取或保存登录状态，请检查数据目录",
    )
        .into_response()
}

pub async fn require(State(a): State<Shared>, mut req: Request, next: Next) -> Response {
    let Some(token) = cookie(req.headers()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let app = a.lock().await;
    let digest = app.auth.digest(token);
    let valid = app.db.query_row(
        "select exists(select 1 from sessions where digest=? and expires>unixepoch())",
        [digest.as_ref()],
        |r| r.get::<_, bool>(0),
    );
    drop(app);
    match valid {
        Ok(true) => {
            req.extensions_mut().insert(digest);
            next.run(req).await
        }
        Ok(false) => StatusCode::UNAUTHORIZED.into_response(),
        Err(_) => failure(),
    }
}

#[derive(Deserialize)]
pub struct Options {
    remember: Option<bool>,
}

pub async fn login(
    State(a): State<Shared>,
    Query(options): Query<Options>,
    headers: HeaderMap,
    Json(pass): Json<String>,
) -> Response {
    let mut app = a.lock().await;
    app.auth
        .attempts
        .retain(|t| t.elapsed() < Duration::from_secs(60));
    if app.auth.attempts.len() >= 12 {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "密码错误次数过多，请一分钟后重试",
        )
            .into_response();
    }
    if pass != app.auth.password {
        app.auth.attempts.push(Instant::now());
        drop(app);
        tokio::time::sleep(Duration::from_secs(1)).await;
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let remember = options.remember.unwrap_or(true);
    let ttl = if remember { REMEMBER } else { DAY };
    let token = Uuid::new_v4().to_string();
    let digest = app.auth.digest(&token);
    let previous = cookie(&headers).map(|t| app.auth.digest(t));
    let save = || -> rusqlite::Result<()> {
        let tx = app.db.unchecked_transaction()?;
        tx.execute(
            "delete from sessions where expires<=unixepoch() or digest=?",
            [previous.as_ref().map(|d| d.as_ref())],
        )?;
        tx.execute(
            "insert into sessions(digest,expires) values(?,unixepoch()+?)",
            params![digest.as_ref(), ttl],
        )?;
        tx.commit()
    };
    if save().is_err() {
        return failure();
    }
    let mut value = format!("avd={token}; {COOKIE}");
    if remember {
        value.push_str(&format!("; Max-Age={ttl}"));
    }
    (
        [
            (header::SET_COOKIE, value),
            (header::CACHE_CONTROL, "no-store".into()),
        ],
        "ok",
    )
        .into_response()
}

pub async fn logout(State(a): State<Shared>, Extension(digest): Extension<hmac::Tag>) -> Response {
    if a.lock()
        .await
        .db
        .execute("delete from sessions where digest=?", [digest.as_ref()])
        .is_err()
    {
        return failure();
    }
    (
        [
            (header::SET_COOKIE, format!("avd=; {COOKIE}; Max-Age=0")),
            (header::CACHE_CONTROL, "no-store".into()),
        ],
        "ok",
    )
        .into_response()
}
