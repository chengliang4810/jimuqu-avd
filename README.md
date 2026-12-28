# AVD

主分支使用 Rust 和 React。打开 AVD 网页后，使用启动时设置的访问密码登录。

## 网页操作

- 在媒体库切换海报或列表，按站点、版本和添加顺序查找影片。同一番号的多个版本合并展示，筛选后优先打开匹配的版本。播放页可以切换到其他版本。
- 在下载任务里按状态、站点和版本组合筛选，或选择「下载优先」把下载中和等待中的任务排在前面。状态菜单的数量包含搜索词、站点和版本匹配的所有页。
- 勾选任务后可以跨页继续选，按住 `Shift` 点击复选框可在本页连续选择。切换页面栏目、搜索或更改过滤条件会清空选择。
- 普通删除会清理选中任务的成片、NFO、图片和分片，允许以后重新下载。屏蔽按规则匹配整个媒体库和队列，并阻止再次下载。两种操作都请先核对「预览影响」。解除屏蔽不会恢复已删除的文件。
- 手机底部「更多」可以打开网络代理、下载设置和运行日志。切换栏目时保留未保存的草稿，保存和撤销只作用于当前设置页。刷新网页会丢弃草稿。
- 在媒体库、下载任务和运行日志按 `/`、`Ctrl + K` 或 `⌘ + K` 进入搜索，按 `Esc` 清空搜索。暂停更新日志只冻结当前显示的记录，下载和订阅继续运行。

默认外观跟随系统，也能手动选择浅色或深色。当前浏览器会记住外观和媒体库视图。

## 下载重试

- 「等待重试」表示仍会自动下载。上次错误、缓存大小和剩余重试次数会显示在任务列表。时间到了还需等待下载空位，重启服务保留倒计时。
- 单个分片默认重试 2 次。任务默认再试 4 次，依次等待 1、5、15、30 分钟，更多次数按 30 分钟间隔。在下载设置里可分别调整。访问受限或任务已失败时需手动重试。
- 「立即重试」和批量重试会跳过等待时间、重置次数并优先排队，不打断正在下载的影片。自动调度优先续传完成比例较高的任务。同一番号不会同时下载多个版本。
- 续传时会重新检查首片和清单。匹配时复用磁盘上已有的分片，片源变化时重新缓存。

## 站点订阅

开启需要的站点，选好条件后点击「保存设置」。符合条件的影片会自动进入下载队列。更改筛选不会删除已入队的影片。

- GetAV 支持热门榜单、原片分类、单人作品、AI 去码、中文字幕及精度、4K、发行年份和时长。选择 2026 年会附加 `year=2026`，选择全部年份会省略该参数。
- GetAV 默认订阅今日人气中的 AI 去码版。选择「无码」会关闭 AI 去码，以订阅原生无码。仍可手动打开两项，但同时匹配的结果可能为空。
- Jable 订阅有码影片的中文字幕分类。

每个站点默认每轮检查两页。第一轮扫描第 1、2 页，第二轮扫描第 1、3 页，以此类推。首页始终检查更新，后续页的进度按站点保存。下载任务重复时会跳过，页面请求失败时下一轮重试。更改 GetAV 筛选只重置 GetAV 的进度。

「截止页码」设为 0 会持续翻到末页，设为 1 只检查首页。到达末页或截止页后，下一轮重新从头检查。「立即扫描」使用已保存的条件，运行日志会显示各站页码和新增数量。

## 网络代理与播放

从飞牛安装包 2.0.8 起，AVD 在 Windows 和 Linux 上都使用 Rustls 和随应用发布的 WebPKI 根证书校验 HTTPS。更新应用即可更新这套网络组件。仅安装在操作系统中的私有根证书不会自动生效。

在「网络代理」加载订阅、选择节点后，点击「测试连接」即可查看该节点的 HTTPS、Jable 和 GetAV 测试结果。测试期间后台继续使用原线路。点击本页的「保存设置」才会切换代理。

从媒体库或已完成的下载任务打开影片会进入独立播放页。可切换版本、全屏、刷新资料或查看剧照。内嵌窗口限制系统全屏时，播放器会铺满应用窗口。使用页面返回按钮或浏览器后退回到原列表。

播放页支持快进或后退 10 秒、选择倍速，点击演员或标签可查找相关影片。打开剧照后，可用方向键或左右滑动切换。

「本机续播」默认关闭。开启后，当前浏览器最多保存 100 个版本的进度，包含版本标识、文件大小、时长和播放位置。进度不会同步到其他设备，退出登录后仍保留。共用设备可关闭「本机续播」并清除本浏览器的全部进度。

## 旧版使用说明

以下配置文件、命令行参数和 Go 构建步骤适用于 [go 分支](https://github.com/chengliang4810/jimuqu-avd/tree/go)。当前版本的飞牛影视 NFO 说明见[文末](#飞牛影视本地-nfo)。

`avd` 是一个面向 Debian/NAS Docker Compose 部署的后台抓取程序。任务来源于固定配置文件和任务文件，运行时只输出标准日志，不提供前端界面。

当前实现针对 Jable 视频页，支持把单个视频的全部数据写入统一目录：

```text
data/
  auto-tasks.txt
  state.json
  videos/
    pfes-138/
      pfes-138.mp4
      pfes-138.nfo
      poster.jpg
      fanart.jpg
      actors/
        actor-82a68478d0555cdea4ab75bfd5260209.jpg
```

## 特性

- 语言使用 Go，常驻内存占用低，适合后台轮询抓取。
- 视频下载交给 `ffmpeg`，直接处理 `m3u8` 到 `mp4` 封装。
- 配置集中在 `config/config.json`。
- 自动扫描任务集中在 `data/auto-tasks.txt`。
- 支持并行下载，默认同时下载 `5` 个视频，可通过配置调整。
- 状态持久化在 `data/state.json`。
- 自动抓取标题、发布日期、封面、背景图、演员并生成 `.nfo`。
- 默认每 10 分钟自动扫描一次中文字幕分类第一页 `https://jable.tv/categories/chinese-subtitle/`，发现新详情页后自动入队。

## 目录说明

- `config/config.json`: 主配置文件。
- `data/auto-tasks.txt`: 自动扫描追加的任务列表。
- `data/state.json`: 任务状态和失败次数。
- `data/videos/`: 最终输出目录，便于直接复制到媒体库。

## Docker 部署

### 方式 1：克隆源码后用 Docker Compose 构建

仓库根目录已经自带 `docker-compose.yml`，直接执行：

```bash
git clone https://github.com/chengliang4810/jimuqu-avd.git
cd jimuqu-avd

docker compose up -d --build
docker compose logs -f avd
```

如需代理，直接通过环境变量传入，不需要修改 `config/config.json`：

```bash
AVD_PROXY=http://192.168.1.10:7890 docker compose up -d --build
```

### 方式 2：不克隆仓库，直接使用 GHCR 镜像

镜像已经内置默认配置；如果你接受默认行为，只需要映射一个 `data` 目录即可。下面的代理地址 `http://192.168.1.10:7890` 只是示例，请改成你自己宿主机的实际代理地址。默认使用 `latest` 镜像，如需固定版本，把 `latest` 改成具体版本号即可。

```yaml
services:
  avd:
    image: ghcr.io/chengliang4810/jimuqu-avd:latest
    container_name: avd
    restart: unless-stopped
    environment:
      AVD_PROXY: http://192.168.1.10:7890
    volumes:
      - ./data:/app/data
    logging:
      driver: json-file
      options:
        max-size: "10m"
        max-file: "3"
```

启动命令：

```bash
docker compose pull
docker compose up -d
docker compose logs -f avd
```

如果你要换地址，启动前传入环境变量即可：

```bash
AVD_PROXY=http://192.168.1.10:7890 docker compose up -d
```

如果你需要自定义其他配置，再额外挂载 `./config:/app/config`。

默认不再依赖手工维护任务文件。程序会每 10 分钟扫描一次中文字幕分类第一页，把新发现且未下载、未在下载中的视频自动写入 `data/auto-tasks.txt`，随后按队列顺序下载。

## 自动发布

仓库已配置 GitHub Actions 工作流 `.github/workflows/release.yml`：

- 每次 `push` 或合并到 GitHub `main` 分支时自动触发。
- 自动执行 `go test ./...`。
- 自动打包 Release 附件，并创建对应的 GitHub Release。
- 自动推送 GHCR 镜像：`ghcr.io/chengliang4810/jimuqu-avd:<version>` 和 `ghcr.io/chengliang4810/jimuqu-avd:latest`。
- 版本号默认按 `v1.0.<run_number>` 递增；如果要切换大版本或小版本，可修改工作流里的 `VERSION_SERIES`。

程序本身也会写入构建版本，可直接查看：

```bash
avd -version
```

## 常用命令

单次执行：

```bash
docker compose run --rm avd -config /app/config/config.json -once
```

临时只处理一个指定任务：

```bash
docker compose run --rm avd -config /app/config/config.json -task pfes-138
```

## 配置项

- `baseUrl`: 站点根地址。
- `pollIntervalSeconds`: 后台轮询间隔。
- `downloadConcurrency`: 同时并行下载的视频数量，默认 `5`。
- `httpTimeoutSeconds`: HTTP 超时。
- `maxRetries`: 单次请求或任务的最大重试次数。
- `autoTaskFile`: 自动扫描任务文件路径。
- `stateFile`: 状态文件路径。
- `videosRoot`: 视频输出根目录，默认固定为 `../data/videos`。
- `maxRetainedVideos`: 最多保留多少个已完成视频目录；`0` 表示不限制。比如设为 `80` 时，超过 80 部后会自动删除最旧的视频目录。
- `userAgent`: 抓取请求使用的 UA。
- `acceptLanguage`: 抓取请求语言头。
- `ffmpegPath`: `ffmpeg` 可执行文件名或路径。
- `proxy`: 全局代理地址，页面抓取、图片下载和 `ffmpeg` 视频分片下载都会使用它。Docker 部署建议通过环境变量 `AVD_PROXY` 传入，例如 `http://192.168.1.10:7890`；如果程序直接跑在宿主机上，才适合使用 `http://127.0.0.1:7890` 这一类本机回环地址。
- `overwriteVideo`: 已存在时是否覆盖下载 `mp4`。
- `saveActorImages`: 是否尝试抓取演员头像。
- `categoryPageURL`: 自动扫描的分类页地址。
- `categoryScanIntervalSeconds`: 分类页扫描间隔，默认 `600` 秒。

## 说明

- `nfo` 用 `genre` 保存分类，用 `tag` 保存版本、番号、系列和分类。海报和背景图引用同目录下的 `poster.jpg` 和 `fanart.jpg`。封面图由原始大图左半边裁切得到，背景图会统一转成 `fanart.jpg`。
- 自动任务、状态文件和视频目录统一放在 `data/` 下，部署时只需要映射这一个目录。
- 下载中的视频会先写到 `data/tmp/<videoID>/<videoID>.mp4`，完成后再移动到 `data/videos/`。
- 常驻服务默认只依赖自动扫描；`-task` 参数仅用于临时手动补抓或调试。
- 常驻服务会尽量维持 `downloadConcurrency` 个并发下载槽位；有任务完成后，下一轮轮询会自动补上下一个任务。
- 如果设置了 `maxRetainedVideos`，程序会按完成时间从旧到新清理超出的成品视频，并同步从自动任务列表里移除，避免被下一轮自动重下。
- 容器镜像运行在 Debian bookworm，适合部署到 Debian NAS。
- 当前环境里没有本地 `ffmpeg` 可用于完整下载测试，因此仓库内完成了编译校验，但完整视频下载建议在 Docker 容器内验证。

## 飞牛 fnOS FPK 打包

仓库已内置飞牛 FPK 打包目录 `packaging/fpk`，形态是无前端 Docker 应用。FPK 安装后由飞牛应用中心通过 Docker Compose 拉取并运行 `ghcr.io/chengliang4810/jimuqu-avd:latest` 镜像。

Windows 本地打包：

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-fpk.ps1
```

如果已经安装 `fnpack`，也可以直接执行：

```bash
fnpack build --directory packaging/fpk
```

通过脚本打包时，产物会生成在 `dist/fpk/jimuqu-avd.fpk`，可在飞牛应用中心手动安装。直接执行 `fnpack build --directory packaging/fpk` 时，`fnpack` 会把产物放到当前工作目录。安装后配置文件和运行数据位于“文件管理 - 应用文件 - jimuqu-avd”：

- `config/config.json`: 应用配置，可在这里配置代理、并发数、保留数量等。
- `data/`: 自动任务、状态文件和下载产物目录。

安装后也可以直接在飞牛“应用设置”里修改常用项，包括代理地址、最多保留视频数和同时下载数量。最多保留视频数填 `0` 表示不自动清理；其他参数使用包内默认配置。

FPK 不在安装时构建镜像，因此发布新版程序时需要先通过 GitHub Actions 推送新版 GHCR 镜像，再重新打包或安装 FPK。

### Native FPK

如果飞牛设备本机已经提供可用的 `ffmpeg`，也可以打原生包。原生包会把 Linux amd64 的 `avd` 二进制放进 FPK，不依赖 Docker 和 GHCR 镜像。

飞牛设备上建议先确认：

```bash
which ffmpeg
ffmpeg -hide_banner -protocols | grep -E 'https|tls|crypto|httpproxy'
```

Windows 本地打包 Native FPK：

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-fpk-native.ps1
```

产物会生成在 `dist/fpk/jimuqu-avd-native.fpk`。安装后配置文件和运行数据位于“文件管理 - 应用文件 - jimuqu-avd-native”。
Native FPK 同样提供飞牛“应用设置”，保存后会写回 `config/config.json`；如果应用正在运行，设置保存后会自动重启后台进程使配置生效。

### 飞牛影视本地 NFO

首个版本使用纯番号，例如 `MIDA-039/MIDA-039.mp4` 和 `MIDA-039/MIDA-039.nfo`。同番号已有副本时，新副本才加版本后缀，必要时追加清晰度或序号。版本去重和断点续传使用独立的内部标识。来源、版本和清晰度保存在影片资料和 NFO 标签中。

按 NAS 实装的 trim.media 0.10.0 核对。电影与 NFO 同名，使用 UTF-8 和 movie 根节点。AVD 不把站点编号冒充 TMDB 或 IMDb 编号。

飞牛的 processPersonImage 处理相对路径时会查询影片记录。新片入库时记录可能尚未创建，所以原生 /vol数字/ 目录下的 actor/thumb 使用发布后的绝对路径，例如 /vol2/1000/avd/影片目录/actors/2.jpg。图片须在媒体库范围内且可读。其他路径仍使用相对引用。移动影片、更换卷后请刷新 AVD 资料以更新路径。

同名演员合并后保留已有照片的编号。飞牛按姓名命中已有本地人物且其头像字段非空时会跳过补图。重新生成 NFO 无法保证覆盖已有的人物头像。
