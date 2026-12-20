# LeMusic

Windows 首发、**单一纯 `.exe` 可执行文件**、100% 纯客户端（零自有服务端）、界面风格参考 **QQ 音乐桌面版** 的哔哩哔哩音源智能音乐播放器。

## 核心特性
- **纯单文件 `LeMusic.exe`**：Tauri 2 + 全静态编译 Rust 核心，零外挂 `.dll`、免安装、无注册表污染；在 `.exe` 同级目录放置空文件 `portable` 即可自动切换为 U 盘便携模式。
- **核心与界面彻底松耦合（六边形架构）**：
  - `crates/lemusic-*`：100% 平台无关、UI 无关纯 Rust 核心引擎；
  - `platforms/lemusic-platform-win`：Windows 原生适配器（WASAPI 自动重采样、SMTC 媒体控制、Windows Credential Manager DPAPI 加密凭据、桌面穿透歌词窗口）；
  - `apps/desktop-tauri`：薄桥接壳子 + QQ 音乐风 Vue 3 前端（通过 `CoreTransport` 抽象解耦）；
  - `apps/headless-cli`：脱离界面的无头命令行验证工具。
- **B 站个人账号扫码登录与高音质解锁**：游客 64K/132K → 普通账号稳定解锁 **192K HQ** → 大会员解锁 **Hi-Res 无损 FLAC（`30251`）**，支持同步公开/私密收藏夹及一键点赞原视频。
- **端侧自动音乐识别**：L1 B 站章节/简介/评论空降时间轴 + L2 纯 Rust 端侧音频音乐片段检测与 32 维声学向量提取，自动跳过片头废话与片尾三连、支持歌回长视频一键拆歌单、自动清洗标题并按裁剪起点补偿同步歌词偏移。
- **纯客户端智能推荐**：本地听歌画像（完播/循环/跳过/时间衰减）+ 四路召回（B 站关联图谱过滤/偏好艺人/音乐区热榜/曲库遗珠）+ 声学向量相似度排序，驱动每日推荐与无限私人漫游 FM。
- **跨平台歌单导入工作台**：支持网易云 / QQ 音乐 / Spotify 公开歌单链接及文字歌单 / M3U8 / CSV / JSON 导入，100 分制多维加权算法自动匹配 B 站音源并剔除教学/鬼畜/解说，支持 Top 5 候选试听切换与断点续传。

## 开发与编译

```powershell
# 1. 构建前端静态资源
npm.cmd --prefix apps\desktop-tauri\web-ui run build

# 2. 运行核心单元测试
cargo test --workspace

# 3. 编译单文件发布版 LeMusic.exe
cargo build --release -p lemusic
# 输出产物：target\release\LeMusic.exe
```

## 项目文档
- 完整项目规划书：[LeMusic项目书.md](./LeMusic项目书.md)
