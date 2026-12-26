import React from "react";
import { Ban, Film, LayoutGrid, List, Play } from "lucide-react";
import { quality } from "./movie";
import { Filters, Pagination, ListState, ListEnd } from "./list";
import { usePreference } from "./shell";

function MovieCard({ job, open, block }) {
  const names = [...new Set(job.labels.map((label) => label.split(" · ")[0]))];
  return (
    <div className="movie-card">
      <button
        className="open-movie"
        data-return-id={job.id}
        title={job.title}
        onClick={() => open(job)}
      >
        <div className="art">
          <div className="missing-cover" aria-hidden="true">
            <Film size={30} strokeWidth={1.4} />
            {job.code}
          </div>
          <img
            key={job.file}
            alt=""
            loading="lazy"
            decoding="async"
            src={"/media/" + encodeURIComponent(job.file) + "/poster.jpg"}
            onError={(e) => (e.currentTarget.hidden = true)}
          />
          <span className="play-overlay">
            <Play fill="currentColor" size={20} />
          </span>
          {job.resolution && (
            <span className="quality">{quality(job.resolution)}</span>
          )}
        </div>
        <div className="caption">
          <b>{job.title || job.code}</b>
          <small>
            {job.code} · {job.labels.length} 个版本
          </small>
          <span className="edition-labels">
            {names.map((name) => (
              <span key={name}>{name}</span>
            ))}
          </span>
        </div>
      </button>
      <button
        className="block-movie"
        aria-label={"屏蔽 " + job.code}
        title={"屏蔽 " + job.code}
        onClick={() => block(job)}
      >
        <Ban size={16} />
      </button>
    </div>
  );
}

export function Library({ list, open, block, setup }) {
  const [mode, setMode] = usePreference("layout", ["grid", "list"]);
  const movies = list.data?.items;
  return (
    <div className="library">
      <div className="list-tools">
        <Filters list={list} />
        <div
          className="view-switch segmented"
          role="group"
          aria-label="媒体库视图"
        >
          {[
            ["grid", "海报视图", LayoutGrid],
            ["list", "列表视图", List],
          ].map(([key, label, Icon]) => (
            <button
              key={key}
              type="button"
              aria-pressed={mode === key}
              aria-label={label}
              title={label}
              onClick={() => setMode(key)}
            >
              <Icon size={17} />
            </button>
          ))}
        </div>
      </div>
      {list.data && <Pagination list={list} />}
      {movies?.length ? (
        <div className="gridbox" data-view={mode}>
          {movies.map((job) => (
            <MovieCard key={job.id} job={job} open={open} block={block} />
          ))}
        </div>
      ) : (
        <ListState
          list={list}
          filteredTitle="没有符合条件的影片"
          missingTitle="没有匹配的影片"
          emptyTitle="媒体库暂无影片"
          action="设置自动订阅"
          onClick={setup}
        />
      )}
      {list.data && <ListEnd list={list} />}
    </div>
  );
}
