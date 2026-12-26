import React, { useEffect, useRef, useState } from "react";
import {
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  Clapperboard,
  CircleAlert,
  LoaderCircle,
  SlidersHorizontal,
  Search,
  X,
} from "lucide-react";
import { Button } from "./button";
import { Input } from "./input";

export function useList(view, revision, pageSize) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState({ q: "", page: 1, size: pageSize });
  const [result, setResult] = useState(null);
  const [attempt, retry] = useState(0);
  const url = "/api/list?" + new URLSearchParams({ view, ...filter });
  const term = query.trim();

  useEffect(() => {
    if (term === filter.q) return;
    const timer = setTimeout(
      () => setFilter((old) => ({ ...old, q: term, page: 1 })),
      220,
    );
    return () => clearTimeout(timer);
  }, [term, filter.q]);

  useEffect(() => {
    if (revision == null || term !== filter.q) return;
    const controller = new AbortController();
    async function load() {
      const res = await fetch(url, { signal: controller.signal });
      if (!res.ok) throw Error(await res.text());
      const data = await res.json();
      if (controller.signal.aborted) return;
      if (data.page !== filter.page) {
        setFilter((old) => ({ ...old, page: data.page }));
        return;
      }
      setResult({ url, data });
    }
    load().catch((e) => {
      if (!controller.signal.aborted) setResult({ url, error: e.message });
    });
    return () => controller.abort();
  }, [url, revision, attempt, term, filter]);

  function search(text) {
    setQuery(text);
    setFilter((old) => ({ ...old, q: text.trim(), page: 1 }));
  }
  function change(page, size) {
    setFilter((old) => ({ ...old, page, size }));
    window.scrollTo(0, 0);
  }
  const visible = result?.url === url && term === filter.q ? result : null;
  return {
    sort: filter.sort || "",
    site: filter.site || "",
    kind: filter.kind || "",
    narrow: (patch) => setFilter((old) => ({ ...old, ...patch, page: 1 })),
    status: filter.status || "",
    filtered: !!(filter.site || filter.kind || filter.status),
    reset() {
      setFilter((old) => ({ ...old, site: "", kind: "", status: "", page: 1 }));
    },
    query,
    setQuery,
    search,
    change,
    data: visible?.data,
    counts: visible?.data?.counts,
    error: visible?.error,
    retry: () => retry((n) => n + 1),
  };
}

export function ListSearch({ list, placeholder }) {
  const input = useRef(null);
  useEffect(() => {
    function focus(event) {
      if (
        event.isComposing ||
        event.defaultPrevented ||
        document.querySelector("dialog[open]")
      )
        return;
      const shortcut =
        (event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k";
      const typing = event.target.closest?.(
        "input,textarea,select,[contenteditable]",
      );
      if (
        shortcut ||
        (event.key === "/" &&
          !typing &&
          !event.altKey &&
          !event.metaKey &&
          !event.ctrlKey)
      ) {
        event.preventDefault();
        input.current.focus();
        input.current.select();
      }
    }
    document.addEventListener("keydown", focus);
    return () => document.removeEventListener("keydown", focus);
  }, []);
  function clear() {
    list.search("");
    input.current.focus();
  }
  return (
    <div className="search">
      <Search size={17} />
      <Input
        ref={input}
        aria-label={placeholder}
        aria-keyshortcuts="/ Meta+k Control+k"
        enterKeyHint="search"
        autoComplete="off"
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return;
          if (e.key === "Escape") {
            e.preventDefault();
            if (list.query) clear();
            else input.current.blur();
          } else if (e.key === "Enter") {
            e.preventDefault();
            list.search(list.query);
            input.current.blur();
          }
        }}
        placeholder={placeholder}
        value={list.query}
        maxLength={200}
        onChange={(e) => list.setQuery(e.target.value)}
      />
      {!list.query && <kbd aria-hidden="true">/</kbd>}
      {list.query && (
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label="清空搜索"
          onClick={clear}
        >
          <X />
        </Button>
      )}
    </div>
  );
}

export function Filters({ list, tasks = false, children }) {
  const [expanded, setExpanded] = useState(false);
  const count = [list.status, list.site, list.kind].filter(Boolean).length;
  const prefix = tasks ? "任务" : "影片";
  return (
    <>
      <Button
        variant={count ? "default" : "outline"}
        className="toggle-filters"
        aria-expanded={expanded}
        onClick={() => setExpanded(!expanded)}
        aria-controls="list-filters"
      >
        <SlidersHorizontal />
        筛选{count ? " " + count : ""}
      </Button>
      <div className="filter-bar" id="list-filters" data-expanded={expanded}>
        {children}
        <select
          aria-label={prefix + "站点"}
          value={list.site}
          onChange={(e) => list.narrow({ site: e.target.value })}
        >
          <option value="">全部站点</option>
          <option>Jable</option>
          <option>GetAV</option>
        </select>
        <select
          aria-label={prefix + "版本"}
          value={list.kind}
          onChange={(e) => list.narrow({ kind: e.target.value })}
        >
          <option value="">全部版本</option>
          <option value="M">有码</option>
          <option value="A">AI 去码</option>
          <option value="U">无码 / 无码流出</option>
          <option value="X">无码（待确认）</option>
          <option value="O">原版</option>
        </select>
        {list.filtered && (
          <Button
            className="reset-filters"
            variant="ghost"
            onClick={list.reset}
            aria-label="清除筛选"
            title="清除筛选"
          >
            <X />
            <span>清除筛选</span>
          </Button>
        )}
      </div>
      <select
        className="list-sort"
        aria-label={prefix + "排序"}
        value={list.sort}
        onChange={(e) => list.narrow({ sort: e.target.value })}
      >
        <option value="">最新添加</option>
        <option value="oldest">最早添加</option>
        {tasks ? (
          <option value="active">下载优先</option>
        ) : (
          <option value="code">番号升序</option>
        )}
      </select>
    </>
  );
}

export function Pagination({ list }) {
  const { total, page, size } = list.data;
  const pages = Math.ceil(total / size);
  if (!total && !list.query && !list.filtered) return null;
  return (
    <div className="pagination" role="navigation" aria-label="列表分页">
      <span>共 {total} 项</span>
      {total > 12 && (
        <select
          aria-label="每页数量"
          value={size}
          onChange={(e) => list.change(1, Number(e.target.value))}
        >
          {[12, 24, 48, 96].map((n) => (
            <option key={n} value={n}>
              {n}/页
            </option>
          ))}
        </select>
      )}
      {pages > 1 && (
        <div className="page-buttons">
          <Button
            size="icon"
            variant="outline"
            aria-label="上一页"
            disabled={page === 1}
            onClick={() => list.change(page - 1, size)}
          >
            <ChevronLeft />
          </Button>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              list.change(e.currentTarget.elements.page.valueAsNumber, size);
            }}
          >
            <input
              key={page}
              aria-label="跳转页码"
              name="page"
              type="number"
              inputMode="numeric"
              min={1}
              max={pages}
              required
              defaultValue={page}
            />
            <span>
              / {pages}
              <span className="page-unit"> 页</span>
            </span>
          </form>
          <Button
            size="icon"
            variant="outline"
            aria-label="下一页"
            disabled={page === pages}
            onClick={() => list.change(page + 1, size)}
          >
            <ChevronRight />
          </Button>
        </div>
      )}
    </div>
  );
}

export function ListState({
  list,
  filteredTitle,
  missingTitle,
  emptyTitle,
  action,
  onClick,
}) {
  if (!list.data && !list.error)
    return (
      <div className="empty" role="status">
        <LoaderCircle className="animate-spin" />
        正在加载列表…
      </div>
    );
  const [title, label, run] = list.error
    ? ["列表加载失败", "重试", list.retry]
    : list.filtered
      ? [filteredTitle, "重置筛选", list.reset]
      : list.query.trim()
        ? [missingTitle, "清空搜索", () => list.search("")]
        : [emptyTitle, action, onClick];
  const Icon = list.error
    ? CircleAlert
    : list.filtered || list.query.trim()
      ? Search
      : Clapperboard;
  return (
    <div className="empty">
      <Icon size={46} strokeWidth={1.35} />
      <h2>{title}</h2>
      <Button variant="outline" onClick={run}>
        {label}
      </Button>
    </div>
  );
}

export function ListEnd({ list }) {
  const { page, size, total, items } = list.data;
  const pages = Math.ceil(total / size);
  if (items.length < 6 && pages <= 1) return null;
  return (
    <div className="list-end" role="navigation" aria-label="页尾导航">
      <Button variant="ghost" onClick={() => window.scrollTo(0, 0)}>
        <ArrowUp />
        回到顶部
      </Button>
      {pages > 1 && (
        <div className="page-buttons">
          <Button
            variant="outline"
            size="icon"
            aria-label="翻到上一页"
            disabled={page === 1}
            onClick={() => list.change(page - 1, size)}
          >
            <ChevronLeft />
          </Button>
          <span>
            {page} / {pages}
          </span>
          <Button
            variant="outline"
            size="icon"
            aria-label="翻到下一页"
            disabled={page === pages}
            onClick={() => list.change(page + 1, size)}
          >
            <ChevronRight />
          </Button>
        </div>
      )}
    </div>
  );
}
