use super::*;

fn source_command(
    program: &str,
    url: &str,
    proxy: &str,
    timeout: u64,
    local: bool,
) -> Result<Command> {
    let origin = Url::parse(url)?.origin().ascii_serialization();
    let mut cmd = Command::new(program);
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "http,https,tcp,tls,crypto,httpproxy",
        "-rw_timeout",
        &(timeout * 1000000).to_string(),
        "-user_agent",
        network::USER_AGENT,
        "-referer",
        url,
        "-headers",
        &format!("Origin: {origin}\r\nAccept: */*\r\n"),
    ]);
    for k in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
    ] {
        cmd.env_remove(k);
    }
    if !proxy.is_empty() {
        if !local {
            cmd.args(["-http_proxy", proxy]);
        }
        cmd.env("no_proxy", "localhost,127.0.0.1")
            .env("http_proxy", proxy)
            .env("https_proxy", proxy);
    }

    Ok(cmd)
}

pub(super) async fn merge(
    input: &str,
    video: &str,
    url: &str,
    proxy: &str,
    timeout: u64,
    local: bool,
) -> Result<()> {
    let mut cmd = source_command("ffmpeg", url, proxy, timeout, local)?;
    cmd.args(["-nostdin", "-y"]);
    // 完整缓存的 TS 分片可能在边界重置连续计数器，封装后再校验视频。
    if !local {
        cmd.arg("-xerror");
    }
    let output = cmd
        .args(["-i", input, "-c", "copy", "-movflags", "+faststart", video])
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("无法启动 FFmpeg，{e}"))?;
    if !output.status.success() || (local && !output.stderr.trim_ascii().is_empty()) {
        let message = String::from_utf8_lossy(&output.stderr);
        let reason = if message.contains("No space left") {
            "磁盘空间不足"
        } else if message.contains("Permission denied") {
            "没有读写权限"
        } else if message.contains("Failed to open segment")
            || message.contains("Error when loading")
        {
            "无法读取视频分片"
        } else if message.contains("corrupt input packet") {
            "视频流中存在异常数据包"
        } else if message.contains("Connection timed out") || message.contains("Connection reset") {
            "视频来源连接中断"
        } else if message.contains("Invalid data found") {
            "视频数据无效"
        } else if local {
            "分片合并失败"
        } else {
            "下载失败"
        };
        let retained = if local { "，已保留分片" } else { "" };
        anyhow::bail!("FFmpeg {reason}{retained}");
    }

    Ok(())
}

fn timestamp(value: &Value) -> Option<f64> {
    value
        .as_str()?
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite())
}

async fn timeline(cached: &hls::Cached, url: &str, proxy: &str, timeout: u64) -> Result<f64> {
    let seek = if cached.duration <= 45.0 {
        "%+45".to_owned()
    } else {
        format!("{:.6}%+45", cached.duration - 12.0)
    };
    let probe = source_command("ffprobe", url, proxy, timeout, true)?
        .args([
            "-read_intervals",
            &seek,
            "-show_packets",
            "-show_entries",
            "format=start_time:packet=pts_time,duration_time",
            "-of",
            "json",
            "-i",
            &cached.input,
        ])
        .kill_on_drop(true)
        .output()
        .await?;
    ensure!(
        probe.status.success() && probe.stderr.is_empty(),
        "无法核对原始媒体时间戳"
    );
    let info: Value = serde_json::from_slice(&probe.stdout)?;
    let start = timestamp(&info["format"]["start_time"])
        .ok_or_else(|| anyhow::anyhow!("缺少原始媒体起始时间"))?;
    let end = info["packets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some(timestamp(&p["pts_time"])? + timestamp(&p["duration_time"])?))
        .reduce(f64::max)
        .ok_or_else(|| anyhow::anyhow!("缺少原始媒体结束时间"))?;
    ensure!(end > start, "原始媒体时间戳无效");
    Ok(end - start)
}

pub(super) async fn verify(
    video: &str,
    m: &mut Movie,
    cached: Option<&hls::Cached>,
    url: &str,
    proxy: &str,
    timeout: u64,
) -> Result<()> {
    m.bytes = fs::metadata(video)?.len();
    ensure!(m.bytes > 0, "FFmpeg 输出的视频为空");
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-f",
            "mov",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=height:format=duration",
            "-of",
            "json",
            video,
        ])
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("无法启动 ffprobe，{e}"))?;
    ensure!(
        probe.status.success() && probe.stderr.trim_ascii().is_empty(),
        "视频文件校验失败"
    );
    let info: Value = serde_json::from_slice(&probe.stdout)?;
    let height = info["streams"][0]["height"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| anyhow::anyhow!("未找到有效视频轨道"))?;
    m.version.resolution = format!("{height}p");
    let seconds = info["format"]["duration"]
        .as_str()
        .and_then(|n| n.parse::<f64>().ok())
        .filter(|n| n.is_finite() && *n > 0.0)
        .ok_or_else(|| anyhow::anyhow!("未读取到有效的视频时长"))?;
    m.duration = seconds.round() as u64;

    if let Some(data) = cached
        && (seconds - data.duration).abs() > 2.0
    {
        let expected = timeline(data, url, proxy, timeout).await?;
        ensure!(
            (seconds - expected).abs() <= 0.25,
            "视频时长校验失败，实际 {:.2} 秒，原始媒体 {:.2} 秒，清单 {:.2} 秒",
            seconds,
            expected,
            data.duration
        );
    }
    if cached.is_some() {
        verify_playback(video, seconds).await?;
    }
    Ok(())
}

async fn verify_playback(video: &str, seconds: f64) -> Result<()> {
    for position in [0.0, seconds * 0.5, (seconds - 2.0).max(0.0)] {
        let output = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-protocol_whitelist",
                "file",
                "-threads",
                "2",
                "-ss",
                &format!("{position:.3}"),
                "-f",
                "mov",
                "-i",
                video,
                "-t",
                "2",
                "-map",
                "0:v:0",
                "-map",
                "0:a:0?",
                "-abort_on",
                "empty_output",
                "-f",
                "null",
                "-",
            ])
            .kill_on_drop(true)
            .output()
            .await?;
        ensure!(
            output.status.success() && output.stderr.trim_ascii().is_empty(),
            "视频在第 {position:.1} 秒解码失败，已保留分片"
        );
        if seconds <= 2.0 {
            break;
        }
    }
    Ok(())
}
