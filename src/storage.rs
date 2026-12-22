use super::*;
use anyhow::Context;
use std::path::{Path as FsPath, PathBuf};
use tower_http::services::ServeFile;

pub fn videos(directory: Option<&str>) -> PathBuf {
    PathBuf::from(directory.unwrap_or("library/videos"))
}

fn from_env(key: &str) -> Vec<String> {
    env::var_os(key)
        .map(|paths| {
            env::split_paths(&paths)
                .filter(|p| p.is_absolute())
                .filter_map(|p| p.into_os_string().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

async fn authorized() -> Result<Vec<String>> {
    #[cfg(target_os = "linux")]
    if let (Ok(name), Ok(token)) = (env::var("TRIM_APPNAME"), env::var("TRIM_API_TOKEN"))
        && !token.is_empty()
    {
        let result: Value = reqwest::Client::builder()
            .no_proxy()
            .unix_socket("/var/run/trim_open_gateway_apiscope.socket")
            .timeout(Duration::from_secs(5))
            .build()?
            .post("http://localhost/api/v1/trimapp")
            .bearer_auth(token)
            .json(&json!({"reqId":Uuid::new_v4().to_string(),"req":"trim.file.getSharedAccessibleFolders","appName":name,"data":{}}))
            .send().await.context("无法连接飞牛目录授权服务")?
            .error_for_status().context("飞牛目录授权请求失败")?
            .json().await.context("飞牛目录授权服务返回格式错误")?;
        ensure!(
            result["code"] == 0,
            "飞牛拒绝读取授权目录，请检查 AVD 的应用权限"
        );
        return Ok(serde_json::from_value(result["data"]["paths"].clone())?);
    }
    Ok(from_env("TRIM_DATA_ACCESSIBLE_PATHS"))
}

pub async fn folders() -> Result<Value> {
    let default = from_env("TRIM_DATA_SHARE_PATHS")
        .into_iter()
        .next()
        .map(|path| PathBuf::from(path).join("videos"));
    let local = env::current_dir()?.join(videos(None));
    let (mut paths, error) = match authorized().await {
        Ok(paths) => (paths, None),
        Err(error) => (Vec::new(), Some(error.to_string())),
    };
    paths.retain(|path| {
        FsPath::new(path).is_absolute() && Some(FsPath::new(path)) != default.as_deref()
    });
    paths.sort();
    paths.dedup();
    Ok(
        json!({"fnos":default.is_some(),"default":default.unwrap_or(local),"paths":paths,"error":error}),
    )
}

pub async fn check(directory: &str) -> Result<()> {
    let root = FsPath::new(directory);
    ensure!(
        root.is_absolute() && authorized().await?.iter().any(|d| d == directory),
        "请先在飞牛中将该目录授权给 AVD"
    );
    ensure!(
        root.is_dir() && !root.is_symlink(),
        "授权目录不可用，请重新选择"
    );
    let probe = root.join(format!(".avd-{}", Uuid::new_v4()));
    fs::File::create_new(&probe).context("无法写入此目录，请检查飞牛读写权限")?;
    fs::remove_file(probe).context("无法删除测试文件，请检查飞牛读写权限")?;
    Ok(())
}

pub fn temporary(directory: Option<&str>) -> Result<String> {
    let Some(directory) = directory else {
        return Ok("library/temp".into());
    };
    let root = FsPath::new(directory);
    ensure!(
        root.is_absolute() && root.is_dir() && !root.is_symlink(),
        "影片存储目录不可用"
    );
    let temp = root.join(".avd-partial");
    if let Err(error) = fs::create_dir(&temp)
        && error.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(error).context("无法创建下载临时目录，请检查飞牛读写权限");
    }
    ensure!(temp.is_dir() && !temp.is_symlink(), "下载临时目录不可用");
    Ok(temp.to_string_lossy().into_owned())
}

pub fn movie(directory: Option<&str>, file: &str) -> Result<PathBuf> {
    ensure!(
        !file.is_empty()
            && file
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_~".contains(&c)),
        "影片目录名无效"
    );
    let root = videos(directory);
    ensure!(
        directory.is_none() || (root.is_absolute() && !root.is_symlink()),
        "影片存储目录无效"
    );
    let path = root.join(file);
    ensure!(!path.is_symlink(), "影片目录不可用");
    Ok(path)
}

fn asset_name(file: &str, asset: &str) -> bool {
    if matches!(asset, "poster.jpg" | "fanart.jpg")
        || asset
            .strip_prefix(file)
            .is_some_and(|ext| matches!(ext, ".mp4" | ".nfo"))
    {
        return true;
    }
    let Some((folder, name)) = asset.split_once('/') else {
        return false;
    };
    let Some((index, ext)) = name.split_once('.') else {
        return false;
    };
    matches!(folder, "actors" | "stills")
        && !index.is_empty()
        && index.bytes().all(|b| b.is_ascii_digit())
        && matches!(ext, "jpg" | "png" | "webp")
}

pub fn remove(version: &Version) -> Result<()> {
    let file = &version.file;
    let path = movie(version.directory.as_deref(), file)?;
    ensure!(
        path.parent().is_some_and(FsPath::is_dir),
        "影片存储目录不可用"
    );
    if !fs::exists(&path)? {
        return Ok(());
    }
    ensure!(version.available(), "影片已变更，保留原目录");
    for folder in ["actors", "stills", ""] {
        let dir = path.join(folder);
        if !dir.is_dir() || dir.is_symlink() {
            continue;
        }
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            let asset = if folder.is_empty() {
                name.to_string()
            } else {
                format!("{folder}/{name}")
            };
            if item.file_type()?.is_file() && asset_name(file, &asset) {
                fs::remove_file(item.path())?;
            }
        }
        if fs::read_dir(&dir)?.next().is_none() {
            fs::remove_dir(dir)?;
        }
    }
    Ok(())
}

pub async fn media(
    State(a): State<Shared>,
    Path((file, asset)): Path<(String, String)>,
    req: Request,
) -> Response {
    let directory = a.lock().await.db.query_row(
        "select json_extract(meta,'$.directory') from jobs where status='done' and json_extract(meta,'$.file')=? order by rowid desc limit 1",
        [&file], |row| row.get::<_,Option<String>>(0));
    let Ok(mut path) = directory
        .map_err(anyhow::Error::from)
        .and_then(|root| movie(root.as_deref(), &file))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !asset_name(&file, &asset) {
        return StatusCode::NOT_FOUND.into_response();
    }
    for part in asset.split('/') {
        path.push(part);
        if path.is_symlink() {
            return StatusCode::NOT_FOUND.into_response();
        }
    }
    if !path.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    match ServeFile::new(path).try_call(req).await {
        Ok(res) => res.into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
