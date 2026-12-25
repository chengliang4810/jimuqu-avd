use super::*;
use anyhow::Context;
use std::io::ErrorKind;
use std::path::{Path as FsPath, PathBuf};
use tempfile::TempDir;
use tower_http::services::ServeFile;

pub const TEMP: &str = "library/temp";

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

pub fn workspace() -> Result<TempDir> {
    fs::create_dir_all(TEMP)?;
    tempfile::tempdir_in(TEMP).context("无法创建下载缓存，请检查应用存储空间及权限")
}

pub async fn publish(source: TempDir, target: &FsPath, file: &str, bytes: u64) -> Result<()> {
    ensure!(!target.try_exists()?, "存储位置已有同名目录，请检查后重试");
    match fs::rename(source.path(), target) {
        Ok(()) => {
            let _ = source.keep();
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            copy_movie(source.path(), target, file, bytes).await
        }
        Err(e) => Err(e).context("无法将影片移入存储目录"),
    }
}

// 自选目录可能与应用数据跨卷。只复制已校验的成片，复制期间不暴露可扫描的视频扩展名。
async fn copy_movie(source: &FsPath, target: &FsPath, file: &str, bytes: u64) -> Result<()> {
    let parent = target.parent().context("影片存储目录无效")?;
    let stage = tempfile::Builder::new()
        .prefix(".avd-")
        .tempdir_in(parent)?;
    let video = format!("{file}.mp4");
    let pending = stage.path().join("video.tmp");
    let copied = tokio::fs::copy(source.join(&video), &pending)
        .await
        .context("跨盘复制成片失败，请检查目标目录的空间和权限")?;
    ensure!(bytes > 0 && copied == bytes, "跨盘复制的文件大小与成片不符");

    for folder in ["", "actors", "stills"] {
        let src = source.join(folder);
        if !src.is_dir() || src.is_symlink() {
            continue;
        }
        let dst = stage.path().join(folder);
        fs::create_dir_all(&dst)?;
        for entry in assets(&src, file, folder)? {
            if entry.file_name() != video.as_str() {
                fs::copy(entry.path(), dst.join(entry.file_name()))?;
            }
        }
    }
    ensure!(
        stage.path().join(format!("{file}.nfo")).is_file(),
        "未复制影片 NFO"
    );
    ensure!(!target.try_exists()?, "存储位置已有同名目录，请检查后重试");
    fs::rename(pending, stage.path().join(video))?;
    fs::rename(stage.path(), target)?;
    let _ = stage.keep();
    Ok(())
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

fn assets(dir: &FsPath, file: &str, folder: &str) -> Result<Vec<fs::DirEntry>> {
    let mut files = Vec::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        let name = name.to_string_lossy();
        let asset = if folder.is_empty() {
            name.to_string()
        } else {
            format!("{folder}/{name}")
        };
        if item.file_type()?.is_file() && asset_name(file, &asset) {
            files.push(item);
        }
    }
    Ok(files)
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
        for item in assets(&dir, file, folder)? {
            fs::remove_file(item.path())?;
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
        Ok(res) if matches!(asset.as_str(), "poster.jpg" | "fanart.jpg") => {
            ([("cache-control", "private, no-cache")], res).into_response()
        }
        Ok(res) => res.into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cross_volume_copy_publishes_only_complete_movie_assets() -> Result<()> {
        let source = tempfile::tempdir()?;
        let library = tempfile::tempdir()?;
        let target = library.path().join("TEST-1");
        let src = source.path();
        let copy = |size| copy_movie(src, &target, "TEST-1", size);
        fs::write(src.join("TEST-1.mp4"), b"film")?;
        fs::write(src.join("0.ts"), b"segment")?;
        fs::write(src.join("failed.tmp"), b"incomplete")?;
        assert!(copy(4).await.is_err()); // NFO 不完整
        assert_eq!(fs::read_dir(library.path())?.count(), 0);
        let files = [
            "TEST-1.nfo",
            "poster.jpg",
            "fanart.jpg",
            "actors/0.jpg",
            "stills/01.webp",
        ];
        for name in files {
            let file = src.join(name);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, name)?;
        }
        assert!(copy(9).await.is_err()); // 视频长度不符
        assert_eq!(fs::read_dir(library.path())?.count(), 0);
        copy(4).await?;
        assert_eq!(fs::read_dir(library.path())?.count(), 1);
        assert_eq!(fs::read(target.join("TEST-1.mp4"))?, b"film");
        for name in files {
            assert_eq!(fs::read_to_string(target.join(name))?, name);
        }
        assert!(!target.join("0.ts").exists());
        assert!(!target.join("failed.tmp").exists());
        assert!(!target.join("video.tmp").exists());
        fs::write(src.join("TEST-1.mp4"), b"next")?;
        assert!(copy(4).await.is_err());
        assert_eq!(fs::read(target.join("TEST-1.mp4"))?, b"film");
        assert_eq!(fs::read_dir(library.path())?.count(), 1);
        Ok(())
    }
}
