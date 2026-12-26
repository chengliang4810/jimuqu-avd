import React, { useState } from "react";
import { Pause, Play } from "lucide-react";
import { Button } from "./button";
import { ListSearch } from "./list";
const logTime = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric",
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hourCycle: "h23",
});

export function Logs({ logs }) {
  const [snapshot, freeze] = useState(null);
  const [query, setQuery] = useState("");
  const entries = snapshot ?? logs;
  const term = query.trim().toLowerCase();
  const items = entries
    .map((log) => ({
      ...log,
      time: logTime.format(new Date(log.timestamp)).replaceAll("/", "-"),
    }))
    .filter((log) =>
      (log.time + " " + log.message).toLowerCase().includes(term),
    );
  return (
    <div className="logs">
      <div className="list-tools">
        <ListSearch
          list={{ query, setQuery, search: setQuery }}
          placeholder="搜索时间或内容"
        />
        <Button
          variant="outline"
          aria-pressed={!!snapshot}
          onClick={() => freeze(snapshot ? null : logs)}
        >
          {snapshot ? <Play /> : <Pause />}
          {snapshot ? "恢复更新" : "暂停更新"}
        </Button>
      </div>
      <div className="log-count" role="status">
        {snapshot ? "已暂停显示新记录" : "自动更新"} · {items.length} 条记录
      </div>
      <section className="panel log-panel" aria-label="运行记录">
        {items.length ? (
          <ol>
            {items.map(({ timestamp, time, message }, i) => (
              <li key={timestamp + i}>
                <time dateTime={timestamp} title={timestamp}>
                  {time}
                </time>
                <span>{message}</span>
              </li>
            ))}
          </ol>
        ) : term ? (
          "没有匹配的记录"
        ) : (
          "暂无运行记录"
        )}
      </section>
    </div>
  );
}
