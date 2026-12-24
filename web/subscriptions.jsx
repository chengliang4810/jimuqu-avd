import React from "react";
import { Button } from "./button";
import { Input } from "./input";
import { Switch } from "./switch";

const thisYear = new Date().getFullYear();
const years = Array.from({ length: thisYear - 2018 }, (_, i) => thisYear - i);

export function subscriptionsChanged(c, saved) {
  return (
    c.getav !== saved.getav ||
    c.jable !== saved.jable ||
    c.minutes !== saved.minutes ||
    c.paging.per_scan !== saved.paging.per_scan ||
    c.paging.limit !== saved.paging.limit ||
    Object.keys(c.getav_filters).some(
      (key) => c.getav_filters[key] !== saved.getav_filters[key],
    )
  );
}

function Choices({ label, options, value, onChange }) {
  return (
    <div className="site-choice" role="group" aria-label={label}>
      {Object.entries(options).map(([key, name]) => (
        <Button
          key={key}
          type="button"
          variant={key === value ? "default" : "outline"}
          aria-pressed={key === value}
          onClick={() => onChange(key)}
        >
          {name}
        </Button>
      ))}
    </div>
  );
}

function Toggle({ children, checked, onChange }) {
  return (
    <label>
      {children}
      <Switch checked={checked} onCheckedChange={onChange} />
    </label>
  );
}

function GetAvFilters({ filters: f, onChange }) {
  const change = (key) => (value) => onChange({ ...f, [key]: value });
  return (
    <>
      <Choices
        label="影片分类"
        value={f.censorship}
        onChange={(censorship) =>
          onChange({
            ...f,
            censorship,
            ai: censorship === "uncensored" ? false : f.ai,
          })
        }
        options={{ all: "全部", censored: "有码", uncensored: "无码" }}
      />
      <div className="site-selects">
        <label>
          热门榜单
          <select
            value={f.sort}
            onChange={(e) => change("sort")(e.target.value)}
          >
            <option value="daily">今日人气</option>
            <option value="weekly">本周人气</option>
            <option value="monthly">本月人气</option>
            <option value="total">总人气</option>
          </select>
        </label>
        <label>
          发行年份
          <select
            value={f.year ?? ""}
            onChange={(e) => change("year")(Number(e.target.value) || null)}
          >
            <option value="">全部年份</option>
            {years.map((y) => (
              <option key={y} value={y}>
                {y}
              </option>
            ))}
          </select>
        </label>
        <label>
          时长
          <select
            value={f.duration}
            onChange={(e) => change("duration")(e.target.value)}
          >
            <option value="all">全部时长</option>
            <option value="short">60 分钟以内</option>
            <option value="medium">60–120 分钟</option>
            <option value="long">120–240 分钟</option>
            <option value="veryLong">240 分钟以上</option>
          </select>
        </label>
      </div>
      <div className="site-toggles">
        <Toggle checked={f.solo} onChange={change("solo")}>
          单人作品
        </Toggle>
        <Toggle checked={f.ai} onChange={change("ai")}>
          AI 去码
        </Toggle>
        <Toggle
          checked={f.subtitles !== "off"}
          onChange={(on) => change("subtitles")(on ? "exact" : "off")}
        >
          中文字幕
        </Toggle>
        <Toggle checked={f.uhd} onChange={change("uhd")}>
          4K
        </Toggle>
      </div>
      {f.subtitles !== "off" && (
        <div className="site-subtitles">
          <span>字幕精度</span>
          <Choices
            label="字幕精度"
            options={{ exact: "精校字幕", all: "全部字幕" }}
            value={f.subtitles}
            onChange={change("subtitles")}
          />
        </div>
      )}
      <p aria-live="polite">
        {f.censorship === "uncensored"
          ? f.ai
            ? "同时筛选无码和 AI 去码可能没有结果。只订阅原生无码时，请关闭 AI 去码。"
            : "已选择原生无码。切换到此分类会默认关闭 AI 去码。"
          : "分类按原片区分。开启 AI 去码会筛选并下载去码版，关闭后下载原版。"}
      </p>
      <Button
        type="button"
        variant="outline"
        onClick={() =>
          onChange({
            censorship: "all",
            solo: false,
            ai: false,
            subtitles: "off",
            uhd: false,
            year: null,
            duration: "all",
            sort: "daily",
          })
        }
      >
        重置筛选
      </Button>
    </>
  );
}

export function SiteSettings({ config: c, set, next, changed, busy }) {
  const { per_scan, limit } = c.paging;
  function number(label, key, value, min, max) {
    return (
      <label>
        {label}
        <Input
          type="number"
          required
          min={min}
          max={max}
          value={value ?? ""}
          onChange={(e) => {
            const n = e.target.value === "" ? null : Number(e.target.value);
            set(
              key === "minutes"
                ? { ...c, minutes: n }
                : { ...c, paging: { ...c.paging, [key]: n } },
            );
          }}
        />
      </label>
    );
  }
  function heading(key, name) {
    return (
      <div className="site-heading">
        <h2>
          <label htmlFor={"feed-" + key}>{name}</label>
        </h2>
        <Switch
          id={"feed-" + key}
          aria-label={"订阅 " + name}
          checked={c[key]}
          onCheckedChange={(on) => set({ ...c, [key]: on })}
        />
      </div>
    );
  }
  const firstOnly = per_scan === 1 || limit === 1;
  return (
    <fieldset className="settings-columns site-settings" disabled={busy}>
      <section>
        {heading("getav", "GetAV")}
        <GetAvFilters
          filters={c.getav_filters}
          onChange={(filters) => set({ ...c, getav_filters: filters })}
        />
      </section>
      <section>
        {heading("jable", "Jable")}
        <p>订阅有码影片的中文字幕分类。</p>
        <h2 className="site-schedule">自动扫描</h2>
        {number("扫描间隔（分钟）", "minutes", c.minutes, 1, 1440)}
        {number("每站每轮页数", "per_scan", per_scan, 1, 20)}
        {number("截止页码（0 不限）", "limit", limit, 0, 100000)}
        <p>
          {firstOnly
            ? "当前只扫描第一页。"
            : "每轮先检查第一页，再从上次进度继续。到达末页或截止页后，下一轮从头开始。"}
          已有任务会自动跳过。
        </p>
        {!(c.getav || c.jable) ? (
          <p>开启站点并保存后，符合条件的影片会自动加入下载队列。</p>
        ) : changed ? (
          <p>保存后将自动扫描。更改 GetAV 筛选会重置该站的翻页进度。</p>
        ) : (
          !firstOnly && (
            <p className="site-progress">
              {c.getav && <span>GetAV 续扫第 {next.getav} 页</span>}
              {c.jable && <span>Jable 续扫第 {next.jable} 页</span>}
            </p>
          )
        )}
      </section>
    </fieldset>
  );
}
