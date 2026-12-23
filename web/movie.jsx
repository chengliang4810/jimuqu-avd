import React, { useRef, useState } from "react";
import { ChevronLeft, ChevronRight, RefreshCw, X } from "lucide-react";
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

export function Movie({ current, versions, play, filter, updating, reload }) {
  const player = useRef(null);
  const [error, setError] = useState(false);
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
      <div className="movie-bar">
        <h2>{meta.code}</h2>
        <Button variant="ghost" size="sm" onClick={reload} disabled={updating}>
          <RefreshCw className={updating ? "animate-spin" : ""} />
          {updating ? "刷新中" : "刷新资料"}
        </Button>
      </div>
      <video
        ref={player}
        controls
        autoPlay
        playsInline
        src={base + encodeURIComponent(meta.file) + ".mp4"}
        onError={() => setError(true)}
      />
      {error && (
        <em role="alert">视频无法播放，请检查文件或浏览器支持的视频格式。</em>
      )}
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
