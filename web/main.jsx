import { Switch } from "./switch";
import { Textarea } from "./textarea";
import { Input } from "./input";
import { Sidebar, Login, tabs } from "./shell";
import { Tasks, SiteLink, status } from "./tasks";
import { Library } from "./library";
import { Logs } from "./logs";
import React, { useState, useEffect, useRef } from "react";
import { createRoot } from "react-dom/client";
import {
  LoaderCircle,
  WifiOff,
  Undo2,
  Check,
  Plus,
  RefreshCw,
  X,
} from "lucide-react";
import { Button } from "./button";
import { Cleanup } from "./cleanup";
import { useWatch, WatchPage } from "./watch";
import { ListSearch, useList } from "./list";
import { Storage } from "./storage";
import { SiteSettings, subscriptionsChanged } from "./subscriptions";
import "./style.css";
const masked = "••••••";
const modes = {
  direct: "直接连接",
  external: "外部代理",
  internal: "内置代理",
};
function networkName(c) {
  return c.mode === "internal"
    ? "内置代理 · " + (c.node || "自动测速选择")
    : modes[c.mode];
}
// 只提交当前设置页，其他页面中尚未确认的选择保留在表单里。
function settingsFor(tab, draft, saved) {
  const keys = {
    2: ["getav", "getav_filters", "jable", "minutes", "paging"],
    3: [
      "mode",
      ...(draft.mode === "internal"
        ? ["subscription", "node"]
        : draft.mode === "external"
          ? ["proxy"]
          : []),
    ],
    4: [
      "directory",
      "parallel",
      "retries",
      "task_retries",
      "timeout",
      "retain",
      "policy",
      "order",
      "avatars",
      "enrich",
    ],
  };
  const value = { ...saved };
  for (const key of keys[tab]) value[key] = draft[key];
  return value;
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
          autoFocus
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
    [tab, go] = useState(() => (history.state?.avdFrom === 1 ? 1 : 0)),
    [notice, msg] = useState(""),
    [checks, showChecks] = useState([]),
    [preview, setPreview] = useState(null),
    [networkError, setNetworkError] = useState(""),
    [adding, add] = useState(false),
    [pending, setPending] = useState(null);
  const busy = pending !== null;
  const [offline, setOffline] = useState(false);
  const inflight = useRef(null);
  const watch = useWatch(tab);
  const revision = watch.code || offline ? null : state?.revision;
  const library = useList("library", tab === 0 ? revision : null, 24);
  const tasks = useList("tasks", tab === 1 ? revision : null, 24);
  const [checked, setChecked] = useState([]);
  const [cleanup, showCleanup] = useState(null);
  const modal = cleanup && (
    <Cleanup
      request={cleanup}
      post={post}
      status={status}
      close={() => showCleanup(null)}
      done={async (n) => {
        showCleanup(null);
        setChecked([]);
        if (watch.code) watch.leave();
        msg(
          (cleanup.mode === "delete" ? "删除成功" : "已屏蔽") +
            "，已清理 " +
            n +
            " 条任务",
        );
        await refresh();
      }}
    />
  );
  function block(selection) {
    showCleanup({
      mode: "block",
      ids: selection.map((j) => j.id),
      codes: selection.map((j) => j.code),
    });
  }
  useEffect(() => {
    setChecked([]);
  }, [tab, tasks.query, tasks.status, tasks.site, tasks.kind]);
  async function batchAction(op) {
    const ids = checked.map((j) => j.id);
    if (op === "delete-batch") return showCleanup({ mode: "delete", ids });
    if (op === "block") return block(checked);
    if (
      !confirm(
        "重试勾选的 " +
          checked.length +
          " 条任务？正在下载、等待中和已完成的任务会跳过。",
      )
    )
      return;
    setPending(op);
    try {
      const count = await (await post(op, ids)).json();
      setChecked([]);
      msg("已重试 " + count + " 个任务，跳过 " + (ids.length - count) + " 个");
      await refresh();
    } catch (e) {
      msg(e.message);
    } finally {
      setPending(null);
    }
  }
  const list = [library, tasks][tab];
  const tracking =
    !watch.code &&
    tab === 1 &&
    (Object.keys(state?.progress ?? {}).length > 0 ||
      tasks.data?.items.some((j) => ["queued", "retrying"].includes(j.status)));
  async function refresh() {
    inflight.current?.abort();
    const controller = new AbortController();
    inflight.current = controller;
    const timeout = setTimeout(() => controller.abort(), 12000);
    try {
      const res = await fetch("/api/state", { signal: controller.signal });
      if (inflight.current !== controller) return;
      if (res.status === 401) {
        setOffline(false);
        showCleanup(null);
        setChecked([]);
        update(null);
        set(null);
        add(false);
        showChecks([]);
        setPreview(null);
        setNetworkError("");
        return;
      }
      if (!res.ok) throw Error();
      const data = await res.json();
      if (inflight.current !== controller) return;
      setOffline(false);
      update(data);
      set((old) => old || data.config);
    } catch {
      if (inflight.current === controller) setOffline(true);
    } finally {
      clearTimeout(timeout);
      if (inflight.current === controller) inflight.current = null;
    }
  }
  useEffect(() => {
    const poll = () => {
      if (!inflight.current && !document.hidden) refresh();
    };
    poll();
    const timer = setInterval(poll, tracking ? 1000 : 4000);
    document.addEventListener("visibilitychange", poll);
    window.addEventListener("online", poll);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", poll);
      window.removeEventListener("online", poll);
    };
  }, [tracking]);
  useEffect(() => {
    if (notice) {
      let id = setTimeout(() => msg(""), 4500);
      return () => clearTimeout(id);
    }
  }, [notice]);
  useEffect(() => {
    showChecks([]);
  }, [c?.mode, c?.proxy, c?.timeout, c?.node, c?.subscription, preview?.id]);
  async function send(op, value = null) {
    setPending(op);
    if (["test", "save", "subscription"].includes(op)) {
      msg("");
      showChecks([]);
      setNetworkError("");
    }
    try {
      if (op === "test") {
        value = { mode: c.mode, timeout: state.config.timeout };
        if (c.mode === "external") value.proxy = c.proxy;
        if (c.mode === "internal") value.node = c.node;
      }
      if (
        op === "subscription" ||
        ((op === "test" || (op === "save" && tab === 3)) &&
          c.mode === "internal")
      ) {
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
        if (loaded) {
          value = { ...value, preview: loaded.id };
          if (op === "save") value.subscription = masked;
        }
        setPending(op);
      }
      const r = await post(op, value);
      if (op === "login") msg("");
      if (op === "logout") {
        window.location.reload();
        return;
      }
      if (op === "test") showChecks(await r.json());
      if (op === "save") {
        msg("设置已保存");
        if (tab === 3) {
          set((old) => ({
            ...old,
            proxy: value.proxy,
            node: value.node,
            subscription: value.subscription ? masked : "",
          }));
          setPreview(null);
        }
      }
      if (op === "retry") msg("已优先排队，有空位时开始下载");
      if (op === "scan") msg("已安排扫描，请在运行日志查看结果");
      if (op === "add") {
        add(false);
        tasks.search("");
        tasks.narrow({ status: "", site: "", kind: "", sort: "" });
        go(1);
      }
      await refresh();
    } catch (e) {
      if (
        op === "test" ||
        op === "subscription" ||
        (op === "save" && tab === 3)
      )
        setNetworkError(e.message);
      else msg(e.message);
    } finally {
      setPending(null);
    }
  }
  const toast = offline ? (
    <output className="offline" role="alert">
      <WifiOff size={16} />
      服务连接中断，正在重连
    </output>
  ) : (
    !adding && notice && <output>{notice}</output>
  );
  if (state === undefined)
    return (
      <div className="boot" role="status">
        {offline ? (
          <>
            <WifiOff size={32} />
            <h2>暂时无法连接 AVD</h2>
            <Button variant="outline" onClick={refresh}>
              重新连接
            </Button>
          </>
        ) : (
          <>
            <LoaderCircle className="animate-spin" />
            正在连接影音库…
          </>
        )}
      </div>
    );
  if (!state || !c)
    return (
      <Login
        busy={busy}
        submit={(value) => send("login", value)}
        notice={notice || (offline ? "连接中断，请检查服务" : "")}
      />
    );
  if (watch.code)
    return (
      <>
        {modal}
        <WatchPage
          block={(j) =>
            showCleanup({ mode: "block", ids: [j.id], codes: [j.meta.code] })
          }
          key={watch.code}
          watch={watch}
          fromTasks={tab === 1}
          post={post}
          notify={msg}
          filter={(tag) => {
            library.reset();
            library.search(tag);
            go(0);
          }}
        />
        {toast}
      </>
    );
  const saved = state.config;
  const sitesChanged = subscriptionsChanged(c, saved);
  const scanDisabled =
    state.scanning || sitesChanged || !(saved.jable || saved.getav);
  const nodes =
    preview?.nodes ??
    (c.subscription === saved.subscription ? state.nodes : []);
  const networkChanged =
    c.mode !== saved.mode ||
    (c.mode === "external" && c.proxy !== saved.proxy) ||
    (c.mode === "internal" &&
      (preview !== null ||
        c.subscription !== saved.subscription ||
        c.node !== saved.node));
  const dirty = {
    2: sitesChanged,
    3: networkChanged,
    4: JSON.stringify(settingsFor(4, c, saved)) !== JSON.stringify(saved),
  };
  function revert() {
    if (tab === 3) {
      set({
        ...c,
        mode: saved.mode,
        proxy: saved.proxy,
        node: saved.node,
        subscription: saved.subscription,
      });
      setPreview(null);
      setNetworkError("");
      showChecks([]);
    } else {
      set(settingsFor(tab, saved, c));
    }
    msg("");
  }
  const testDisabled =
    (c.mode === "external" && !c.proxy.trim()) ||
    (c.mode === "internal" && !c.subscription.trim());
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
      value: c[k] ?? "",
      onChange: (e) =>
        set({
          ...c,
          [k]:
            type === "number"
              ? e.target.value === ""
                ? null
                : Number(e.target.value)
              : e.target.value,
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
          <Input
            {...props}
            type={type}
            min={min}
            max={max}
            disabled={busy}
            required
          />
        )}
      </label>
    );
  }
  return (
    <>
      <Sidebar
        tab={tab}
        go={go}
        busy={busy}
        dirty={dirty}
        logout={() => send("logout")}
        progress={state.progress}
      />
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
          <Button
            onClick={() => {
              msg("");
              add(true);
            }}
            className="add-movie"
          >
            <Plus />
            添加影片
          </Button>
        </header>
        {modal}
        {tab === 0 && (
          <Library
            list={library}
            open={watch.open}
            block={(j) =>
              showCleanup({ mode: "block", ids: [j.id], codes: [j.code] })
            }
            setup={() => go(2)}
          />
        )}
        {tab === 1 && (
          <Tasks
            offline={state.offline}
            now={state.now}
            limit={state.config.task_retries}
            list={tasks}
            checked={checked}
            setChecked={setChecked}
            busy={busy}
            progress={state.progress}
            add={() => add(true)}
            open={watch.open}
            send={send}
            batchAction={batchAction}
            block={block}
            showCleanup={showCleanup}
          />
        )}
        {tab >= 2 && tab <= 4 && (
          <form
            className="panel"
            data-tab={tab}
            onSubmit={(e) => {
              e.preventDefault();
              if (
                tab === 4 &&
                c.retain &&
                c.retain !== state.config.retain &&
                !confirm("保存后将立即删除超出保留数量的旧影片，继续吗？")
              )
                return;
              if (
                tab === 4 &&
                !["all", "preferred"].includes(c.policy) &&
                (c.policy !== state.config.policy ||
                  c.order.join() !== state.config.order.join()) &&
                !confirm(
                  "应用后将删除已有更高优先级副本的低优先级版本及其 NFO 和图片。待确认版本不参与优先级清理。继续吗？",
                )
              )
                return;
              send("save", settingsFor(tab, c, saved));
            }}
          >
            {tab === 2 && (
              <SiteSettings
                config={c}
                set={set}
                next={state.next_pages}
                changed={sitesChanged}
                busy={busy}
              />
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
                      disabled={busy}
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
                      : pending === "test"
                        ? `正在通过${networkName(c)}测试 HTTPS、Jable 和 GetAV，每项最多 15 秒。`
                        : networkChanged
                          ? `当前使用${networkName(saved)}。可先测试所选设置，保存后才会切换。`
                          : `当前使用${networkName(saved)}。测试仅检查网络和两个分类页。`}
                </p>
                <div aria-live="polite">
                  {checks.length > 0 && (
                    <h3 className="check-heading">
                      测试结果 · {networkName(c)}
                      {networkChanged && "（未保存）"}
                    </h3>
                  )}
                  {checks.map(({ name, page, ok, message, ms }) => (
                    <div key={name} className="connection-check">
                      <span>
                        {page ? <SiteLink href={page}>{name}</SiteLink> : name}
                      </span>
                      <span>{ok ? message : <em>{message}</em>}</span>
                      <small>{ms} ms</small>
                    </div>
                  ))}
                  {checks.length > 0 && (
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
                    {field("retries", "单个分片重试次数", "number", 0, 10)}
                    {field("task_retries", "任务自动重试次数", "number", 0, 10)}
                    <small>
                      任务失败后依次等待 1、5、15、30 分钟，之后每次等 30
                      分钟。设为 0 可关闭任务自动重试。访问受限时需手动重试。
                    </small>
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
              {dirty[tab] ? (
                <div className="draft">
                  <span role="status">有未保存的更改</span>
                  <Button
                    variant="ghost"
                    type="button"
                    aria-label="撤销本页更改"
                    title="撤销本页更改"
                    disabled={busy}
                    onClick={revert}
                  >
                    <Undo2 />
                    <span>撤销</span>
                  </Button>
                </div>
              ) : null}
              <Button disabled={busy}>
                {pending === "save" ? (
                  <LoaderCircle className="animate-spin" />
                ) : (
                  <Check />
                )}
                {pending === "save" ? "保存中" : "保存设置"}
              </Button>
              {tab !== 4 && (
                <Button
                  disabled={busy || (tab === 2 ? scanDisabled : testDisabled)}
                  type="button"
                  variant="outline"
                  onClick={() => send(tab === 2 ? "scan" : "test")}
                >
                  <RefreshCw
                    className={
                      (tab === 2 && state.scanning) || pending === "test"
                        ? "animate-spin"
                        : ""
                    }
                  />
                  {tab === 2
                    ? state.scanning
                      ? "扫描中"
                      : "立即扫描"
                    : pending === "test"
                      ? "测试中"
                      : "测试连接"}
                </Button>
              )}
            </footer>
          </form>
        )}
        {tab === 5 && <Logs logs={state.logs} />}
      </main>
      {adding && (
        <dialog
          aria-label="添加影片"
          ref={(el) => {
            if (el && !el.open) el.showModal();
          }}
          onCancel={(e) => (busy ? e.preventDefault() : add(false))}
        >
          <Button
            disabled={busy}
            className="float-right"
            variant="ghost"
            aria-label="关闭"
            onClick={() => add(false)}
          >
            <X />
          </Button>
          <AddMovie submit={(url) => send("add", url)} busy={busy} />
          {notice && <p role="status">{notice}</p>}
        </dialog>
      )}
      {toast}
    </>
  );
}
createRoot(document.getElementById("root")).render(<App />);
