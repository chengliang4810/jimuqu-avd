import React, { useEffect, useRef } from "react";
import {
  ExternalLink,
  Ban,
  Trash2,
  Pause,
  Play,
  RotateCcw,
  ShieldBan,
  X,
  Check,
  ArrowDownToLine,
  CircleAlert,
  Clock3,
  CirclePause,
  CircleMinus,
} from "lucide-react";
import { Button } from "./button";
import { Filters, Pagination, ListState, ListEnd } from "./list";
import { fileSize, quality } from "./movie";
export const status = {
  running: "下载中",
  queued: "等待中",
  retrying: "等待重试",
  paused: "已暂停",
  failed: "失败",
  blocked: "访问受限，已停止自动重试",
  cancelled: "已取消",
  done: "已完成",
  skipped: "已跳过",
};
export function SiteLink({ href, children }) {
  return (
    <a
      className="site-link"
      href={href}
      target="_blank"
      rel="noopener noreferrer"
      title="在新标签页打开原站，使用当前浏览器的网络设置"
    >
      {children}
      <ExternalLink size={14} aria-hidden="true" />
    </a>
  );
}
function remainingTime(seconds) {
  if (seconds == null) return "估算中";
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor(seconds / 60) % 60;
  const rest = seconds % 60;
  if (hours) return hours + " 小时 " + minutes + " 分";
  if (minutes) return minutes + " 分 " + rest + " 秒";
  return rest + " 秒";
}
function Transfer({ progress, paused, cached }) {
  if (!progress?.total && !progress?.file) {
    return progress?.completed ? (
      <small>
        已缓存 {progress.completed} 个分片 · {fileSize(progress.bytes)}
      </small>
    ) : null;
  }
  if (cached && progress.file) return <small>直接下载需重新开始</small>;
  const { file, completed, total, bytes, bytes_per_second, remaining_seconds } =
    progress;
  const finished = total > 0 && completed === total;
  const percent = total
    ? Math.floor((completed / total) * 1000) / 10 + "%"
    : "";
  const speed = paused || cached ? 0 : bytes_per_second / 1e6;
  const unit = file
    ? [fileSize(bytes), total && fileSize(total)].filter(Boolean).join(" / ")
    : completed + " / " + total + " 分片 · " + fileSize(bytes);
  return (
    <section className="transfer">
      <progress
        aria-label={file ? "文件下载进度" : "分片下载进度"}
        value={total ? completed : undefined}
        max={total || 1}
      />
      <span>
        {cached && "已缓存 "}
        {finished && !paused && !cached
          ? file
            ? "正在校验"
            : "正在合并和校验"
          : percent || "已下载"}{" "}
        · {unit}
      </span>
      {!finished && !cached && (
        <div className="rate">
          <span title="最近 5 秒接收的平均下载速度">
            下载速度{" "}
            <b>
              {speed > 0 && speed < 0.005 ? "<0.01" : speed.toFixed(2)} MB/s
            </b>
          </span>
          <span
            title={
              file
                ? "按剩余文件大小和最近 20 秒的下载速度估算"
                : "按已完成分片的平均大小和最近 20 秒的下载速度估算"
            }
          >
            预计剩余{" "}
            <b>
              {paused
                ? "—"
                : !total
                  ? "大小未知"
                  : remainingTime(remaining_seconds)}
            </b>
          </span>
        </div>
      )}
    </section>
  );
}

const stateIcon = {
  running: ArrowDownToLine,
  queued: Clock3,
  retrying: RotateCcw,
  failed: CircleAlert,
  done: Check,
  blocked: Ban,
  paused: CirclePause,
  cancelled: CircleMinus,
  skipped: CircleMinus,
};
const statusNames = { ...status, blocked: "访问受限", done: "已完成" };
function RowActions({ job, busy, send, open, block, showCleanup }) {
  const active = ["running", "queued"].includes(job.status);
  const done = job.status === "done";
  const resume = job.status === "paused";
  const Icon = done || resume ? Play : active ? Pause : RotateCcw;
  const label = done
    ? "播放"
    : active
      ? "暂停"
      : resume
        ? "继续下载"
        : job.status === "blocked"
          ? "手动重试"
          : job.status === "retrying" || job.status === "failed"
            ? "立即重试"
            : "重新下载";
  return (
    <div className="row-actions">
      <Button
        data-return-id={done ? job.id : undefined}
        variant="outline"
        disabled={busy}
        size="sm"
        onClick={() =>
          done ? open(job) : send(active ? "pause" : "retry", job.id)
        }
      >
        <Icon />
        {label}
      </Button>
      <Button
        variant="ghost"
        size="icon"
        disabled={busy}
        aria-label="屏蔽"
        title={"屏蔽 " + job.code}
        onClick={() => block([job])}
      >
        <Ban />
        <span>屏蔽</span>
      </Button>
      <Button
        variant="ghost"
        size="icon"
        disabled={busy}
        aria-label="删除"
        title={"删除 " + job.code}
        onClick={() => showCleanup({ mode: "delete", ids: [job.id] })}
      >
        <Trash2 />
        <span>删除</span>
      </Button>
    </div>
  );
}

function RetryInfo({ job, now, limit, offline, busy, send }) {
  const seconds = Math.max(0, job.retry_at - now);
  const time = new Date(job.retry_at * 1000).toLocaleTimeString("zh-CN", {
    hour12: false,
  });
  return (
    <div className="retry-info">
      <span>
        {seconds
          ? time + " 可重试（还需 " + remainingTime(seconds) + "）"
          : offline
            ? "等待代理恢复"
            : "已到重试时间，等待空位"}
      </span>
      <span>剩余 {Math.max(1, limit - job.attempts + 1)} 次</span>
      <button
        type="button"
        disabled={busy}
        onClick={() => send("pause", job.id)}
      >
        暂停
      </button>
    </div>
  );
}

export function Tasks({
  offline,
  now,
  limit,
  list,
  checked,
  setChecked,
  busy,
  progress,
  add,
  batchAction,
  ...actions
}) {
  const jobs = list.data?.items;
  const pageIds = jobs?.map((j) => j.id) ?? [];
  const chosen = new Set(checked.map((j) => j.id));
  const allPage = pageIds.length > 0 && pageIds.every((id) => chosen.has(id));
  const anchor = useRef(null);
  useEffect(() => {
    if (!checked.length) anchor.current = null;
  }, [checked.length]);

  function select(ids, on) {
    const range = new Set(ids);
    setChecked((old) => {
      const kept = old.filter((item) => !range.has(item.id));
      if (!on) return kept;
      const added = jobs
        .filter((item) => range.has(item.id))
        .map(({ id, code }) => ({ id, code }));
      return [...kept, ...added];
    });
  }
  function toggle(e, id) {
    let ids = [id];
    if (e.nativeEvent.shiftKey && pageIds.includes(anchor.current)) {
      const start = pageIds.indexOf(anchor.current),
        end = pageIds.indexOf(id);
      ids = pageIds.slice(Math.min(start, end), Math.max(start, end) + 1);
    }
    anchor.current = id;
    select(ids, e.target.checked);
  }
  const counts = list.counts;
  return (
    <div className="tasks">
      <div className="list-tools">
        <Filters list={list} tasks>
          <select
            aria-label="任务状态"
            value={list.status}
            onChange={(e) => list.narrow({ status: e.target.value })}
          >
            <option value="">全部状态</option>
            {Object.entries(statusNames).map(([key, name]) => (
              <option key={key} value={key}>
                {name}
                {counts ? " · " + (counts[key] || 0) : ""}
              </option>
            ))}
          </select>
        </Filters>
        <Button
          variant="ghost"
          className="manage-rules"
          onClick={() => actions.showCleanup({ mode: "manage" })}
        >
          <ShieldBan />
          屏蔽管理
        </Button>
      </div>
      <div className="task-toolbar" data-active={checked.length > 0}>
        <div className="batch-actions">
          {checked.length > 0 && (
            <Button
              variant="ghost"
              onClick={() => setChecked([])}
              aria-label={"清空选择（" + checked.length + "）"}
              title="清空选择"
            >
              <X />
              已选 {checked.length}
            </Button>
          )}
          {[
            ["retry-batch", "重试", RotateCcw],
            ["block", "屏蔽", Ban],
            ["delete-batch", "删除", Trash2],
          ].map(([op, label, Icon]) => (
            <Button
              key={op}
              variant="ghost"
              title={"批量" + label}
              aria-label={"批量" + label}
              disabled={busy || !checked.length}
              onClick={() => batchAction(op)}
            >
              <Icon />
              <span>
                <span className="batch-prefix">批量</span>
                {label}
              </span>
            </Button>
          ))}
        </div>
        {list.data && <Pagination list={list} />}
      </div>
      {jobs?.length ? (
        <div className="task-scroll">
          <table className="task-table" aria-label="下载任务列表">
            <thead>
              <tr>
                <th>
                  <label className="row-check">
                    <input
                      type="checkbox"
                      aria-label="全选本页"
                      disabled={busy}
                      checked={allPage}
                      ref={(node) => {
                        if (node)
                          node.indeterminate =
                            !allPage && pageIds.some((id) => chosen.has(id));
                      }}
                      onChange={() => {
                        anchor.current = null;
                        select(pageIds, !allPage);
                      }}
                    />
                    <span>全选本页</span>
                  </label>
                </th>
                <th>番号</th>
                <th>标题</th>
                <th>站点 / 版本</th>
                <th>状态</th>
                <th>下载进度</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {jobs.map((j) => {
                const transfer = progress[j.id] ?? j.progress;
                const Icon = stateIcon[j.status] ?? CircleMinus;
                return (
                  <tr key={j.id} data-selected={chosen.has(j.id)}>
                    <td>
                      <label className="row-check">
                        <input
                          type="checkbox"
                          disabled={busy}
                          aria-label={"选择 " + j.code}
                          checked={chosen.has(j.id)}
                          onChange={(e) => toggle(e, j.id)}
                        />
                      </label>
                    </td>
                    <td>
                      <b>{j.code}</b>
                    </td>
                    <td>
                      <div className="task-title" title={j.title}>
                        {j.title || "—"}
                      </div>
                      {j.status === "retrying" && (
                        <RetryInfo
                          offline={offline}
                          job={j}
                          now={now}
                          limit={limit}
                          busy={busy}
                          send={actions.send}
                        />
                      )}
                      {j.error &&
                        (j.status === "retrying" ? (
                          <small>上次尝试 · {j.error}</small>
                        ) : (
                          <em>{j.error}</em>
                        ))}
                      {j.status === "queued" && j.priority === 2 && (
                        <small>已优先排队</small>
                      )}
                      {j.status === "blocked" && (
                        <SiteLink href={j.url}>在浏览器查看原页</SiteLink>
                      )}
                    </td>
                    <td>
                      {j.site}
                      <small>
                        {[j.label, quality(j.resolution)]
                          .filter(Boolean)
                          .join(" · ")}
                      </small>
                    </td>
                    <td>
                      <span className={"task-state " + j.status}>
                        <Icon size={14} />
                        {statusNames[j.status] ?? j.status}
                      </span>
                    </td>
                    <td className={transfer ? "has-transfer" : ""}>
                      {transfer ? (
                        <Transfer
                          progress={transfer}
                          paused={j.status === "paused"}
                          cached={!["paused", "running"].includes(j.status)}
                        />
                      ) : j.status === "done" ? (
                        "100%"
                      ) : (
                        "—"
                      )}
                    </td>
                    <td>
                      <RowActions job={j} busy={busy} {...actions} />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      ) : (
        <ListState
          list={list}
          filteredTitle="没有符合条件的任务"
          missingTitle="没有匹配的任务"
          emptyTitle="暂无下载任务"
          action="添加影片"
          onClick={add}
        />
      )}
      {list.data && <ListEnd list={list} />}
    </div>
  );
}
