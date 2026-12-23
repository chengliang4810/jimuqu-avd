import React, { useEffect, useState } from "react";
import { FolderOpen, FolderPlus, RefreshCw } from "lucide-react";
import { Button } from "./button";

let host;
async function connect() {
  const { TrimApp } = await import("@trimjs/web-app");
  host ??= new TrimApp();
  await host.ready();
  return host.isStandaloneWeb ? null : host;
}

export function Storage({ post, value, saved, change, busy }) {
  const [folders, setFolders] = useState(null);
  const [sdk, setSdk] = useState(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const selected = value || folders?.default;
  const missing =
    value && folders && !folders.error && !folders.paths.includes(value);
  const read = async () => (await post("folders", null)).json();
  useEffect(() => {
    let active = true;
    read()
      .then((data) => {
        if (!active) return;
        setFolders(data);
        if (data.fnos)
          connect()
            .then((s) => active && setSdk(s))
            .catch(() => {});
      })
      .catch((e) => active && setError(e.message))
      .finally(() => active && setLoading(false));
    return () => {
      active = false;
    };
  }, [post]);

  async function run(operation) {
    setLoading(true);
    setError("");
    try {
      if (operation === "open") {
        await sdk.openFileManager(selected);
        return;
      }
      let chosen = [];
      if (operation === "pick") {
        const result = await sdk.pickSharedFile({
          title: "选择影片存储目录",
          okText: "授权并选择",
          creatable: true,
          sidebarGroup: [
            "myFiles",
            "favorites",
            "team",
            "otherShare",
            "external",
            "remote",
          ],
        });
        if (!result) return;
        if (result.code !== 0)
          throw Error(result.msg || "请使用飞牛管理员账号授权目录");
        chosen = result.data || [];
        if (!chosen.length) return;
      }
      const data = await read();
      setFolders(data);
      if (!chosen.length) return;
      const path = chosen.find((p) => data.paths.includes(p));
      if (path) change(path);
      else if (chosen.includes(data.default)) change(null);
      else throw Error("授权目录尚未更新，请刷新目录后选择。");
    } catch (e) {
      setError(e.message || "无法访问目录，请检查飞牛的应用授权。");
    } finally {
      setLoading(false);
    }
  }
  const disabled = busy || loading;
  return (
    <section className="storage" aria-label="影片存储位置">
      <h2>影片存储位置</h2>
      <div className="storage-row">
        {folders?.fnos ? (
          <select
            aria-label="影片存储目录"
            disabled={disabled}
            value={value ?? ""}
            onChange={(e) => change(e.target.value || null)}
          >
            <option value="">应用文件 / avd / videos（默认）</option>
            {value && !folders.paths.includes(value) && (
              <option value={value}>
                {value}
                {missing && "（未授权）"}
              </option>
            )}
            {folders.paths.map((p) => (
              <option key={p} value={p}>
                {p}
              </option>
            ))}
          </select>
        ) : (
          <span>
            {selected ?? (loading ? "正在读取目录…" : "无法读取目录")}
          </span>
        )}
        {(folders?.fnos || !folders) && (
          <div className="storage-actions">
            {sdk && (
              <Button
                type="button"
                variant="outline"
                disabled={disabled}
                onClick={() => run("pick")}
              >
                <FolderPlus />
                选择文件夹
              </Button>
            )}
            {sdk && (
              <Button
                type="button"
                variant="outline"
                disabled={disabled || !!missing}
                onClick={() => run("open")}
              >
                <FolderOpen />
                打开目录
              </Button>
            )}
            <Button
              type="button"
              variant="outline"
              disabled={disabled}
              onClick={() => run("refresh")}
            >
              <RefreshCw className={loading ? "animate-spin" : ""} />
              刷新目录
            </Button>
          </div>
        )}
      </div>
      {folders?.fnos && <p className="storage-path">{selected}</p>}
      {folders?.fnos && !sdk && (
        <p>
          在飞牛「应用中心 → AVD → 应用设置 →
          可访问的文件」中添加读写目录，再点击「刷新目录」。
        </p>
      )}
      <p>
        影片校验通过后，视频、同名 NFO 和图片会一起存入此目录。
        {folders?.fnos && "下载分片保存在 AVD 私有目录，不参与影视扫描。"}
        {folders?.fnos && "更改目录仅影响尚未开始下载的任务。"}
      </p>
      {value !== saved && (
        <p className="storage-change">
          保存设置后生效，当前目录为 {saved || "应用文件 / avd / videos"}。
        </p>
      )}
      {(error || folders?.error || missing) && (
        <p className="network-error" role="alert">
          {error ||
            folders?.error ||
            "此目录已不在授权列表中，请重新授权或更换目录。"}
        </p>
      )}
    </section>
  );
}
