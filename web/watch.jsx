import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowLeft, RefreshCw } from "lucide-react";
import { Button } from "./button";
import { Movie, PlayerStatus } from "./movie";

const prefix = "#/watch?";

export function useWatch(tab) {
  const [hash, setHash] = useState(location.hash);
  const previousTop = useRef(null);
  const previousId = useRef(null);
  const params = new URLSearchParams(
    hash.startsWith(prefix) ? hash.slice(prefix.length) : "",
  );
  const code = params.get("code");
  const id = params.get("id");

  useEffect(() => {
    const sync = () => setHash(location.hash);
    window.addEventListener("popstate", sync);
    window.addEventListener("hashchange", sync);
    return () => {
      window.removeEventListener("popstate", sync);
      window.removeEventListener("hashchange", sync);
    };
  }, []);

  useLayoutEffect(() => {
    if (code) window.scrollTo(0, 0);
    else if (previousTop.current !== null) {
      window.scrollTo(0, previousTop.current);
      previousTop.current = null;
      if (previousId.current) {
        const source = Array.from(
          document.querySelectorAll("[data-return-id]"),
        ).find((el) => el.dataset.returnId === previousId.current);
        source?.focus({ preventScroll: true });
        previousId.current = null;
      }
    }
  }, [code]);

  function open(job) {
    const link =
      prefix +
      new URLSearchParams({ code: job.code ?? job.meta.code, id: job.id });
    if (code) {
      history.replaceState(history.state, "", link);
    } else {
      previousTop.current = window.scrollY;
      previousId.current = job.id;
      history.pushState({ avdFrom: tab }, "", link);
    }
    setHash(link);
  }

  function leave(searching = false) {
    if (!searching && history.state?.avdFrom != null) {
      history.back();
      return;
    }
    previousTop.current = 0;
    previousId.current = null;
    history.replaceState(null, "", location.pathname + location.search);
    setHash("");
  }
  return { code, id, open, leave };
}

export function WatchPage({ block, watch, fromTasks, post, filter, notify }) {
  const { code, id } = watch;
  const [versions, setVersions] = useState([]);
  const [error, setError] = useState("");
  const [attempt, retry] = useState(0);
  const [updating, setUpdating] = useState(false);
  const current = versions.find((j) => j.id === id) ?? versions[0];

  useEffect(() => {
    let active = true;
    post("movie", code)
      .then((r) => r.json())
      .then((jobs) => {
        if (active) setVersions(jobs);
      })
      .catch((e) => {
        if (active) setError(e.message);
      });
    return () => {
      active = false;
    };
  }, [code, attempt, post]);

  async function reload() {
    setUpdating(true);
    try {
      const { artwork } = await (await post("refresh", current.id)).json();
      setVersions(await (await post("movie", code)).json());
      notify(
        artwork
          ? "影片资料、NFO、封面和背景图已更新"
          : "影片资料和 NFO 已更新，未获取到可用封面，原图未改动",
      );
    } catch (e) {
      notify(e.message);
    } finally {
      setUpdating(false);
    }
  }

  return (
    <main className="watch-page">
      <header className="movie-bar">
        <Button variant="ghost" size="sm" onClick={() => watch.leave()}>
          <ArrowLeft />
          {fromTasks ? "返回下载任务" : "返回媒体库"}
        </Button>
        <h1>{code}</h1>
        <div className="watch-tools">
          <Button
            size="sm"
            variant="outline"
            disabled={!current || updating}
            onClick={() => block(current)}
          >
            屏蔽
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={reload}
            disabled={!current || updating}
          >
            <RefreshCw className={updating ? "animate-spin" : ""} />
            {updating ? "刷新中" : "刷新资料"}
          </Button>
        </div>
      </header>
      {current ? (
        <Movie
          key={current.meta.file}
          current={current}
          versions={versions}
          play={watch.open}
          filter={(tag) => {
            watch.leave(true);
            filter(tag);
          }}
        />
      ) : (
        <div className="player-frame">
          <PlayerStatus
            error={error}
            retry={() => {
              setError("");
              retry((n) => n + 1);
            }}
          />
        </div>
      )}
    </main>
  );
}
