use super::*;
use std::{collections::VecDeque, time::Instant};
use tokio::io::{AsyncWriteExt, BufWriter};

#[derive(Default)]
struct Traffic {
    started: Option<Instant>,
    buckets: VecDeque<(Instant, u64)>,
}

impl Traffic {
    fn receive(&mut self, bytes: u64) {
        let now = Instant::now();
        self.started.get_or_insert(now);
        while self
            .buckets
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) >= Duration::from_secs(20))
        {
            self.buckets.pop_front();
        }
        if let Some((at, size)) = self.buckets.back_mut()
            && now.duration_since(*at) < Duration::from_millis(200)
        {
            *size += bytes;
        } else {
            self.buckets.push_back((now, bytes));
        }
    }

    fn rate(&self, now: Instant, seconds: u64) -> u64 {
        let Some(started) = self.started else {
            return 0;
        };
        let window = Duration::from_secs(seconds);
        let elapsed = now
            .duration_since(started)
            .min(window)
            .as_secs_f64()
            .max(1.0);
        let received: u64 = self
            .buckets
            .iter()
            .rev()
            .take_while(|(at, _)| now.duration_since(*at) < window)
            .map(|(_, size)| size)
            .sum();
        (received as f64 / elapsed).round() as u64
    }
}

#[derive(Default)]
struct Transfer {
    file: bool,
    total: u64,
    completed: u64,
    bytes: u64,
    traffic: Traffic,
}

#[derive(Default, Clone)]
pub struct Progress(Arc<std::sync::Mutex<Transfer>>);

impl Progress {
    pub(super) fn start(&self, total: u64, file: bool) {
        let mut data = self.0.lock().unwrap();
        data.total = total;
        data.file = file;
        data.traffic.receive(0);
    }

    pub(super) fn advance(&self, size: u64) {
        let mut data = self.0.lock().unwrap();
        data.bytes += size;
        data.completed += 1;
    }

    pub(super) fn receive(&self, size: u64) {
        let mut data = self.0.lock().unwrap();
        data.traffic.receive(size);
        if data.file {
            data.bytes += size;
            data.completed = data.bytes;
        }
    }

    pub fn snapshot(&self, active: bool) -> Value {
        let data = self.0.lock().unwrap();
        let Transfer {
            file,
            total,
            completed,
            bytes,
            ref traffic,
        } = *data;
        let (speed, average) = if active && (completed < total || (file && total == 0)) {
            let now = Instant::now();
            (traffic.rate(now, 5), traffic.rate(now, 20))
        } else {
            (0, 0)
        };
        let remaining_seconds = (speed > 0 && average > 0 && completed > 0 && completed < total)
            .then(|| {
                (bytes as f64 / completed as f64 * (total - completed) as f64 / average as f64)
                    .ceil() as u64
            });
        json!({"file":file,"total":total,"completed":completed,"bytes":bytes,
          "bytes_per_second":speed,"remaining_seconds":remaining_seconds})
    }
}

pub(super) async fn mp4(
    client: &Client,
    stream: &str,
    referer: &str,
    path: &str,
    progress: &Progress,
) -> Result<()> {
    let mut response = site_request(client, stream, Some(referer))?
        .header(header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|e| e.without_url())?;
    if matches!(
        response.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        return Err(AccessDenied {
            status: network::status_line(&response),
            reason: "视频来源拒绝访问",
        }
        .into());
    }
    ensure!(
        response.status() == StatusCode::OK,
        "视频来源返回 HTTP {}",
        response.status().as_u16()
    );
    let length = response.content_length();
    progress.start(length.unwrap_or(0), true);
    let file = tokio::fs::File::create(path).await?;
    let mut writer = BufWriter::with_capacity(256 * 1024, file);
    let mut received = 0;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
        let size = chunk.len() as u64;
        received += size;
        progress.receive(size);
        writer.write_all(&chunk).await?;
    }
    writer.flush().await?;
    ensure!(
        received > 0 && length.is_none_or(|size| size == received),
        "视频文件未下载完整"
    );
    progress.0.lock().unwrap().total = received;
    Ok(())
}
