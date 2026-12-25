import React, { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight, Search, X } from "lucide-react";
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
    site: filter.site || "",
    kind: filter.kind || "",
    narrow: (patch) => setFilter((old) => ({ ...old, ...patch, page: 1 })),
    status: filter.status || "",
    setStatus: (status) => setFilter((old) => ({ ...old, status, page: 1 })),
    query,
    setQuery,
    search,
    change,
    data: visible?.data,
    error: visible?.error,
    retry: () => retry((n) => n + 1),
  };
}

export function ListSearch({ list, placeholder }) {
  return (
    <div className="search">
      <Search size={17} />
      <Input
        aria-label={placeholder}
        placeholder={placeholder}
        value={list.query}
        maxLength={200}
        onChange={(e) => list.setQuery(e.target.value)}
      />
      {list.query && (
        <Button
          variant="ghost"
          size="icon-xs"
          aria-label="清空搜索"
          onClick={() => list.search("")}
        >
          <X />
        </Button>
      )}
    </div>
  );
}

export function Pagination({ list }) {
  const { total, page, size } = list.data;
  const pages = Math.ceil(total / size);
  if (total <= 12 && !list.query) return null;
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
              每页 {n} 项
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
              min={1}
              max={pages}
              required
              defaultValue={page}
            />
            <span>/ {pages} 页</span>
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
