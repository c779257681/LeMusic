# LeMusic

**一核多端（桌面客户端 + PC / 手机自适应网页端）** 的哔哩哔哩音源智能音乐播放器：100% 共享纯 Rust 核心引擎（`crates/lemusic-*`），前端基于 Vue 3 Monorepo（`packages/*`）实现三端高复用。

- **Windows 桌面客户端**：单一纯 `LeMusic.exe`（Tauri 2 + WASAPI 无损直出 + 桌面鼠标穿透歌词 + SMTC + 可选局域网伴侣主机），零自有商业服务器；
- **PC & 手机网页端 / PWA**：纯 Rust `lemusic-server` 自托管（Docker / NAS / 本机），浏览器本地流式播放（HTTP `206 Partial Content` + Media Session 锁屏/蓝牙线控 + AI 自动裁剪跳过 + 统一推荐画像），连接桌面伴侣时还可无线遥控电脑音箱。

## 核心特性
- **核心与多端彻底松耦合（六边形架构）**：
  - `crates/lemusic-*`：100% 平台无关、UI 无关纯 Rust 核心引擎（B 站 WBI/扫码/DASH、SQLite WAL + LRU 缓存、端侧自动音乐识别、智能推荐、跨平台歌单导入）；
  - `crates/lemusic-http`：可复用纯 Rust HTTP/1.1 + WebSocket + `206 Range` 音频流 + 防 SSRF 封面代理 + 口令鉴权网关（同时驱动 `apps/web-server` 与桌面端局域网伴侣）；
  - `platforms/lemusic-platform-win` / `platforms/lemusic-platform-server`：Windows 原生适配（WASAPI / SMTC / DPAPI）与无头服务端适配（AES-256-GCM 凭据加密）；
  - `packages/*`：前端共享 Monorepo（`@lemusic/core-sdk`、`@lemusic/playback-web`、`@lemusic/app-state`、`@lemusic/ui-shared`）；
  - `apps/desktop-tauri`、`apps/web-app`、`apps/web-server`、`apps/headless-cli`：四大薄壳终端产物。
- **B 站个人账号扫码登录与高音质解锁**：游客 64K/132K → 普通账号稳定解锁 **192K HQ** → 大会员解锁 **Hi-Res 无损 FLAC（`30251`）**，支持同步公开/私密收藏夹及一键点赞原视频；凭据经系统凭据管理器或服务端 AES-256-GCM 加密存储，绝不暴露给浏览器 JS。
- **端侧自动音乐识别**：L1 B 站章节/简介/评论空降时间轴 + L2 纯 Rust 端侧音频音乐片段检测与 32 维声学向量提取，自动跳过片头废话与片尾三连、支持歌回长视频一键拆歌单、自动清洗标题并按裁剪起点补偿同步歌词偏移。
- **每日推荐和私人漫游 FM**：基于本地三层时间衰减画像与指定音乐厂牌高纯净本地曲库离线排序；网页端听歌完播/跳过行为实时回流同一 SQLite，多端画像完全同步。支持多推荐、少推荐、减少歌手、屏蔽歌曲及撤销管理。
- **跨平台歌单导入工作台**：支持网易云 / QQ 音乐 / Spotify 公开歌单链接及文字歌单 / M3U8 / CSV / JSON 导入，100 分制多维加权算法自动匹配 B 站音源，支持 Top 5 候选试听切换与断点续传。

## 开发与编译

```powershell
# 1. 构建桌面端前端 & PC/手机网页端静态资源
npm.cmd --prefix apps\desktop-tauri\web-ui run build
npm.cmd --prefix apps\web-app run build

# 2. 运行全工作区单元测试与 HTTP/WebSocket 集成测试
cargo test --workspace

# 3. 编译单文件桌面版 LeMusic.exe
cargo build --release -p lemusic
# 输出产物：target\release\LeMusic.exe

# 4. 启动纯 Rust 自托管网页服务端（或使用 docker compose up -d --build）
cargo run --release -p lemusic-server
```

## 项目文档
- 完整产品与桌面核心项目书：[LeMusic项目书.md](./LeMusic项目书.md)
- 多端架构设计文档（桌面端 + PC/手机网页端）：[docs/多端架构设计文档.md](./docs/多端架构设计文档.md)
- 网页端与 Docker 部署指南：[docs/Web-Deployment.md](./docs/Web-Deployment.md)

## 歌词匹配

开启播放时自动识别后，已有歌词直接从本地读取，缺失时在后台查找。右侧/底部识别面板可修改歌名和歌手、微调偏移或强制重新识别。只改偏移会保留歌词。拆分合集后，各曲目独立查找并保存歌词。

查询会把曲名、歌手及必要的时长信息发送给网易云音乐、QQ 音乐、酷狗和 LRCLIB。第三方请求不带 B 站账号凭据。接口可用性及收录范围可能变化。匹配时核对歌名、歌手、时长和版本，优先选用同步歌词。若 B 站提供字幕，可用多句一致的时间点校时，或在缺少同步歌词时显示字幕。字幕可能含对白。仅有纯文本时可在沉浸播放器阅读。

### 可选音频识别和本地转录

这两项默认关闭。按需配置环境变量并重启程序。工具和模型需自行安装，均使用绝对路径。仅对正在播放且长度为 10 秒至 15 分钟的片段尝试。

- `LEMUSIC_FPCALC` 指向 Chromaprint 的 fpcalc 可执行文件，`LEMUSIC_ACOUSTID_KEY` 填入 AcoustID 应用密钥。启用后发送声纹和时长查询曲目信息，原始音频留在本地。
- `LEMUSIC_WHISPER_CLI` 指向 whisper.cpp 的 whisper-cli 可执行文件，`LEMUSIC_WHISPER_MODEL` 指向本地多语言模型文件。程序通过标准输入传入 WAV，解析带时间戳的输出，显示「AI 转录」。转录可能有误。
