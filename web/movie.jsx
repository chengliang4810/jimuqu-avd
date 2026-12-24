import React, { useEffect, useRef, useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  LoaderCircle,
  Maximize,
  Minimize,
  RefreshCw,
  X,
} from "lucide-react";
import { Button } from "./button";

export function quality(resolution) {
  return resolution === "2160p" ? "4K" : resolution;
}

export function fileSize(bytes) {
  return bytes >= 2 ** 30
    ? (bytes / 2 ** 30).toFixed(2) + " GiB"
    : (bytes / 2 ** 20).toFixed(1) + " MiB";
}

function duration(seconds) {
  const minutes = Math.round(seconds / 60);
  const hours = Math.floor(minutes / 60);
  return (
    [hours && hours + " 小时", minutes % 60 && (minutes % 60) + " 分钟"]
      .filter(Boolean)
      .join(" ") || seconds + " 秒"
  );
}

function Gallery({ items, base, player }) {
  const [index, select] = useState(0);
  const viewer = useRef(null);
  const resume = useRef(false);
  const change = (step) =>
    select((i) => (i + step + items.length) % items.length);
  const thumbnails = items.filter((photo) => photo.thumbnail).length;
  const item = items[index];
  function open(i) {
    resume.current = !player.current.paused;
    player.current.pause();
    select(i);
    viewer.current.showModal();
  }
  return (
    <section className="stills" aria-label="影片剧照">
      <h3>
        剧照{" "}
        <span>
          {items.length} 张
          {thumbnails === items.length
            ? " · 缩略图"
            : thumbnails
              ? " · 含 " + thumbnails + " 张缩略图"
              : ""}
        </span>
      </h3>
      <div className="still-list">
        {items.map((photo, i) => (
          <button
            key={photo.file}
            aria-label={"查看第 " + (i + 1) + " 张剧照"}
            onClick={() => open(i)}
          >
            <img
              src={base + photo.file + (photo.thumbnail ? "?thumb" : "")}
              alt={"剧照 " + (i + 1)}
            />
          </button>
        ))}
      </div>
      <dialog
        className="viewer"
        data-thumbnail={item.thumbnail}
        ref={viewer}
        aria-label="查看剧照"
        onCancel={(e) => e.stopPropagation()}
        onClose={() => {
          if (resume.current) player.current?.play().catch(() => {});
        }}
        onKeyDown={(e) => {
          if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
          e.preventDefault();
          change(e.key === "ArrowLeft" ? -1 : 1);
        }}
      >
        <div className="viewer-tools">
          <Button
            variant="outline"
            size="icon"
            aria-label="上一张"
            disabled={items.length === 1}
            onClick={() => change(-1)}
          >
            <ChevronLeft />
          </Button>
          <span aria-live="polite">
            {index + 1} / {items.length}
            {item.thumbnail && " · 缩略图"}
          </span>
          <Button
            variant="outline"
            size="icon"
            aria-label="下一张"
            disabled={items.length === 1}
            onClick={() => change(1)}
          >
            <ChevronRight />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            aria-label="关闭剧照"
            onClick={() => viewer.current.close()}
          >
            <X />
          </Button>
        </div>
        <img
          key={item.file}
          src={base + item.file + (item.thumbnail ? "?thumb" : "")}
          alt={"剧照 " + (index + 1)}
          onError={(e) => {
            e.currentTarget.alt = "剧照加载失败";
          }}
        />
      </dialog>
    </section>
  );
}

export function PlayerStatus({ error, retry }) {
  if (error)
    return (
      <div className="player-status" role="alert">
        <span>{error}</span>
        <Button variant="secondary" size="sm" onClick={retry}>
          <RefreshCw />
          重试
        </Button>
      </div>
    );
  return (
    <div className="player-status" role="status">
      <LoaderCircle className="animate-spin" size={28} />
      正在加载视频…
    </div>
  );
}

function Player({ player, src, title }) {
  const frame = useRef(null);
  const [status, setStatus] = useState("loading");
  const [fullscreen, setFullscreen] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const large = fullscreen || expanded;
  useEffect(() => {
    const sync = () =>
      setFullscreen(document.fullscreenElement === frame.current);
    const escape = (e) => {
      if (e.key === "Escape") setExpanded(false);
    };
    document.addEventListener("fullscreenchange", sync);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("fullscreenchange", sync);
      document.removeEventListener("keydown", escape);
    };
  }, []);

  async function toggleFullscreen() {
    if (expanded) return setExpanded(false);
    if (document.fullscreenElement) {
      await document.exitFullscreen().catch(() => {});
      return;
    }
    try {
      if (document.fullscreenEnabled && frame.current.requestFullscreen) {
        await frame.current.requestFullscreen();
        return;
      }
      if (player.current.webkitEnterFullscreen) {
        player.current.webkitEnterFullscreen();
        return;
      }
    } catch {
      // 有些内嵌页面限制了系统全屏，仍可铺满应用窗口。
    }
    setExpanded(true);
  }

  return (
    <div className="player-frame" ref={frame} data-expanded={expanded}>
      <video
        ref={player}
        controls
        autoPlay
        playsInline
        aria-label={title}
        aria-busy={status === "loading"}
        src={src}
        onLoadStart={() => setStatus("loading")}
        onWaiting={() => setStatus("loading")}
        onPlaying={() => setStatus("ready")}
        onCanPlay={() => setStatus("ready")}
        onError={() => setStatus("error")}
      />
      {status !== "ready" && (
        <PlayerStatus
          error={
            status === "error" &&
            "视频无法播放，请检查文件或浏览器支持的视频格式。"
          }
          retry={() => {
            setStatus("loading");
            player.current.load();
          }}
        />
      )}
      <Button
        className="player-fullscreen"
        size="sm"
        variant="ghost"
        onClick={toggleFullscreen}
      >
        {large ? <Minimize /> : <Maximize />}
        {large ? "退出全屏" : "全屏"}
      </Button>
    </div>
  );
}

export function Movie({ current, versions, play, filter }) {
  const player = useRef(null);
  const { meta } = current;
  const base = "/media/" + encodeURIComponent(meta.file) + "/";
  const facts = [
    ["发行日期", meta.date],
    ["时长", meta.duration && duration(meta.duration)],
    ["制作商", meta.studio],
    ["导演", meta.director],
    ["系列", meta.series],
    ["演员", meta.actors.join("、")],
  ].filter(([, value]) => value);
  return (
    <>
      <Player
        player={player}
        title={meta.title || meta.code}
        src={base + encodeURIComponent(meta.file) + ".mp4"}
      />
      <div className="versions" aria-label="可用版本">
        {versions.map((job) => (
          <Button
            key={job.id}
            aria-pressed={job.id === current.id}
            variant={job.id === current.id ? "default" : "outline"}
            onClick={() => play(job)}
          >
            <span>{job.meta.label}</span>
            <span>
              {[
                job.site,
                quality(job.meta.resolution),
                fileSize(job.meta.bytes),
              ]
                .filter(Boolean)
                .join(" · ")}
            </span>
          </Button>
        ))}
      </div>
      <section className="movie-info" aria-label="影片介绍">
        <h2>{meta.title}</h2>
        {meta.plot && <p className="synopsis">{meta.plot}</p>}
        <dl>
          {facts.map(([label, value]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
        {meta.genres.length > 0 && (
          <div className="tags" aria-label="影片标签">
            {meta.genres.map((tag) => (
              <Button
                key={tag}
                variant="outline"
                size="sm"
                onClick={() => filter(tag)}
              >
                {tag}
              </Button>
            ))}
          </div>
        )}
      </section>
      {meta.stills?.length > 0 && (
        <Gallery items={meta.stills} base={base} player={player} />
      )}
    </>
  );
}
