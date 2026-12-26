import React, { useEffect, useRef, useState } from "react";
import {
  Activity,
  CircleEllipsis,
  Download,
  Eye,
  EyeOff,
  Film,
  Globe,
  LockKeyhole,
  LogOut,
  Monitor,
  Moon,
  Play,
  Radio,
  Settings2,
  Sun,
  X,
} from "lucide-react";
import { Button } from "./button";
import { Card } from "./card";
import { Input } from "./input";

export const tabs = [
  "媒体库",
  "下载任务",
  "站点订阅",
  "网络代理",
  "下载设置",
  "运行日志",
];
const icons = [Film, Download, Radio, Globe, Settings2, Activity];
const themes = [
  ["system", "跟随系统", Monitor],
  ["light", "浅色", Sun],
  ["dark", "深色", Moon],
];

export function usePreference(name, options) {
  const key = "avd." + name;
  const [value, set] = useState(() => {
    try {
      const saved = localStorage.getItem(key);
      if (options.includes(saved)) return saved;
    } catch {}
    return options[0];
  });
  return [
    value,
    (next) => {
      set(next);
      try {
        localStorage.setItem(key, next);
      } catch {}
    },
  ];
}

function Appearance() {
  const [current, choose] = usePreference(
    "appearance",
    themes.map((t) => t[0]),
  );
  return (
    <div className="appearance segmented" role="group" aria-label="外观">
      {themes.map(([key, name, Icon]) => (
        <button
          type="button"
          key={key}
          title={name}
          aria-label={name}
          aria-pressed={key === current}
          onClick={() => {
            document.documentElement.dataset.theme = key;
            choose(key);
          }}
        >
          <Icon size={16} />
        </button>
      ))}
    </div>
  );
}

function Logo() {
  return (
    <strong className="brand">
      <i>
        <Play size={18} fill="currentColor" />
      </i>
      AVD
    </strong>
  );
}

export function Sidebar({ tab, go, dirty, busy, logout, progress }) {
  const more = useRef(null);
  const transfers = Object.values(progress);
  const rate =
    transfers.reduce((sum, p) => sum + (p.bytes_per_second || 0), 0) / 1e6;
  useEffect(() => {
    const wide = matchMedia("(min-width: 901px)");
    function resize() {
      if (wide.matches) more.current?.close();
    }
    wide.addEventListener("change", resize);
    return () => wide.removeEventListener("change", resize);
  }, []);
  function item(i) {
    const Icon = icons[i];
    return (
      <button
        type="button"
        key={i}
        aria-current={tab === i}
        aria-label={tabs[i]}
        onClick={() => {
          more.current.close();
          go(i);
          window.scrollTo(0, 0);
        }}
      >
        <Icon size={19} />
        {tabs[i]}
        {i === 1 && transfers.length > 0 && (
          <span className="nav-count">{transfers.length}</span>
        )}
        {dirty[i] && <span className="dirty-dot" title="有未保存的更改" />}
      </button>
    );
  }
  return (
    <aside>
      <Logo />
      <nav aria-label="主导航">
        <div className="nav-group">{[0, 1, 2].map(item)}</div>
        <div className="nav-group secondary-nav">{[3, 4, 5].map(item)}</div>
        <button
          type="button"
          className="mobile-more"
          aria-haspopup="dialog"
          aria-current={tab > 2}
          aria-label="更多"
          onClick={() => more.current.showModal()}
        >
          <CircleEllipsis size={19} />
          更多
          {(dirty[3] || dirty[4]) && <span className="dirty-dot" />}
        </button>
      </nav>
      <div className="sidebar-bottom">
        {transfers.length > 0 && (
          <button
            className="nav-speed"
            onClick={() => {
              go(1);
              window.scrollTo(0, 0);
            }}
            title="查看下载任务"
          >
            <Download size={16} />
            <span>
              {rate > 0 && rate < 0.005 ? "<0.01" : rate.toFixed(2)} MB/s
            </span>
          </button>
        )}
        <Appearance />
        <Button
          type="button"
          variant="ghost"
          className="sign-out"
          disabled={busy}
          aria-label="退出登录"
          title="退出登录"
          onClick={logout}
        >
          <LogOut />
          <span>退出登录</span>
        </Button>
      </div>
      <dialog
        className="more-sheet"
        aria-label="更多"
        ref={more}
        onClick={(e) => {
          if (e.target === more.current) more.current.close();
        }}
      >
        <div className="dialog-heading">
          <h2>更多</h2>
          <Button
            variant="ghost"
            size="icon"
            aria-label="关闭"
            onClick={() => more.current.close()}
          >
            <X />
          </Button>
        </div>
        <div className="nav-group">{[3, 4, 5].map(item)}</div>
      </dialog>
    </aside>
  );
}

export function Login({ busy, submit, notice }) {
  const [show, setShow] = useState(false);
  return (
    <section className="login">
      <Card>
        <Logo />
        <h1>访问影音库</h1>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            const fields = e.currentTarget.elements;
            submit({
              password: fields.pass.value,
              remember: fields.remember.checked,
            });
          }}
        >
          <label htmlFor="password">访问密码</label>
          <div className="password-field">
            <Input
              name="pass"
              id="password"
              autoComplete="current-password"
              required
              minLength={6}
              type={show ? "text" : "password"}
              placeholder="输入启动时设置的密码"
            />
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={show ? "隐藏密码" : "显示密码"}
              onClick={() => setShow(!show)}
            >
              {show ? <EyeOff /> : <Eye />}
            </Button>
          </div>
          <label className="remember-login">
            <input type="checkbox" name="remember" defaultChecked />
            在此设备上保持登录 30 天
          </label>
          {notice && (
            <p role="alert" className="network-error">
              {notice}
            </p>
          )}
          <Button disabled={busy}>
            <LockKeyhole />
            {busy ? "正在验证…" : "进入"}
          </Button>
        </form>
      </Card>
    </section>
  );
}
