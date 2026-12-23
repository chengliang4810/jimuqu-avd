import { Switch } from "./switch";
import { Textarea } from "./textarea";
import { Input } from "./input";
import { Card } from "./card";
import React, { useState, useEffect } from "react";
import { createRoot } from "react-dom/client";
import {
  Film,
  Download,
  Radio,
  Telescope,
  SlidersHorizontal,
  ScrollText,
  Plus,
  RefreshCw,
  Play,
  LockKeyhole,
  LogOut,
  Clapperboard,
  ExternalLink,
  X,
} from "lucide-react";
import { Button } from "./button";
import { fileSize, Movie, quality } from "./movie";
import { ListSearch, Pagination, useList } from "./list";
import { Storage } from "./storage";
import "./style.css";
const tabs = [
  "媒体库",
  "下载任务",
  "站点订阅",
  "网络代理",
  "下载设置",
  "运行日志",
];
const icons = [Film, Download, Radio, Telescope, SlidersHorizontal, ScrollText];
const logTime = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hourCycle: "h23",
});
const masked = "••••••";
const modes = {
  direct: "直接连接",
  external: "外部代理",
  internal: "内置代理",
};
const status = {
  running: "下载中",
  queued: "等待中",
  paused: "已暂停",
  failed: "失败",
  blocked: "访问受限，已停止自动重试",
  cancelled: "已取消",
  done: "已完成",
  skipped: "已跳过",
};
function SiteLink({ href, children }) {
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
function Logo() {
  return (
    <strong>
      <i>
        <Play size={18} fill="currentColor" />
      </i>
      AVD
    </strong>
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
function Transfer({ progress, paused }) {
  if (!progress?.total && !progress?.file) return null;
  const { file, completed, total, bytes, bytes_per_second, remaining_seconds } =
    progress;
  const finished = total > 0 && completed === total;
  const percent = total
    ? Math.floor((completed / total) * 1000) / 10 + "%"
    : "";
  const speed = paused ? 0 : bytes_per_second / 1e6;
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
        {finished && !paused
          ? file
            ? "正在校验"
            : "正在合并和校验"
          : percent || "已下载"}{" "}
        · {unit}
      </span>
      {!finished && (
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
function AddMovie({ submit, busy }) {
  const [edition, choose] = useState(null);
  function onAddress(event) {
    try {
      const url = new URL(event.currentTarget.value);
      if (["getav.co", "getav.net"].includes(url.hostname)) {
        choose(url.searchParams.get("uc") === "0" ? "0" : "1");
        return;
      }
    } catch {}
    choose(null);
  }
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        const link = event.currentTarget.link.value.trim();
        if (edition === null) return submit(link);
        const url = new URL(link);
        url.searchParams.set("uc", edition);
        submit(url.toString());
      }}
    >
      <h2>添加影片</h2>
      <label>
        Jable 或 GetAV 详情页地址
        <Input
          name="link"
          type="url"
          required
          placeholder="https://…"
          onChange={onAddress}
        />
      </label>
      {edition !== null && (
        <label>
          GetAV 版本
          <select value={edition} onChange={(e) => choose(e.target.value)}>
            <option value="1">AI 去码</option>
            <option value="0">原版</option>
          </select>
        </label>
      )}
      <Button disabled={busy}>加入下载队列</Button>
    </form>
  );
}
async function post(op, value) {
  const path =
    op === "login"
      ? "/login?remember=" + value.remember
      : op === "logout"
        ? "/logout"
        : "/api/" + op;
  const res = await fetch(path, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(op === "login" ? value.password : value),
  });
  if (op === "logout" && res.status === 401) return res;
  if (!res.ok)
    throw Error(res.status === 401 ? "访问密码错误" : await res.text());
  return res;
}
function App() {
  const [state, update] = useState(),
    [c, set] = useState(),
    [tab, go] = useState(0),
    [notice, msg] = useState(""),
    [checks, showChecks] = useState([]),
    [preview, setPreview] = useState(null),
    [networkError, setNetworkError] = useState(""),
    [video, play] = useState(),
    [adding, add] = useState(false),
    [pending, setPending] = useState(null);
  const busy = pending !== null;
  const library = useList("library", tab === 0 ? state?.revision : null, 24);
  const tasks = useList("tasks", tab === 1 ? state?.revision : null, 24);
  const list = [library, tasks][tab];
  const tracking =
    tab === 1 &&
    (Object.keys(state?.progress ?? {}).length > 0 ||
      tasks.data?.items.some((j) => j.status === "queued"));
  async function refresh() {
    const res = await fetch("/api/state");
    if (res.status === 401) {
      update(null);
      set(null);
      play(null);
      add(false);
      showChecks([]);
      setPreview(null);
      setNetworkError("");
      return;
    }
    const data = await res.json();
    update(data);
    set((old) => old || data.config);
  }
  useEffect(() => {
    let poll = () => refresh().catch(() => msg("服务连接失败"));
    poll();
    let timer = setInterval(poll, tracking ? 1000 : 4000);
    return () => clearInterval(timer);
  }, [tracking]);
  useEffect(() => {
    if (notice) {
      let id = setTimeout(() => msg(""), 4500);
      return () => clearTimeout(id);
    }
  }, [notice]);
  async function send(op, value = null) {
    setPending(op);
    if (["test", "save", "subscription"].includes(op)) {
      msg("");
      showChecks([]);
      setNetworkError("");
    }
    try {
      if (op === "subscription" || (op === "save" && c.mode === "internal")) {
        let loaded = preview;
        if (
          op === "subscription" ||
          (!loaded && (c.subscription !== masked || !state.nodes.length))
        ) {
          setPending("subscription");
          const response = await post("subscription", c.subscription.trim());
          loaded = await response.json();
          setPreview(loaded);
          if (c.node && !loaded.nodes.includes(c.node)) {
            set({ ...c, node: "" });
            throw Error("原节点已不在订阅中，请重新选择后保存。");
          }
        }
        if (op === "subscription") return;
        if (loaded)
          value = { ...value, preview: loaded.id, subscription: masked };
        setPending("save");
      }
      if (op === "movie") {
        const versions = await (await post("movie", value.code)).json();
        play({ id: value.id, versions });
        return;
      }
      const r = await post(op, value);
      if (op === "login") msg("");
      if (op === "logout") {
        window.location.reload();
        return;
      }
      if (op === "refresh") {
        const versions = await (await post("movie", current.meta.code)).json();
        play((previous) => previous && { ...previous, versions });
        msg("影片资料和 NFO 已更新");
      }
      if (op === "test") showChecks(await r.json());
      if (op === "save") {
        msg("设置已保存");
        if (c.subscription) set({ ...c, subscription: masked });
        setPreview(null);
      }
      if (op === "scan") msg("已安排扫描，请在运行日志查看结果");
      if (op === "add") {
        add(false);
        tasks.search("");
        go(1);
      }
      await refresh();
    } catch (e) {
      if (op === "subscription" || (op === "save" && tab === 3))
        setNetworkError(e.message);
      else msg(e.message);
    } finally {
      setPending(null);
    }
  }
  const toast = notice && <output>{notice}</output>;
  if (state === undefined) return toast || null;
  if (!state || !c)
    return (
      <section className="login">
        <Card>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const fields = e.currentTarget.elements;
              send("login", {
                password: fields.pass.value,
                remember: fields.remember.checked,
              });
            }}
          >
            <Logo />
            <h1>访问影音库</h1>
            <label>
              访问密码
              <Input
                name="pass"
                autoComplete="current-password"
                required
                minLength={6}
                type="password"
                placeholder="输入启动时设置的密码"
              />
            </label>
            <label className="remember-login">
              <input type="checkbox" name="remember" defaultChecked />
              在此设备上保持登录 30 天
            </label>
            <Button disabled={busy}>
              <LockKeyhole />
              进入
            </Button>
          </form>
        </Card>
        {toast}
      </section>
    );
  const saved = state.config;
  const nodes =
    preview?.nodes ??
    (c.subscription === saved.subscription ? state.nodes : []);
  const networkChanged =
    c.mode !== saved.mode ||
    c.timeout !== saved.timeout ||
    (c.mode === "external" && c.proxy !== saved.proxy) ||
    (c.mode === "internal" &&
      (preview !== null ||
        c.subscription !== saved.subscription ||
        c.node !== saved.node));
  const visibleChecks = networkChanged ? [] : checks;
  const jobs = tasks.data?.items;
  const movies = library.data?.items;
  const current =
    video?.versions.find((j) => j.id === video.id) ?? video?.versions[0];
  const labels = {
    "U-C": "无码流出 · 中文字幕",
    "M-C": "有码 · 中文字幕",
    "A-C": "AI 去码 · 中文字幕",
    U: "无码流出 · 无字幕",
    M: "有码 · 无字幕",
    A: "AI 去码 · 无字幕",
  };
  function move(i, delta) {
    const order = [...c.order];
    [order[i], order[i + delta]] = [order[i + delta], order[i]];
    set({ ...c, order });
  }
  function field(k, label, type = "text", min, max) {
    const props = {
      value: c[k],
      onChange: (e) =>
        set({
          ...c,
          [k]: type === "number" ? Number(e.target.value) : e.target.value,
        }),
    };
    return (
      <label>
        {label}
        {type === "checkbox" ? (
          <Switch
            checked={c[k]}
            onCheckedChange={(value) => set({ ...c, [k]: value })}
          />
        ) : (
          <Input {...props} type={type} min={min} max={max} required />
        )}
      </label>
    );
  }
  const empty = (title, action, onClick) => (
    <div className="empty">
      <Clapperboard size={40} strokeWidth={1.35} />
      <h2>{title}</h2>
      <Button variant="outline" onClick={onClick}>
        {action}
      </Button>
    </div>
  );
  return (
    <>
      <aside>
        <Logo />
        <nav>
          {tabs.map((t, i) => {
            const Icon = icons[i];
            return (
              <button key={t} aria-current={tab === i} onClick={() => go(i)}>
                <Icon size={18} />
                {t}
              </button>
            );
          })}
        </nav>
        <Button
          type="button"
          variant="ghost"
          className="sign-out"
          disabled={busy}
          onClick={() => send("logout")}
        >
          <LogOut />
          退出登录
        </Button>
        <small>AVD &nbsp; / &nbsp; 2.0</small>
      </aside>
      <main>
        <header>
          <h1>{tabs[tab]}</h1>
          {list && (
            <ListSearch
              list={list}
              placeholder={
                tab === 0 ? "搜索片名、番号、演员或标签" : "搜索标题或番号"
              }
            />
          )}
          <Button onClick={() => add(true)}>
            <Plus />
            添加影片
          </Button>
        </header>
        {list &&
          (list.data ? (
            <Pagination list={list} />
          ) : list.error ? (
            empty("列表加载失败", "重试", list.retry)
          ) : (
            <p role="status">正在加载列表…</p>
          ))}
        {tab === 0 && movies && (
          <>
            {movies.length ? (
              <div className="gridbox" style={{ "--count": movies.length }}>
                {movies.map((j) => (
                  <button key={j.id} onClick={() => send("movie", j)}>
                    <div className="art">
                      <Film />
                      <img
                        alt=""
                        loading="lazy"
                        src={"/media/" + j.file + "/poster.jpg"}
                        onError={(e) => (e.target.hidden = true)}
                      />
                    </div>
                    <b>{j.title}</b>
                    <small>
                      {j.code}
                      {j.resolution ? " · " + quality(j.resolution) : ""} ·{" "}
                      {j.labels.length} 个版本
                    </small>
                    <span className="edition-labels">
                      {[
                        ...new Set(
                          j.labels.map((label) => label.split(" · ")[0]),
                        ),
                      ].map((name) => (
                        <span key={name}>{name}</span>
                      ))}
                    </span>
                  </button>
                ))}
              </div>
            ) : library.query.trim() ? (
              empty("没有匹配的影片", "清空搜索", () => library.search(""))
            ) : (
              empty("媒体库暂无影片", "设置自动订阅", () => go(2))
            )}
          </>
        )}
        {tab === 1 &&
          jobs &&
          (jobs.length
            ? jobs.map((j) => (
                <article key={j.id}>
                  <div>
                    <b>{j.code}</b>
                    {j.title && j.title !== j.code && (
                      <div className="task-title">{j.title}</div>
                    )}
                    <p>
                      {[
                        j.site,
                        j.label,
                        quality(j.resolution),
                        status[j.status],
                      ]
                        .filter(Boolean)
                        .join(" · ")}
                    </p>
                    <Transfer
                      progress={state.progress[j.id] ?? j.progress}
                      paused={j.status === "paused"}
                    />
                    {j.error && <em>{j.error}</em>}
                    {j.status === "blocked" && (
                      <p>
                        <SiteLink href={j.url}>在浏览器查看原页</SiteLink>
                      </p>
                    )}
                  </div>
                  {j.status === "done" ? (
                    <Button onClick={() => send("movie", j)}>播放</Button>
                  ) : (
                    <>
                      <Button
                        variant="outline"
                        onClick={() =>
                          send(
                            ["running", "queued"].includes(j.status)
                              ? "pause"
                              : "retry",
                            j.id,
                          )
                        }
                      >
                        {["running", "queued"].includes(j.status)
                          ? "暂停"
                          : j.status === "paused"
                            ? "继续下载"
                            : j.status === "blocked"
                              ? "手动重试"
                              : "重新下载"}
                      </Button>
                      {j.status !== "cancelled" && (
                        <Button
                          variant="ghost"
                          onClick={() => send("cancel", j.id)}
                        >
                          取消
                        </Button>
                      )}
                    </>
                  )}
                </article>
              ))
            : tasks.query.trim()
              ? empty("没有匹配的任务", "清空搜索", () => tasks.search(""))
              : empty("暂无下载任务", "添加影片", () => add(true)))}
        {tab >= 2 && tab <= 4 && (
          <form
            className="panel"
            onSubmit={(e) => {
              e.preventDefault();
              if (
                c.retain &&
                c.retain !== state.config.retain &&
                !confirm("保存后将立即删除超出保留数量的旧影片，继续吗？")
              )
                return;
              if (
                !["all", "preferred"].includes(c.policy) &&
                (c.policy !== state.config.policy ||
                  c.order.join() !== state.config.order.join()) &&
                !confirm(
                  "应用后将删除已有更高优先级副本的低优先级版本及其 NFO 和图片。待确认版本不参与优先级清理。继续吗？",
                )
              )
                return;
              send("save", c);
            }}
          >
            {tab === 2 && (
              <div className="settings-columns">
                <section>
                  <h2>订阅分类</h2>
                  {field("jable", "Jable · 有码 · 中文字幕", "checkbox")}
                  {field("getav", "GetAV · AI 去码 · 每日热门", "checkbox")}
                </section>
                <section>
                  <h2>自动扫描</h2>
                  <p>定期扫描已开启的分类，按下载设置中的版本策略选择影片。</p>
                  {field("minutes", "扫描间隔（分钟）", "number", 1, 1440)}
                </section>
              </div>
            )}
            {tab === 3 && (
              <>
                <h2>连接方式</h2>
                <div className="modes">
                  {Object.entries(modes).map(([mode, label]) => (
                    <Button
                      key={mode}
                      type="button"
                      disabled={busy}
                      aria-pressed={c.mode === mode}
                      variant={c.mode === mode ? "default" : "outline"}
                      onClick={() => {
                        setNetworkError("");
                        set({ ...c, mode });
                      }}
                    >
                      {label}
                    </Button>
                  ))}
                </div>
                {c.mode === "external" && (
                  <>
                    {field("proxy", "HTTP 或 SOCKS5 代理地址", "url")}
                    <Button
                      type="button"
                      variant="outline"
                      onClick={() =>
                        set({ ...c, proxy: "socks5://127.0.0.1:19879" })
                      }
                    >
                      填入本机 SSH 代理地址
                    </Button>
                    <p>
                      Windows 版可在运行 AVD 的电脑上打开
                      ssh-proxy.cmd，连接后保持窗口开启。
                    </p>
                  </>
                )}
                {c.mode === "internal" && (
                  <>
                    <div className="subscription-field">
                      <div>
                        <label htmlFor="subscription">
                          HTTPS 订阅地址或 Clash YAML 配置
                        </label>
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          disabled={busy || !c.subscription.trim()}
                          onClick={() => send("subscription")}
                        >
                          <RefreshCw
                            className={
                              pending === "subscription" ? "animate-spin" : ""
                            }
                          />
                          {pending === "subscription" ? "加载中" : "加载节点"}
                        </Button>
                      </div>
                      <Textarea
                        id="subscription"
                        autoComplete="off"
                        spellCheck={false}
                        disabled={busy}
                        required={c.subscription !== masked}
                        placeholder={
                          c.subscription === masked
                            ? "已保存。粘贴新地址或 YAML 可替换当前订阅"
                            : "粘贴订阅地址或 Clash YAML"
                        }
                        value={c.subscription === masked ? "" : c.subscription}
                        onChange={(e) => {
                          setPreview(null);
                          setNetworkError("");
                          set({ ...c, subscription: e.target.value, node: "" });
                        }}
                      />
                    </div>
                    <label className="node-field">
                      <span>
                        节点{" "}
                        {nodes.length > 0 && (
                          <small>已加载 {nodes.length} 个节点</small>
                        )}
                      </span>
                      <select
                        disabled={busy || !nodes.length}
                        value={c.node}
                        onChange={(e) => {
                          setNetworkError("");
                          set({ ...c, node: e.target.value });
                        }}
                      >
                        <option value="">自动测速选择</option>
                        {nodes.map((n) => (
                          <option key={n}>{n}</option>
                        ))}
                      </select>
                    </label>
                  </>
                )}
                {networkError && (
                  <p className="network-error" role="alert">
                    {networkError}
                  </p>
                )}
                <p role="status">
                  {pending === "subscription"
                    ? "正在加载订阅，网络中断时会自动重试一次。"
                    : pending === "save" && c.mode === "internal"
                      ? "正在启动内置代理并保存设置。"
                      : networkChanged
                        ? "网络设置尚未保存，请先保存再测试。"
                        : pending === "test"
                          ? "正在依次检查 Jable、GetAV 和 HTTPS 连接，每项最多 15 秒。"
                          : `当前使用${modes[saved.mode]}。测试仅检查网络和两个分类页。`}
                </p>
                <div aria-live="polite">
                  {visibleChecks.map(({ name, page, ok, message, ms }) => (
                    <div key={name} className="connection-check">
                      <span>
                        {page ? <SiteLink href={page}>{name}</SiteLink> : name}
                      </span>
                      <span>{ok ? message : <em>{message}</em>}</span>
                      <small>{ms} ms</small>
                    </div>
                  ))}
                  {visibleChecks.length > 0 && (
                    <p>
                      点击站点名称可在新标签页查看原页。浏览器使用自己的网络设置，验证结果不会同步到
                      AVD。
                    </p>
                  )}
                </div>
              </>
            )}
            {tab === 4 && (
              <>
                <Storage
                  post={post}
                  value={c.directory}
                  saved={state.config.directory}
                  busy={busy}
                  change={(directory) =>
                    set((prev) => ({ ...prev, directory }))
                  }
                />
                <div className="settings-columns">
                  <section>
                    <h2>下载任务</h2>
                    {field("parallel", "同时下载数量", "number", 1, 16)}
                    {field("timeout", "网络超时（秒）", "number", 5, 300)}
                    {field("retries", "失败重试次数", "number", 0, 10)}
                    {field(
                      "retain",
                      "最多保留视频文件数（0 为不限）",
                      "number",
                      0,
                      999999,
                    )}
                  </section>
                  <section>
                    <h2>版本与影片资料</h2>
                    <label>
                      版本保留策略
                      <select
                        aria-label="版本保留策略"
                        value={c.policy}
                        onChange={(e) => set({ ...c, policy: e.target.value })}
                      >
                        <option value="preferred">
                          无码优先，同版本优先 4K
                        </option>
                        <option value="all">全部保留，同版本去重</option>
                        <option value="uncensored">无码流出优先</option>
                        <option value="chinese">中文字幕优先</option>
                        <option value="custom">自定义优先级</option>
                      </select>
                    </label>
                    {c.policy === "custom" && (
                      <>
                        <p>
                          从上到下优先级递减。每个番号保留优先级最高的已确认版本。
                        </p>
                        {c.order.map((key, i) => (
                          <div className="rank" key={key}>
                            <span>
                              {i + 1}. {labels[key]}
                            </span>
                            <Button
                              type="button"
                              variant="outline"
                              disabled={!i}
                              onClick={() => move(i, -1)}
                            >
                              上移
                            </Button>
                            <Button
                              type="button"
                              variant="outline"
                              disabled={i === c.order.length - 1}
                              onClick={() => move(i, 1)}
                            >
                              下移
                            </Button>
                          </div>
                        ))}
                      </>
                    )}
                    <p>
                      {c.policy === "preferred"
                        ? "同一番号优先下载无码流出，其次是 AI 去码，最后是有码。已有更优版本时跳过低优先级任务，已保存的影片会保留。"
                        : c.policy === "all"
                          ? "同一番号按版本类型和字幕区分，同版本不重复下载。"
                          : "高优先级版本下载成功后，自动删除同番号的低优先级版本。相同优先级及待确认版本分别保留。"}
                    </p>
                    <p>
                      同版本有多个片源时，依次选择 4K、1080p、720p
                      和更低清晰度。
                    </p>
                    {field("avatars", "保存演员头像", "checkbox")}
                    {field(
                      "enrich",
                      "从 JavBus 补充影片资料和剧照",
                      "checkbox",
                    )}
                    <p>剧照优先保存原图，原图不可用时保存缩略图。</p>
                  </section>
                </div>
              </>
            )}
            <footer>
              <Button disabled={busy}>
                {pending === "save" ? "保存中" : "保存设置"}
              </Button>
              {tab !== 4 && (
                <Button
                  disabled={busy || (tab === 3 && networkChanged)}
                  type="button"
                  variant="outline"
                  onClick={() => send(tab === 2 ? "scan" : "test")}
                >
                  <RefreshCw />
                  {tab === 2 ? "立即扫描" : "测试连接"}
                </Button>
              )}
            </footer>
          </form>
        )}
        {tab === 5 && (
          <section className="panel log-panel">
            {state.logs.length ? (
              <ol>
                {state.logs.map(({ timestamp, message }, i) => (
                  <li key={i}>
                    <time dateTime={timestamp} title={timestamp}>
                      {logTime.format(new Date(timestamp)).replaceAll("/", "-")}
                    </time>
                    <span>{message}</span>
                  </li>
                ))}
              </ol>
            ) : (
              "暂无运行记录"
            )}
          </section>
        )}
      </main>
      {(video || adding) && (
        <dialog
          ref={(el) => {
            if (el && !el.open) el.showModal();
          }}
          onCancel={() => {
            play(null);
            add(false);
          }}
        >
          <Button
            className="float-right"
            variant="ghost"
            aria-label="关闭"
            onClick={() => {
              play(null);
              add(false);
            }}
          >
            <X />
          </Button>
          {current ? (
            <Movie
              key={current.meta.file}
              current={current}
              versions={video.versions}
              play={(j) => play({ ...video, id: j.id })}
              updating={pending === "refresh"}
              reload={() => send("refresh", current.id)}
              filter={(tag) => {
                library.search(tag);
                go(0);
                play(null);
              }}
            />
          ) : (
            <AddMovie submit={(url) => send("add", url)} busy={busy} />
          )}
          {notice && <p role="status">{notice}</p>}
        </dialog>
      )}
      {toast}
    </>
  );
}
createRoot(document.getElementById("root")).render(<App />);
