import React, { useEffect, useLayoutEffect, useState } from "react";
import { RotateCcw, RotateCw } from "lucide-react";
import { Button } from "./button";
import { Switch } from "./switch";

const key = "avd.playback";

// 键不存在代表未授权在此浏览器记住播放进度。每个版本单独记录，不保存标题或播放地址。
function read() {
  try {
    const data = JSON.parse(localStorage.getItem(key));
    if (Array.isArray(data))
      return data.filter(
        (row) => row && typeof row.id === "string" && Number.isFinite(row.time),
      );
  } catch {}
  return null;
}

function timestamp(seconds) {
  const minutes = Math.floor(seconds / 60);
  const parts = [
    Math.floor(minutes / 60),
    minutes % 60,
    Math.floor(seconds % 60),
  ];
  return parts
    .slice(minutes >= 60 ? 0 : 1)
    .map((n) => String(n).padStart(2, "0"))
    .join(":");
}

export function Playback({ player, job }) {
  const {
    id,
    meta: { bytes },
  } = job;
  const [enabled, setEnabled] = useState(() => read() !== null);
  const [error, setError] = useState(false);
  const [resumed, setResumed] = useState(0);
  const [rate, setRate] = useState(1);
  function toggle(on) {
    try {
      if (on) localStorage.setItem(key, JSON.stringify(read() ?? []));
      else localStorage.removeItem(key);
      setEnabled(on);
      setResumed(0);
      setError(false);
    } catch {
      setError(true);
    }
  }
  useEffect(() => {
    function update(e) {
      if (e.key === key || e.key === null) setEnabled(read() !== null);
    }
    window.addEventListener("storage", update);
    return () => window.removeEventListener("storage", update);
  }, []);
  useLayoutEffect(() => {
    const video = player.current;
    const match = read()?.find((row) => row.id === id && row.bytes === bytes);
    function restore() {
      if (
        match &&
        read() !== null &&
        match.time > 0 &&
        match.time < video.duration &&
        match.duration === video.duration
      ) {
        video.currentTime = match.time;
        setResumed(match.time);
      }
    }
    if (video.readyState >= 1) restore();
    else video.addEventListener("loadedmetadata", restore, { once: true });
    const sync = () => setRate(video.playbackRate);
    video.addEventListener("ratechange", sync);
    return () => {
      video.removeEventListener("loadedmetadata", restore);
      video.removeEventListener("ratechange", sync);
    };
  }, [id, bytes, player]);

  useLayoutEffect(() => {
    if (!enabled) return;
    const video = player.current;
    let next = 0;
    function save(e) {
      if (video.error || !video.duration || !Number.isFinite(video.duration))
        return;
      if (e?.type === "timeupdate" && Date.now() < next) return;
      next = Date.now() + 5000;
      const saved = read();
      if (!saved) return;
      const rest = saved.filter((row) => row.id !== id);
      const time = video.currentTime,
        duration = video.duration;
      const edge = Math.min(10, duration * 0.04);
      if (!video.ended && time >= edge && duration - time > edge)
        rest.unshift({ id, bytes, time, duration });
      try {
        localStorage.setItem(key, JSON.stringify(rest.slice(0, 100)));
      } catch {
        setError(true);
      }
    }
    const events = ["timeupdate", "pause", "ended", "seeked"];
    for (const event of events) video.addEventListener(event, save);
    window.addEventListener("pagehide", save);
    return () => {
      save();
      for (const event of events) video.removeEventListener(event, save);
      window.removeEventListener("pagehide", save);
    };
  }, [enabled, id, bytes, player]);

  function jump(seconds) {
    const video = player.current;
    if (video.duration)
      video.currentTime = Math.min(
        video.duration,
        Math.max(0, video.currentTime + seconds),
      );
  }
  return (
    <>
      <div className="playback-bar" role="group" aria-label="播放设置">
        <div className="seeking">
          <Button
            variant="ghost"
            size="sm"
            aria-label="后退 10 秒"
            onClick={() => jump(-10)}
          >
            <RotateCcw />
            10 秒
          </Button>
          <Button
            variant="ghost"
            size="sm"
            aria-label="前进 10 秒"
            onClick={() => jump(10)}
          >
            10 秒<RotateCw />
          </Button>
          <select
            aria-label="播放速度"
            value={rate}
            onChange={(e) => {
              player.current.playbackRate = Number(e.target.value);
            }}
          >
            {[...new Set([0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, rate])]
              .sort((a, b) => a - b)
              .map((n) => (
                <option value={n} key={n}>
                  {n}×
                </option>
              ))}
          </select>
        </div>
        <label>
          本机续播
          <Switch
            checked={enabled}
            onCheckedChange={toggle}
            aria-label="在本机记住播放进度"
          />
        </label>
      </div>
      {enabled && (
        <div className="resume-note">
          {resumed > 0 && (
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                player.current.currentTime = 0;
                setResumed(0);
              }}
            >
              已续播至 {timestamp(resumed)} · 从头播放
            </Button>
          )}
          <small>进度只保存在此浏览器。关闭本机续播会清除全部进度。</small>
        </div>
      )}
      {error && (
        <p role="alert" className="network-error">
          浏览器无法读写播放进度，请检查本地存储权限。
        </p>
      )}
    </>
  );
}
