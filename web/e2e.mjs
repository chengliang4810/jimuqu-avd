import { chromium } from "playwright";
import { spawn, execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, mkdirSync, cpSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve, join, delimiter } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { createServer } from "node:http";
import { randomUUID } from "node:crypto";
import assert from "node:assert/strict";
const cwd = mkdtempSync(join(tmpdir(), "avd-")),
  password = randomUUID(),
  url = "http://127.0.0.1:19861",
  win = process.platform === "win32";
const bundle = process.env.AVD_BUNDLE;
const bin = resolve(
  bundle
    ? join(bundle, "avd.exe")
    : "../target/debug/avd" + (win ? ".exe" : ""),
);
cpSync(bundle ? join(bundle, "web/dist") : "dist", join(cwd, "web/dist"), {
  recursive: true,
});
const root = join(cwd, "library/videos");
const selected = join(cwd, "影视资料 空间", "资料".repeat(32));
mkdirSync(selected, { recursive: true });
function startServer(pass) {
  return spawn(bin, ["--bind", "127.0.0.1:19861"], {
    cwd,
    env: {
      ...process.env,
      AVD_PASSWORD: pass,
      TRIM_DATA_SHARE_PATHS: join(cwd, "library"),
      TRIM_DATA_ACCESSIBLE_PATHS: [selected, join(cwd, "未挂载")].join(
        delimiter,
      ),
    },
    stdio: "inherit",
  });
}
let server = startServer(password);
async function ready() {
  for (let i = 0; i < 100; i++) {
    if (server.exitCode !== null) throw Error("AVD 启动失败");
    if ((await fetch(url).catch(() => null))?.ok) return;
    await new Promise((r) => setTimeout(r, 75));
  }
  throw Error("AVD 启动超时");
}
async function restart(pass) {
  const closed = new Promise((resolve) => server.once("exit", resolve));
  server.kill();
  await closed;
  server = startServer(pass);
  await ready();
}
const options = { channel: win ? "chrome" : undefined };
async function checkLogin() {
  const profile = join(cwd, "browser");
  const open = () =>
    chromium.launchPersistentContext(profile, {
      ...options,
      viewport: { width: 390, height: 844 },
    });
  let context = await open();
  async function visit() {
    const page = context.pages()[0] || (await context.newPage());
    page.setDefaultTimeout(6500);
    await page.goto(url);
    return page;
  }
  const signedIn = (page) => page.getByRole("button", { name: "退出登录" });
  const login = async (page, remember) => {
    const toggle = page.getByRole("checkbox", {
      name: "在此设备上保持登录 30 天",
    });
    assert.equal(await toggle.isChecked(), true);
    if (!remember) await toggle.uncheck();
    await page.locator("input[name=pass]").fill(password);
    await page.getByRole("button", { name: "进入", exact: true }).click();
    await signedIn(page).waitFor();
  };
  try {
    let page = await visit();
    await page.getByRole("checkbox").waitFor();
    await page.screenshot({ path: join(tmpdir(), "avd-sign-in.png") });
    await login(page, true);
    const [cookie] = (await context.cookies(url)).filter(
      (c) => c.name === "avd",
    );
    assert(cookie.httpOnly && cookie.sameSite === "Strict");
    assert(Math.abs(cookie.expires - Date.now() / 1000 - 30 * 86400) < 60);
    assert(!(await page.evaluate(() => document.cookie)).includes("avd="));
    await context.close();
    await restart(password);
    context = await open();
    page = await visit();
    await signedIn(page).waitFor();
    await signedIn(page).click();
    await page.locator("input[name=pass]").waitFor();
    assert.equal((await page.request.get(url + "/api/state")).status(), 401);
    assert.equal(
      (await context.cookies(url)).filter((c) => c.name === "avd").length,
      0,
    );
    const sessions = new DatabaseSync(join(cwd, "library/avd.db"));
    assert.equal(
      sessions.prepare("select count(*) as n from sessions").get().n,
      0,
    );
    await login(page, false);
    assert.equal(
      (await context.cookies(url)).find((c) => c.name === "avd").expires,
      -1,
    );
    await context.close();
    context = await open();
    page = await visit();
    await page.locator("input[name=pass]").waitFor();
    await login(page, true);
    sessions.exec("update sessions set expires=0");
    await page.reload();
    await page.locator("input[name=pass]").waitFor();
    await login(page, true);
    sessions.close();
    await restart(randomUUID());
    await page.reload();
    await page.locator("input[name=pass]").waitFor();
    await restart(password);
    console.log("LOGIN E2E PASS");
  } finally {
    await context.close();
  }
}
let browser;
const probes = [];
async function testNode(name) {
  // 仅记录本机测试代理收到的连接，不转发到真实站点。
  const proxy = createServer();
  const requests = [];
  proxy.on("connect", (req, socket) => {
    requests.push(req.url);
    socket.end("HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
  });
  await new Promise((resolve) => proxy.listen(0, "127.0.0.1", resolve));
  probes.push(proxy);
  return {
    name,
    type: "http",
    server: "127.0.0.1",
    port: proxy.address().port,
    requests,
  };
}
try {
  await ready();
  await checkLogin();
  browser = await chromium.launch(options);
  const p = await browser.newPage({ viewport: { width: 1366, height: 768 } });
  p.setDefaultTimeout(6000);
  p.on("pageerror", (e) => console.error(e));
  await p.goto(url);
  assert.equal(
    (await p.request.get(url + "/media/TEST-01/TEST-01.mp4")).status(),
    401,
  );
  assert.equal(
    (
      await p.request.post(url + "/login", {
        data: JSON.stringify("invalid"),
        headers: { "content-type": "application/json" },
      })
    ).status(),
    401,
  );
  await p.locator("input[name=pass]").fill(password);
  const click = (name) => (
    console.log(name),
    p.getByRole("button", { name, exact: true }).first().click()
  );
  async function checkLayout(name) {
    for (const width of [
      320, 390, 768, 900, 901, 1024, 1440, 1920, 2560, 1366,
    ]) {
      await p.setViewportSize({ width, height: 768 });
      const bounds = await p.evaluate(() => {
        const rect = (selector) =>
          document.querySelector(selector).getBoundingClientRect();
        const sidebar = rect("aside");
        const logo = rect("aside strong");
        const signOut = rect("aside .sign-out");
        const start = sidebar.bottom <= rect("main").top ? 0 : sidebar.right;
        const end = document.documentElement.clientWidth;
        const header = rect("header");
        const body = rect("main > :nth-child(2)");
        return {
          overflow: document.documentElement.scrollWidth - end,
          signOutPlaced:
            sidebar.bottom <= rect("main").top
              ? signOut.left >= logo.right && signOut.top < logo.bottom
              : signOut.top >= rect("nav").bottom,
          center: header.left - start - (end - header.right),
          bodyCenter: body.left + body.right - header.left - header.right,
          inset: body.left - header.left,
        };
      });
      const report = JSON.stringify({ name, width, ...bounds });
      assert(bounds.overflow <= 0, report);
      assert(bounds.signOutPlaced, report);
      assert(Math.abs(bounds.center) < 1, report);
      assert(Math.abs(bounds.bodyCenter) < 1, report);
      if (name !== "library") assert(Math.abs(bounds.inset) < 1, report);
      if ([320, 390, 1366, 1920].includes(width))
        await p.screenshot({
          path: join(tmpdir(), "avd-" + name + "-" + width + ".png"),
          fullPage: true,
        });
    }
  }
  await click("进入");
  await click("运行日志");
  await p.getByText("暂无运行记录").waitFor();
  await click("下载设置");
  assert.equal(
    await p.getByRole("combobox", { name: "版本保留策略" }).inputValue(),
    "preferred",
  );
  const folder = p.getByRole("combobox", { name: "影片存储目录" });
  await folder.waitFor();
  assert.equal(await folder.inputValue(), "");
  assert.equal(
    await folder.locator("option:checked").textContent(),
    "应用文件 / avd / videos（默认）",
  );
  await p.getByText(root, { exact: true }).waitFor();
  await click("刷新目录");
  await folder.selectOption(selected);
  await p.getByText(/保存设置后生效/).waitFor();
  await p.locator("input[type=number]").first().fill("4");
  await click("保存设置");
  await p.getByText("设置已保存").waitFor();
  await p.reload();
  await click("下载设置");
  assert.equal(await p.locator("input[type=number]").first().inputValue(), "4");
  await folder.waitFor();
  assert.equal(await folder.inputValue(), selected);
  await checkLayout("settings");
  const cfg = (await (await p.request.get(url + "/api/state")).json()).config;
  for (const directory of [cwd, selected + "/..", join(cwd, "未挂载")]) {
    const rejected = await p.request.post(url + "/api/save", {
      data: { ...cfg, directory },
    });
    assert.equal(rejected.status(), 400);
  }
  assert.equal(
    (await (await p.request.get(url + "/api/state")).json()).config.directory,
    selected,
  );
  await folder.selectOption("");
  const reset = p.waitForResponse((r) => r.url().endsWith("/save"));
  await click("保存设置");
  assert.equal((await reset).status(), 200);
  assert.equal(
    (await (await p.request.get(url + "/api/state")).json()).config.directory,
    null,
  );
  await click("网络代理");
  await click("内置代理");
  await p.getByText(/可先测试所选设置/).waitFor();
  assert.equal(await p.locator("footer button:disabled").count(), 1);
  await p
    .locator("textarea")
    .fill(
      "proxies: [{name: Local, type: http, server: 127.0.0.1, port: 7890}]",
    );
  const saved = p.waitForResponse((r) => r.url().endsWith("/save"));
  await click("保存设置");
  const res = await saved;
  assert.equal(res.status(), 200);
  await p
    .locator("option", { hasText: "Local" })
    .waitFor({ state: "attached" });
  await p
    .getByText("当前使用内置代理 · 自动测速选择。测试仅检查网络和两个分类页。")
    .waitFor();
  const input = p.locator("#subscription");
  assert.equal(await input.inputValue(), "");
  await input.fill("proxies: []");
  await click("保存设置");
  await p.getByRole("alert").filter({ hasText: "订阅没有可用节点" }).waitFor();
  const current = async () => (await p.request.get(url + "/api/state")).json();
  assert.deepEqual((await current()).nodes, ["Local"]);
  assert.equal(await p.locator("select").isDisabled(), true);
  const primary = await testNode("Next");
  const alternate = await testNode("Alternate");
  await input.fill(
    JSON.stringify({
      proxies: [primary, alternate].map(({ requests, ...node }) => node),
    }),
  );
  let loads = 0;
  p.on("request", (request) => {
    if (request.url().endsWith("/api/subscription")) loads++;
  });
  await click("加载节点");
  await p.locator("option", { hasText: "Next" }).waitFor({ state: "attached" });
  await p.getByText("已加载 2 个节点").waitFor();
  assert.deepEqual((await current()).nodes, ["Local"]);
  await checkLayout("proxy");
  await p.locator("select").selectOption("Next");
  const beforeTest = await current();
  await click("测试连接");
  await p
    .getByText("测试结果 · 内置代理 · Next（未保存）")
    .waitFor({ timeout: 25000 });
  assert.equal(await p.locator(".connection-check").count(), 3);
  assert(primary.requests.length >= 3);
  assert.equal(alternate.requests.length, 0);
  assert.deepEqual((await current()).config, beforeTest.config);
  assert.deepEqual((await current()).nodes, ["Local"]);
  assert.equal((await current()).revision, beforeTest.revision);
  await click("站点订阅");
  const onlySites = p.waitForResponse((r) => r.url().endsWith("/save"));
  await click("保存设置");
  assert.equal((await onlySites).status(), 200);
  assert.deepEqual((await current()).nodes, ["Local"]);
  await click("网络代理");
  assert.equal(await p.locator("select").inputValue(), "Next");
  const applyNext = p.waitForResponse((r) => r.url().endsWith("/save"));
  await click("保存设置");
  assert.equal((await applyNext).status(), 200);
  await p.getByText(/当前使用内置代理 · Next。测试仅检查/).waitFor();
  const savedProxy = await current();
  assert.equal(loads, 1);
  assert.equal(savedProxy.config.node, "Next");
  assert.equal(savedProxy.config.subscription, "••••••");
  assert.deepEqual(savedProxy.nodes, ["Next", "Alternate"]);
  assert.equal(await input.inputValue(), "");
  const previousCount = primary.requests.length;
  await p.locator("select").selectOption("Alternate");
  await click("测试连接");
  await p
    .getByText("测试结果 · 内置代理 · Alternate（未保存）")
    .waitFor({ timeout: 25000 });
  assert(alternate.requests.length >= 3);
  assert.equal(primary.requests.length, previousCount);
  assert.deepEqual((await current()).config, savedProxy.config);
  assert.equal(loads, 1);
  await p.locator("select").selectOption("Next");
  await p.locator(".connection-check").first().waitFor({ state: "detached" });
  const invalidNode = await p.request.post(url + "/api/save", {
    data: { ...savedProxy.config, node: "Local" },
  });
  assert.equal(invalidNode.status(), 400);
  assert.deepEqual((await current()).config, savedProxy.config);
  await input.fill(
    "proxies: [{name: Replacement, type: http, server: 127.0.0.1, port: 7890}]",
  );
  assert.equal(await p.locator("select").inputValue(), "");
  await click("保存设置");
  await p.getByText("设置已保存").waitFor();
  assert.deepEqual((await current()).nodes, ["Replacement"]);
  assert.equal(loads, 2);
  await click("加载节点");
  await p.getByText(/可先测试所选设置/).waitFor();
  const anotherPreview = await p.request.post(url + "/api/subscription", {
    data: JSON.stringify(
      "proxies: [{name: Other, type: http, server: 127.0.0.1, port: 7890}]",
    ),
    headers: { "content-type": "application/json" },
  });
  assert.equal(anotherPreview.status(), 200);
  await click("测试连接");
  await p.getByRole("alert").filter({ hasText: "请重新加载节点" }).waitFor();
  assert.deepEqual((await current()).nodes, ["Replacement"]);
  await click("保存设置");
  await p.getByRole("alert").filter({ hasText: "请重新加载节点" }).waitFor();
  assert.deepEqual((await current()).nodes, ["Replacement"]);
  await click("加载节点");
  await click("保存设置");
  await p.getByText("设置已保存").waitFor();
  assert.deepEqual((await current()).nodes, ["Replacement"]);
  await click("外部代理");
  await p.locator("input").fill("http://127.0.0.1:1");
  await click("保存设置");
  await p.getByText("当前使用外部代理。测试仅检查网络和两个分类页。").waitFor();
  await click("测试连接");
  await p.waitForFunction(
    () => document.querySelectorAll(".connection-check em").length === 3,
    undefined,
    { timeout: 50_000 },
  );
  assert.equal(await p.getByText("连接失败，请检查代理地址和网络").count(), 3);
  await p.locator("input").fill("http://127.0.0.1:7890");
  assert.equal(await p.locator(".connection-check").count(), 0);
  assert.equal(await p.locator("footer button:disabled").count(), 0);
  await click("保存设置");
  await p.getByText("当前使用外部代理。测试仅检查网络和两个分类页。").waitFor();
  await click("站点订阅");
  const siteSwitch = (name) => p.getByRole("switch", { name, exact: true });
  const siteSelect = (name) => p.getByRole("combobox", { name });
  const siteNumber = (name) => p.getByRole("spinbutton", { name });
  const scan = p.getByRole("button", { name: "立即扫描" });
  await siteSwitch("订阅 Jable").waitFor();
  assert.equal(await siteSwitch("订阅 GetAV").isChecked(), false);
  assert.equal(await siteSwitch("AI 去码").isChecked(), true);
  assert.equal(await siteSelect("发行年份").inputValue(), "");
  assert.equal(await siteNumber("每站每轮页数").inputValue(), "2");
  await siteSwitch("订阅 GetAV").click();
  await click("无码");
  assert.equal(await siteSwitch("AI 去码").isChecked(), false);
  await siteSwitch("AI 去码").click();
  await p.getByText(/同时筛选无码和 AI 去码可能没有结果/).waitFor();
  await siteSwitch("AI 去码").click();
  await siteSwitch("单人作品").click();
  await siteSwitch("4K").click();
  await siteSwitch("中文字幕").click();
  assert.equal(
    await p
      .getByRole("button", { name: "精校字幕" })
      .getAttribute("aria-pressed"),
    "true",
  );
  await click("全部字幕");
  await siteSelect("发行年份").selectOption("2026");
  await siteSelect("热门榜单").selectOption("weekly");
  await siteSelect("时长").selectOption("veryLong");
  await siteNumber("每站每轮页数").fill("4");
  await siteNumber("截止页码").fill("15");
  assert(await scan.isDisabled());
  await p.locator("output").waitFor({ state: "detached" });
  await checkLayout("sites-filtered");
  // 保持站点关闭，在隔离的数据库中检查筛选保存，不给真实站点添加下载。
  await siteSwitch("订阅 GetAV").click();
  const savedSites = p.waitForResponse((r) => r.url().endsWith("/save"));
  await click("保存设置");
  assert.equal((await savedSites).status(), 200);
  const { config: withFilters } = await current();
  assert.deepEqual(withFilters.getav_filters, {
    censorship: "uncensored",
    ai: false,
    solo: true,
    uhd: true,
    subtitles: "all",
    sort: "weekly",
    year: 2026,
    duration: "veryLong",
  });
  assert.deepEqual(withFilters.paging, { per_scan: 4, limit: 15 });
  await p.reload();
  await click("站点订阅");
  assert.equal(await siteSelect("发行年份").inputValue(), "2026");
  assert.equal(await siteSwitch("中文字幕").isChecked(), true);
  assert.equal(await siteNumber("截止页码").inputValue(), "15");
  await click("重置筛选");
  assert.equal(await siteSelect("发行年份").inputValue(), "");
  assert.equal(await siteSwitch("中文字幕").isChecked(), false);
  assert.equal(await p.getByRole("button", { name: "全部字幕" }).count(), 0);
  await click("添加影片");
  const link = p.locator('input[name="link"]');
  await link.fill("https://getav.co/zh/videos/test-01");
  assert.equal(await p.locator("dialog select").inputValue(), "1");
  await link.fill("https://getav.co/zh/videos/test-01?uc=0");
  assert.equal(await p.locator("dialog select").inputValue(), "0");
  await link.fill("https://jable.tv/videos/test-01/");
  assert.equal(await p.locator("dialog select").count(), 0);
  await click("关闭");
  await checkLayout("sites");
  const dir = join(cwd, "library/videos/TEST-01");
  mkdirSync(dir);
  execFileSync("ffmpeg", [
    "-v",
    "error",
    "-f",
    "lavfi",
    "-i",
    "testsrc2=size=320x200:rate=24",
    "-t",
    "4",
    "-c:v",
    "libx264",
    join(dir, "TEST-01.mp4"),
    "-frames:v",
    "2",
    join(dir, "%02d.jpg"),
  ]);
  const db = new DatabaseSync(join(cwd, "library/avd.db"));
  db.exec("PRAGMA busy_timeout=5000");
  const stmt = db.prepare(
    "insert into jobs(id,status,site,url,meta) values(?,'done',?,'',?)",
  );
  for (const [kind, label, site] of [
    ["M", "有码", "Jable"],
    ["U", "无码流出", "GetAV"],
    ["A", "AI 去码", "GetAV"],
  ]) {
    const file = "TEST-01-" + kind + "-C";
    const directory = kind === "U" ? selected : null;
    const folder = join(directory ?? root, file);
    mkdirSync(folder);
    mkdirSync(join(folder, "stills"));
    const stills = ["01.jpg", "02.jpg"].map((name, i) => {
      cpSync(join(dir, name), join(folder, "stills", name));
      return { file: "stills/" + name, thumbnail: i === 1 };
    });
    cpSync(join(dir, "TEST-01.mp4"), join(folder, file + ".mp4"));
    if (kind === "U") cpSync(join(dir, "01.jpg"), join(folder, "private.jpg"));
    stmt.run(
      file,
      site,
      JSON.stringify({
        code: "TEST-01",
        file,
        directory,
        kind,
        sub: "C",
        label: label + " · 中文字幕",
        resolution: "200p",
        bytes: 102400,
        title: "播放检测",
        actors: ["演员甲", "演员乙"],
        genres: ["剧情", "纪录片", label],
        plot: "测试片的独立介绍。",
        date: "2026-01-02",
        studio: "制作商",
        director: "示例导演",
        duration: 4,
        stills,
      }),
    );
  }
  db.close();
  await p.reload();
  await p.getByText("3 个版本").waitFor();
  assert.equal(await p.locator(".gridbox .open-movie").count(), 1);
  await checkLayout("library");
  assert.equal(await p.locator(".edition-labels span").count(), 3);
  await p.locator(".search input").fill("有码");
  let releaseStream;
  const holdStream = new Promise((resolve) => (releaseStream = resolve));
  const mediaPath = "**/TEST-01-M-C.mp4";
  await p.route(mediaPath, async (route) => {
    await holdStream;
    await route.continue();
  });
  await p.getByText("播放检测").click();
  await p.locator('video[aria-busy="true"]').waitFor();
  await p.getByText("正在加载视频…").waitFor();
  assert(p.url().includes("#/watch?code=TEST-01"));
  assert.equal(await p.locator("dialog[open], aside").count(), 0);
  const height = () =>
    p.locator("video").evaluate((v) => v.getBoundingClientRect().height);
  const loadingHeight = await height();
  assert(loadingHeight > 200);
  await p.screenshot({ path: join(tmpdir(), "avd-player-loading.png") });
  releaseStream();
  await p.waitForFunction(
    () => document.querySelector("video").currentTime > 0,
  );
  assert.equal(await height(), loadingHeight);
  assert.equal(await p.getByText("正在加载视频…").count(), 0);
  await p.unroute(mediaPath);
  await click("全屏");
  await p.waitForFunction(() =>
    document.fullscreenElement?.classList.contains("player-frame"),
  );
  await click("退出全屏");
  await p.waitForFunction(() => !document.fullscreenElement);
  assert.equal(await height(), loadingHeight);
  // 内嵌网页可能没有浏览器全屏权限，仍可使用整个应用窗口。
  await p.locator(".player-frame").evaluate((f) => {
    f.requestFullscreen = () => Promise.reject(new Error("unavailable"));
  });
  await click("全屏");
  await p.locator('.player-frame[data-expanded="true"]').waitFor();
  assert.equal(await height(), await p.evaluate(() => innerHeight));
  await p.keyboard.press("Escape");
  await p.locator('.player-frame[data-expanded="false"]').waitFor();
  assert.equal(await height(), loadingHeight);
  assert.equal(
    await p.locator('.versions [aria-pressed="true"] span').first().innerText(),
    "有码 · 中文字幕",
  );
  await click("返回媒体库");
  assert.equal(await p.locator(".search input").inputValue(), "有码");
  await click("清空搜索");
  await p
    .locator('.gridbox img[src*="TEST-01-U-C"]')
    .waitFor({ state: "attached" });
  const failedPath = "**/TEST-01-U-C.mp4";
  await p.route(failedPath, (route) =>
    route.fulfill({ status: 503, body: "" }),
  );
  await p.getByText("播放检测").click();
  await p.getByRole("alert").filter({ hasText: "视频无法播放" }).waitFor();
  assert.equal(await height(), loadingHeight);
  await p.unroute(failedPath);
  await click("重试");
  await p.waitForFunction(
    () => document.querySelector("video").readyState >= 3,
  );
  assert.equal(await height(), loadingHeight);
  assert.equal(
    await p.locator('.versions [aria-pressed="true"] span').first().innerText(),
    "无码流出 · 中文字幕",
  );
  for (const [kind, label] of [
    ["M", "有码"],
    ["U", "无码流出"],
    ["A", "AI 去码"],
  ]) {
    await p.getByText(label + " · 中文字幕", { exact: true }).click();
    await p.waitForFunction(
      (k) =>
        document
          .querySelector("video")
          ?.currentSrc.endsWith("TEST-01-" + k + "-C.mp4") &&
        document.querySelector("video").currentTime > 0,
      kind,
    );
  }
  await p.waitForFunction(
    () => document.querySelector("video")?.currentTime > 0,
  );
  assert.equal(await height(), loadingHeight);
  assert(p.url().includes("id=TEST-01-A-C"));
  await p.reload();
  await p.waitForFunction(() =>
    document.querySelector("video")?.currentSrc.endsWith("TEST-01-A-C.mp4"),
  );
  await p.locator("video").evaluate((v) => v.play());
  await p.locator("video").evaluate((v) => (v.currentTime = 2.5));
  await p.waitForFunction(
    () => document.querySelector("video").currentTime > 2.6,
  );
  assert.equal(
    (
      await p.request.get(url + "/media/TEST-01-U-C/TEST-01-U-C.mp4", {
        headers: { Range: "bytes=0-99" },
      })
    ).status(),
    206,
  );
  assert.equal(
    (await p.request.get(url + "/media/TEST-01/TEST-01.mp4")).status(),
    404,
  );
  assert.equal(
    (await p.request.get(url + "/media/TEST-01-U-C/private.jpg")).status(),
    404,
  );
  assert.equal(
    (
      await p.request.get(
        url + "/media/TEST-01-U-C/stills%2F..%2FTEST-01-U-C.mp4",
      )
    ).status(),
    404,
  );
  await p.getByText("测试片的独立介绍。").waitFor();
  for (const width of [320, 390, 1366]) {
    await p.setViewportSize({ width, height: 768 });
    await p.waitForFunction(
      () =>
        [...document.querySelectorAll(".still-list img")].filter(
          (i) => i.complete && i.naturalWidth > 0,
        ).length === 2,
    );
    assert.equal(
      await p
        .locator(".watch-page")
        .evaluate((d) => d.clientWidth >= d.scrollWidth),
      true,
    );
    await p.locator("video").evaluate((v) => {
      v.pause();
      v.currentTime = 1;
    });
    await p.screenshot({
      path: join(tmpdir(), "avd-player-" + width + ".png"),
      fullPage: true,
    });
    await click("查看第 1 张剧照");
    await click("下一张");
    await p.getByText("2 / 2 · 缩略图").waitFor();
    await p.keyboard.press("ArrowLeft");
    await p.waitForFunction(() =>
      document.querySelector(".viewer img").src.endsWith("/01.jpg"),
    );
    assert.equal(
      await p
        .locator("dialog.viewer")
        .evaluate((d) => d.clientWidth >= d.scrollWidth),
      true,
    );
    await p.keyboard.press("Escape");
    assert.equal(await p.locator("dialog[open]").count(), 0);
    assert.equal(await p.locator("video").evaluate((v) => v.paused), true);
  }
  await click("剧情");
  assert.equal(await p.locator(".search input").inputValue(), "剧情");
  await p.locator(".gridbox .open-movie").first().waitFor();
  assert.equal(await p.locator(".gridbox .open-movie").count(), 1);
  await click("清空搜索");
  await click("下载设置");
  await p
    .getByRole("combobox", { name: "版本保留策略" })
    .selectOption("custom");
  await p.getByRole("button", { name: "上移" }).nth(1).click();
  p.on("dialog", (d) => d.accept());
  const response = p.waitForResponse((r) => r.url().endsWith("/save"));
  await click("保存设置");
  assert.equal((await response).status(), 200);
  await p.reload();
  await p.getByText("1 个版本").waitFor();
  await p.getByText("播放检测").click();
  await p.getByText("有码 · 中文字幕", { exact: true }).waitFor();
  assert.equal(
    existsSync(join(cwd, "library/videos/TEST-01-M-C/TEST-01-M-C.mp4")),
    true,
  );
  assert.equal(
    existsSync(join(selected, "TEST-01-U-C", "TEST-01-U-C.mp4")),
    false,
  );
  assert.equal(existsSync(join(selected, "TEST-01-U-C", "private.jpg")), true);
  assert.equal(existsSync(join(root, "TEST-01/TEST-01.mp4")), true);
  assert.equal(existsSync(join(cwd, "library/videos/TEST-01-A-C")), false);
  await click("返回媒体库");
  const isolated = new DatabaseSync(join(cwd, "library/avd.db"));
  isolated.exec("PRAGMA busy_timeout=5000");
  isolated
    .prepare(
      "insert into jobs(id,status,site,url,meta) values('uncertain','done','GetAV','',?)",
    )
    .run(
      JSON.stringify({
        code: "TEST-01",
        kind: "X",
        sub: "Q",
        file: "TEST-01-X-Q",
        label: "无码（类型待确认）",
        actors: [],
        genres: [],
        title: "类型待确认",
      }),
    );
  isolated.close();
  await click("下载设置");
  await p
    .getByRole("combobox", { name: "版本保留策略" })
    .selectOption("uncensored");
  const again = p.waitForResponse((r) => r.url().endsWith("/save"));
  await click("保存设置");
  assert.equal((await again).status(), 200);
  await p.reload();
  await p.getByText("2 个版本").waitFor();
  await click("网络代理");
  await click("外部代理");
  await p.locator("input").fill("http://127.0.0.1:1");
  const localOnly = p.waitForResponse((r) => r.url().endsWith("/save"));
  await click("保存设置");
  assert.equal((await localOnly).status(), 200);
  const queuedAt = Date.now();
  const original = "https://getav.co/zh/videos/test-234";
  for (const [address, edition] of [
    [original, "AI 去码"],
    [original + "?uc=0", "原版"],
    ["https://jable.tv/videos/test-234/", "有码"],
  ]) {
    await click("添加影片");
    await link.fill(address);
    await click("加入下载队列");
    await p
      .locator(".task-table tbody tr")
      .filter({ hasText: "TEST-234" })
      .filter({ hasText: edition })
      .waitFor();
  }
  await click("添加影片");
  await link.fill(original + "?uc=1");
  await click("加入下载队列");
  await p
    .locator('dialog [role="status"]')
    .filter({ hasText: "任务已存在" })
    .waitFor();
  await click("关闭");
  assert.equal(
    await p
      .locator(".task-table tbody tr")
      .filter({ hasText: "TEST-234" })
      .count(),
    3,
  );
  await checkLayout("tasks");
  await click("运行日志");
  const entries = p.locator(".log-panel li").filter({ hasText: "TEST-234" });
  await entries.first().waitFor({ timeout: 12_000 });
  const displayed = await entries.first().evaluate((row) => ({
    timestamp: row.querySelector("time").dateTime,
    text: row.querySelector("time").textContent,
    message: row.querySelector("span").textContent,
  }));
  const { logs } = await current();
  assert(
    logs.some(
      ({ timestamp, message }) =>
        timestamp === displayed.timestamp && message === displayed.message,
    ),
  );
  const instant = new Date(displayed.timestamp);
  assert(instant.getTime() >= queuedAt && instant.getTime() <= Date.now());
  const pad = (n) => String(n).padStart(2, "0");
  const date = [
    instant.getFullYear(),
    instant.getMonth() + 1,
    instant.getDate(),
  ];
  const clock = [
    instant.getHours(),
    instant.getMinutes(),
    instant.getSeconds(),
  ];
  assert.equal(
    displayed.text,
    date.map(pad).join("-") + " " + clock.map(pad).join(":"),
  );
  await p.reload();
  await click("运行日志");
  const same = entries
    .filter({ hasText: displayed.message })
    .locator(`time[datetime="${displayed.timestamp}"]`)
    .first();
  await same.waitFor();
  assert.equal(await same.textContent(), displayed.text);
  await checkLayout("logs");
  const seed = new DatabaseSync(join(cwd, "library/avd.db"));
  seed.exec("PRAGMA busy_timeout = 5000; BEGIN IMMEDIATE");
  const insert = seed.prepare(
    "insert into jobs(id,status,site,url,meta) values(?,?,'Jable','',?)",
  );
  for (let i = 1; i <= 53; i++) {
    const code = "PAGE-" + String(i).padStart(3, "0");
    insert.run(
      code,
      "done",
      JSON.stringify({
        code,
        title: "分页样片 " + i + (i === 2 ? " 渡口 Alpha%_测试" : ""),
        actors: ["示例演员"],
        genres: ["城市"],
        label: "有码 · 中文字幕",
        plot: "仅在详情中读取",
        file: "TEST-01-M-C",
        bytes: 102400,
      }),
    );
  }
  insert.run(
    "second",
    "done",
    JSON.stringify({
      code: "PAGE-002",
      title: "同番号另一个版本",
      label: "AI 去码",
      actors: [],
      genres: [],
      file: "TEST-01-X-Q",
      bytes: 102400,
    }),
  );
  for (const status of ["paused", "removed"]) {
    insert.run(
      status,
      status,
      JSON.stringify({
        code: status.toUpperCase(),
        title: "途中记录",
        label: "有码",
      }),
    );
  }
  seed.exec("COMMIT");
  seed.close();
  const pageRequest = async (query) =>
    p.request.get(url + "/api/list?" + new URLSearchParams(query));
  const params = { view: "tasks", page: 1, size: 24, q: "分页样片" };
  assert.equal((await pageRequest({ ...params, size: 101 })).status(), 400);
  assert.equal((await pageRequest({ ...params, page: 0 })).status(), 400);
  const tail = await (await pageRequest({ ...params, page: 500 })).json();
  assert.equal(tail.page, 3);
  assert.equal(tail.items.length, 5);
  assert.equal(tail.total, 53);
  assert(!("jobs" in (await current())));
  assert(!("plot" in tail.items[0]));
  await p.reload();
  await click("下载任务");
  const taskSearch = p.getByRole("textbox", { name: "搜索标题或番号" });
  await taskSearch.fill("分页样片");
  await p.getByText("共 53 项").waitFor();
  assert.equal(await p.locator(".task-table tbody tr").count(), 24);
  await p.getByText("PAGE-053", { exact: true }).waitFor();
  await click("下一页");
  await p.getByText("PAGE-029", { exact: true }).waitFor();
  assert.equal(await p.locator(".task-table tbody tr").count(), 24);
  await p.getByRole("spinbutton", { name: "跳转页码" }).fill("3");
  await p.getByRole("spinbutton", { name: "跳转页码" }).press("Enter");
  await p.getByText("PAGE-001", { exact: true }).waitFor();
  assert.equal(await p.locator(".task-table tbody tr").count(), 5);
  assert(await p.getByRole("button", { name: "下一页" }).isDisabled());
  await click("上一页");
  await p.getByText("PAGE-029", { exact: true }).waitFor();
  await p.getByRole("combobox", { name: "每页数量" }).selectOption("12");
  await p.getByText("PAGE-053", { exact: true }).waitFor();
  assert.equal(await p.locator(".task-table tbody tr").count(), 12);
  await checkLayout("paged-tasks");
  await taskSearch.fill("途中记录");
  await p.getByText("共 1 项").waitFor();
  await p.getByText("PAUSED", { exact: true }).waitFor();
  await taskSearch.fill("不存在的标题");
  await p.getByText("没有匹配的任务").waitFor();
  await taskSearch.fill("page-002");
  await p.getByText("共 2 项").waitFor();
  await taskSearch.fill("分页样片");
  await taskSearch.fill("  渡口 alpha%_  ");
  await p.getByText("共 1 项").waitFor();
  await p.getByText("PAGE-002", { exact: true }).waitFor();
  await click("播放");
  await p.locator(".versions button").nth(1).waitFor();
  await p.waitForFunction(
    () => document.querySelector("video")?.currentTime > 0,
  );
  await click("返回下载任务");
  await p.getByText("PAGE-002", { exact: true }).waitFor();
  await click("媒体库");
  const librarySearch = p.locator(".search input");
  assert.equal(await librarySearch.inputValue(), "");
  await librarySearch.fill("分页样片");
  await p.getByText("共 53 项").waitFor();
  assert.equal(await p.locator(".gridbox .open-movie").count(), 24);
  await click("下一页");
  await p.getByText("分页样片 29", { exact: true }).waitFor();
  await click("下一页");
  await p.getByText("2 个版本").waitFor();
  assert.equal(await p.locator(".gridbox .open-movie").count(), 5);
  await click("下载任务");
  assert.equal((await taskSearch.inputValue()).trim(), "渡口 alpha%_");
  await p.getByText("PAGE-002", { exact: true }).waitFor();
  await click("媒体库");
  await p.getByText("2 个版本").waitFor();
  await p.getByText("分页样片 2 渡口 Alpha%_测试").click();
  await p.getByText("仅在详情中读取").waitFor();
  assert.equal(await p.locator(".versions button").count(), 2);
  await p.goBack();
  await p.getByText("2 个版本").waitFor();
  assert.equal(await p.locator(".gridbox .open-movie").count(), 5);
  await click("清空搜索");
  await p.getByText("共 54 项").waitFor();
  await checkLayout("paged-library");
  await click("下载任务");
  await p.getByText("PAGE-002", { exact: true }).waitFor();
  await click("播放");
  await p.locator("video").waitFor();
  await p.reload();
  await p.locator("video").waitFor();
  await click("返回下载任务");
  await p
    .locator('nav button[aria-current="true"]')
    .filter({ hasText: "下载任务" })
    .waitFor();
  const batchDb = new DatabaseSync(join(cwd, "library/avd.db"));
  batchDb.exec("PRAGMA busy_timeout = 5000; BEGIN IMMEDIATE");
  const queue = batchDb.prepare(
    "insert into jobs(id,status,site,url,meta) values(?,'failed','Jable','',?)",
  );
  for (let i = 0; i < 60; i++) {
    const code = "BATCH-" + i;
    queue.run(
      code,
      JSON.stringify({ code, hint: "censored", kind: "M", title: "批量样片" }),
    );
  }
  batchDb.exec("COMMIT");
  batchDb.close();
  await taskSearch.fill("批量样片");
  await p.getByText("BATCH-59", { exact: true }).waitFor();
  const stateFilter = p.getByLabel("任务状态");
  await stateFilter.selectOption("failed");
  await p.getByLabel("任务站点").selectOption("GetAV");
  await p.getByText("没有符合条件的任务").waitFor();
  await p.getByLabel("任务站点").selectOption("Jable");
  await p.getByLabel("任务版本").selectOption("A");
  await p.getByText("没有符合条件的任务").waitFor();
  await p.getByLabel("任务版本").selectOption("M");
  await p.getByText("共 60 项").waitFor();
  await p.getByLabel("选择 BATCH-59", { exact: true }).check();
  await click("批量屏蔽");
  await click("预览影响");
  await click("确认屏蔽");
  await p.getByText("共 59 项").waitFor();
  await click("屏蔽管理");
  await click("解除屏蔽");
  await p.getByText("暂无屏蔽规则").waitFor();
  await click("关闭");
  await p.getByLabel("全选本页").check();
  await click("批量删除");
  await click("预览影响");
  await click("确认删除");
  await p.getByText("共 35 项").waitFor();
  await p.getByLabel("全选本页").check();
  await click("批量重试");
  await p.getByText("已重试 24 个任务，跳过 0 个").waitFor();
  await click("媒体库");
  await p.getByRole("button", { name: "屏蔽 PAGE-053", exact: true }).click();
  await p.getByLabel("屏蔽条件").selectOption("actors");
  await p.getByRole("dialog").getByRole("button", { name: "示例演员" }).click();
  await click("预览影响");
  await p.getByText(/将清理 53 条任务/).waitFor();
  await click("关闭");
  console.log("E2E PASS");
} catch (error) {
  console.error(error);
  throw error;
} finally {
  for (const proxy of probes) proxy.close();
  server.kill();
  await browser?.close();
  await new Promise((r) => setTimeout(r, 300));
  rmSync(cwd, { recursive: true, force: true, maxRetries: 3 });
}
