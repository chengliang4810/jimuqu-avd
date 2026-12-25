import React, { useState, useEffect, useRef } from "react";
import { Button } from "./button";
import { Input } from "./input";

const labels = {
  code: "影片番号",
  actors: "演员",
  studio: "片商",
  series: "系列",
  genres: "标签",
  title: "标题关键词",
};
export function Cleanup({ request, post, close, done, status }) {
  const dialog = useRef(null);
  const { mode, ids = [], codes = [] } = request;
  const deleting = mode === "delete",
    manage = mode === "manage";
  const [field, setField] = useState("code"),
    [term, setTerm] = useState(""),
    [choices, setChoices] = useState({}),
    [saved, setSaved] = useState([]),
    [preview, setPreview] = useState(null),
    [busy, setBusy] = useState(false),
    [error, setError] = useState("");
  const api = async (op, v) => (await post(op, v)).json();
  async function run(fn) {
    setBusy(true);
    setError("");
    try {
      await fn();
    } catch (e) {
      setError(e.message);
      setPreview(null);
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    const el = dialog.current;
    el.showModal();
    if (manage) run(async () => setSaved(await api("rules", null)));
    else if (!deleting && ids.length === 1)
      run(async () => setChoices(await api("choices", ids[0])));
    return () => el.close();
  }, []);
  const options = [choices[field]].flat().filter(Boolean);
  const rules = deleting
    ? []
    : field === "code" && codes.length
      ? [...new Set(codes)].map((value) => ({ kind: field, value }))
      : [{ kind: field, value: term.trim() }];
  const data = { ids: deleting ? ids : [], rules };
  const title = manage ? "屏蔽管理" : deleting ? "删除任务" : "屏蔽";
  return (
    <dialog
      className="cleanup"
      ref={dialog}
      onCancel={(e) => {
        e.preventDefault();
        if (!busy) close();
      }}
    >
      <h2>{title}</h2>
      {manage ? (
        <>
          {!busy && !saved.length && <p>暂无屏蔽规则</p>}
          {saved.map((r) => (
            <div className="rule-line" key={JSON.stringify(r)}>
              <span>
                {labels[r.kind]} · {r.value}
              </span>
              <Button
                disabled={busy}
                variant="outline"
                onClick={() =>
                  run(async () => {
                    await api("unblock", r);
                    setSaved(saved.filter((x) => x !== r));
                  })
                }
              >
                解除屏蔽
              </Button>
            </div>
          ))}
          <p>解除后可以重新下载，已删除的文件不会恢复。</p>
        </>
      ) : (
        <>
          {!deleting && (
            <>
              <label>
                屏蔽条件
                <select
                  aria-label="屏蔽条件"
                  disabled={busy || !!preview}
                  value={field}
                  onChange={(e) => {
                    setField(e.target.value);
                    setTerm("");
                  }}
                >
                  {Object.entries(labels).map(([k, v]) => (
                    <option value={k} key={k}>
                      {v}
                    </option>
                  ))}
                </select>
              </label>
              {field === "code" && codes.length ? (
                <p>{rules.map((r) => r.value).join("、")} · 所有站点和版本</p>
              ) : (
                <>
                  <Input
                    aria-label="规则内容"
                    disabled={busy || !!preview}
                    maxLength={200}
                    value={term}
                    onChange={(e) => setTerm(e.target.value)}
                    placeholder={
                      field === "title"
                        ? "标题包含关键词时屏蔽"
                        : "输入完整" + labels[field]
                    }
                  />
                  {!preview && (
                    <div className="suggestions">
                      {options.map((v) => (
                        <Button
                          key={v}
                          variant="outline"
                          onClick={() => setTerm(v)}
                        >
                          {v}
                        </Button>
                      ))}
                      {ids.length === 1 &&
                        !options.length &&
                        field !== "title" && (
                          <Button
                            disabled={busy}
                            variant="outline"
                            onClick={() =>
                              run(async () =>
                                setChoices(await api("lookup", ids[0])),
                              )
                            }
                          >
                            获取影片资料
                          </Button>
                        )}
                    </div>
                  )}
                </>
              )}
              <p>
                规则对整个媒体库和下载队列生效。资料不全的任务会在获取详情后再次检查。
              </p>
            </>
          )}
          {preview && (
            <>
              <strong>
                将清理 {preview.length} 条任务，含{" "}
                {preview.filter((x) => x.status === "done").length} 部成片
              </strong>
              <div className="affected">
                {preview.map((x) => (
                  <div key={x.id}>
                    {x.code} · {x.site} · {status[x.status]} {x.file || ""}
                  </div>
                ))}
              </div>
              <p className="danger">
                确认后将停止命中任务并永久删除对应视频、NFO、图片和分片。
                {deleting
                  ? "以后仍可被订阅重新添加。"
                  : "保存屏蔽规则，阻止再次下载。"}
              </p>
            </>
          )}
        </>
      )}
      {error && <em>{error}</em>}
      <div className="cleanup-footer">
        <Button variant="outline" disabled={busy} onClick={close}>
          关闭
        </Button>
        {preview && (
          <Button
            variant="outline"
            disabled={busy}
            onClick={() => setPreview(null)}
          >
            返回修改
          </Button>
        )}
        {!manage &&
          (!preview ? (
            <Button
              disabled={busy || rules.some((r) => !r.value)}
              onClick={() =>
                run(async () => setPreview(await api("cleanup-preview", data)))
              }
            >
              预览影响
            </Button>
          ) : (
            <Button
              disabled={busy || (deleting && !preview.length)}
              onClick={() =>
                run(async () =>
                  done(await api("cleanup", { ...data, confirmed: preview })),
                )
              }
            >
              {deleting ? "确认删除" : "确认屏蔽"}
            </Button>
          ))}
      </div>
    </dialog>
  );
}
