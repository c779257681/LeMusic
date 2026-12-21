# LeMusic 搜索系统重构设计方案

**方案稿 v2.0 · 2026-12-21**　适用范围为 Windows 桌面端、PC Web、手机 Web / PWA 与 Headless CLI。本文基于当前工程实现（`feat/web-player@62ada84`）进行全面诊断，重新定义 LeMusic 的搜索产品体验、意图路由、多源召回、音乐化重排、前后端契约、抗风控缓存与分阶段落地计划。本文档不直接修改现有运行代码，供评审确认后按阶段实施。

关联文档：[LeMusic项目书.md](../LeMusic项目书.md) · [多端架构设计文档.md](./多端架构设计文档.md) · [LeMusic-Recommendation.md](./LeMusic-Recommendation.md) · [LeMusic-Web.md](./LeMusic-Web.md) · [LeMusic-Account-Sync.md](./LeMusic-Account-Sync.md)

---

## 1. 为什么重写搜索方案

LeMusic 的定位是**面向听歌场景的多端音乐播放器**，而不是一个套壳的 B 站视频搜索框。

在当前版本中，搜索功能仅完成了最基础的“关键词透传 + BV/收藏夹简单解析”闭环，但与真实听歌体验存在明显断层：搜一首热门歌时夹杂大量吉他教学、鬼畜二创、20 秒切片和营销号搬运；无法翻页也无法切换排序；没有搜索历史与联想建议；已收藏的歌曲在搜索结果里爱心仍是灰的；多 P 专辑视频在关键词搜索里看不出分 P；断网或触发 B 站风控时连自己本地曲库里的歌都搜不到；Web 端甚至存在输入逐字污染浏览器历史栈、并发搜索覆盖新结果等工程缺陷。

本方案围绕以下五条核心原则重构搜索系统：

1. **以“找到好听的对版音源”为第一目标**：搜索结果优先呈现完整可听的原曲/官方 MV/高质量现场或明确标注的翻唱，而非按视频站点击热度机械排序；当用户主动搜索“Live / 翻唱 / 伴奏 / 教学”时则精准响应意图，不误伤。
2. **本地优先、多源融合、优雅降级**：输入即刻检索本机曲库与离线版权曲库索引（`< 30ms`），并与在线检索协同；断网或上游限流时自动降级展示本地命中，不给用户留一片空白。
3. **来源透明、元数据不造假**：严格区分“歌手（`artist`）”、“投稿 UP 主（`uploader`）”与“版权厂牌（`label`）”，保留版本标识（MV / Live / 翻唱 / 伴奏 / 多 P 合集），绝不把唱片公司或搬运号伪装成歌手，也不抹去版本差异。
4. **共享纯 Rust 内核、跨端统一契约**：桌面端、PC Web、手机 PWA、CLI 共用 `lemusic-core` 统一搜索契约与单一真相源（认证厂牌表、噪音词表、文本规范化、打分引擎），同时与跨平台歌单导入（`lemusic-importer`）和推荐系统（`lemusic-recommender`）复用同一套音乐识别基座。
5. **抗风控、防竞态、护隐私**：前台交互搜索优先级高于后台同步与批量导入；内置多级 TTL 缓存与并发去重（Singleflight）；前端请求防乱序覆盖；搜索词与搜索历史严格留在当前设备本地，绝不上传至同步服务或第三方接口。

---

## 2. 当前实现深度诊断

以下问题均来自对当前工作区代码的逐层盘点：

| 维度 | 现网位置 | 现状与具体问题 | 重构决策 |
| :--- | :--- | :--- | :--- |
| **意图解析与链接提取** | `crates/lemusic-core/src/lib.rs` (`search_or_parse_input`)<br>`crates/lemusic-provider/src/bili.rs` (`resolve_short_link` / `extract_*`) | 1. 仅识别 `BV`、`b23.tv`、`favlist`/`fid=`；不支持 `av` 号、纯 `ml` 收藏夹号、UP 主主页/合集、指定 `?p=N` 分 P、外部歌单链接嗅探。<br>2. 粘贴含文案的 App 分享口令（如 `【晴天】 https://b23.tv/xxx`）时直接 `Url::parse(raw.trim())` 报错。<br>3. 小写 `bv1...` 未规范化为 `BV1...`，导致同一视频生成不同 `track.id`。<br>4. 短链重定向未逐跳校验域名，存在潜在跳转风险。 | 构建统一 **Smart Intent Router**，规范化提取白名单标识，逐跳校验短链目标域名，识别外部歌单 URL 并引导至导入工作台。 |
| **分页、排序与筛选** | `packages/app-state/src/appStore.ts` (`runSearch`)<br>`packages/ui-shared/src/components/MainContentViews.vue` | 后端接口虽接收 `order` 与 `page`，但前端写死 `"totalrank", 1`；页面只有 1 个“仅音乐区”复选框，**无法翻页加载更多，无法切换排序或音乐细分场景/版本**。 | 升级为分页结构化响应 `SearchResponse`，开放“综合 / 播放最多 / 最新发布 / 收藏最多”排序、范围/分区/版本筛选与真实分页加载。 |
| **重排与噪音过滤** | `crates/lemusic-core/src/lib.rs` (`L807-L816`)<br>`crates/lemusic-domain/src/models.rs` (`is_preferred_label`) | 1. 仅按空白分词做粗暴硬置顶，`周杰伦晴天`（无空格）或繁简不同即失效。<br>2. 唱片公司发的预告片/花絮/访谈若含关键词也会被硬置顶到第 1 位。<br>3. 认证厂牌列表在 `models.rs` 与 `recommender/catalog.rs` 重复硬编码，且 4 个未固定 MID 的厂牌在搜索中仅凭用户名匹配，存在冒充风险。<br>4. 未过滤教学、扒谱、鬼畜、Reaction、极短切片，未复用 `importer/matcher.rs` 的评分模型。 | 抽出共享搜索重排与元数据引擎，统一厂牌白名单配置，落地面向音乐场景的 100 分制可解释重排，并支持用户显式意图豁免。 |
| **标题清洗与字段保真** | `crates/lemusic-recognizer/src/title_cleaner.rs`<br>`crates/lemusic-core/src/lib.rs` (`candidate_to_track`) | 1. `candidate_to_track` 将 `album` 写死为 `"B站音乐"`，丢弃原始 `uploader`、`uploader_mid`、`play_count`、`tid` 等展示字段。<br>2. 无法解析歌手时直接拿 UP 主或唱片公司名填充 `artist`。<br>3. `clean_bili_title` 直接剥离 `Live`/`翻唱`/`MV`，导致不同版本结果在列表里长得一模一样；且每次调用均重复编译 5 个 `Regex`。 | `OnceLock` 预编译正则；输出 `(clean_title, artist, version_tags)` 结构；保留 `uploader` 与认证徽标，区分歌手与 UP 主。 |
| **本地曲库融合与状态回填** | `crates/lemusic-core/src/lib.rs` (`candidate_to_track`)<br>`crates/lemusic-storage/src/lib.rs` | 1. 搜索不检索本地已收藏/歌单/离线厂牌曲库。<br>2. 返回结果硬编码 `is_liked: false` 与 `AnalysisStatus::Pending`，**已收藏的歌爱心显示灰色**，且覆盖了之前已完成的 AI 裁剪与人工编辑元数据。 | 新增本地即时检索通道；在线结果返回前批量查库回填 `is_liked`、已有 `cid`、AI 裁剪与人工修正元数据。 |
| **多 P 视频体验** | `crates/lemusic-core/src/lib.rs` (`expand_bili_video_tracks`) | 仅粘贴 BV 号时展开多 P；关键词搜出的多 P 专辑视频无标识、无原地展开分 P 入口，点击只能播 P1。 | 增加 `GET /api/v1/videos/{bvid}/tracks` 分 P 展开能力，搜索列表支持识别并原地展开多 P 选集。 |
| **前端状态与路由缺陷** | `apps/web-app/src/router.ts` (`L97-L100`)<br>`packages/app-state/src/appStore.ts` (`L387-L404`) | 1. **路由历史污染 Bug**：`watch` 直接监听输入框 `v-model` 绑定的 `searchQuery`，每打一个字就 `history.pushState`。<br>2. **并发竞态 Bug**：无 `requestId` 校验与 `AbortController`，慢请求晚返回会覆盖新关键词结果。<br>3. 缺少搜索历史、联想建议、一键清空、快捷键与分级错误恢复 UI。 | 分离输入草稿 `searchDraft` 与已提交词 `committedQuery`；引入请求序号 + `AbortController`；补齐历史、联想与空态/限流恢复引导。 |
| **推荐信号失真** | `crates/lemusic-core/src/lib.rs` (`L618-L621`)<br>`packages/playback-web/src/webAudioEngine.ts` (`L236-L245`) | 点搜索结果立即以 `listen_ms = 0` 写入 `SearchPlay`（推荐画像加 `+5.0`），点错秒切或播放失败也会污染口味，与推荐设计文档规则冲突。 | 改为携带播放来源标记 `origin = "search"`，仅在有效听满 `>= 30s` 且覆盖率 `>= 50%` 结算时追加 `SearchPlay` 加权。 |
| **限流、缓存与调度** | `crates/lemusic-provider/src/bili.rs` (`rate_gate`) | 1. 搜索结果零缓存，翻页返回或切排序重复触发上游接口。<br>2. 前台搜索与后台曲库同步、歌单批量导入共用同一把 `rate_gate` 锁，互相阻塞。<br>3. WBI Key 提前失效时不会主动刷新重试。 | 拆分前台高优通道与后台低优通道；增加 TTL LRU 缓存 + Singleflight 并发合并 + 全局风控熔断器 + WBI 自愈重试。 |

---

## 3. 系统架构与模块边界

### 3.1 端到端数据流

```mermaid
flowchart TB
    UI["多端交互层 (Desktop / PC Web / Mobile PWA / CLI)"]
    Draft["输入态: searchDraft + 防抖联想 + 本机历史"]
    Router["Smart Intent Router (意图路由与安全解析)"]

    subgraph Recall["并行召回层"]
        Local["本地曲库召回 (SQLite: 收藏/歌单/最近 + 离线厂牌库)"]
        Online["B 站在线召回 (WBI Search / View / Fav / Space)"]
        Cache["TTL LRU 缓存 + Singleflight + 高优调度器"]
    end

    subgraph Pipeline["音乐化处理管线 (lemusic-search)"]
        Clean["标题清洗 + 版本提取 + 歌手/UP主分离"]
        Rank["音乐相关性重排 (smart) / 显式排序透传"]
        Dedup["同源去重 + 同曲版本折叠(P1)"]
        Hydrate["本地状态回填 (is_liked / AI裁剪 / 人工元数据)"]
    end

    Resp["统一结构化响应 SearchResponse"]

    UI --> Draft
    Draft -- "联想 / 即时过滤" --> Local
    Draft -- "提交查询 (带 request_id / AbortSignal)" --> Router
    Router -- "直接链接 / BV / 收藏夹" --> Cache
    Router -- "关键词查询" --> Local
    Router -- "关键词查询" --> Cache
    Cache --> Online
    Local --> Clean
    Online --> Clean
    Clean --> Rank --> Dedup --> Hydrate --> Resp --> UI
```

### 3.2 模块职责划分

为避免搜索、推荐、导入各自维护重复的词表与规则，建议在工作区中抽象纯计算与编排边界：

| 模块 | 职责与演进 |
| :--- | :--- |
| **`crates/lemusic-domain`** | 新增结构化搜索契约：`SearchRequest`、`SearchResponse`、`SearchResultItem`、`SearchIntent`、`SearchSort`、`SearchScope`、`SearchVersionFilter`、`SearchSuggestion`、`SearchDegradeInfo`、`VersionTag`、`VerifiedLabelCatalog`（单一认证厂牌真相源）。移除 `BiliSearchCandidate::is_preferred_label()` 中重复硬编码的名字匹配逻辑。 |
| **`crates/lemusic-search`（新增）** | 100% 平台无关、可独立单测的搜索编排与排序内核：负责意图解析（Intent Parser）、文本规范化（NFKC / 繁简 / 标点折叠）、版本与噪音识别、音乐化 100 分制重排（同时供 `lemusic-importer` 复用）、结果去重与分页聚合。不直接依赖 UI 或 OS 平台。 |
| **`crates/lemusic-recognizer`** | 重构 `title_cleaner.rs`：用 `OnceLock<Regex>` 消除重复编译；提供 `parse_bili_title(origin, uploader)` 返回 `ParsedTitle { title, artist, artist_reliable, version_tags }`，**不再吞掉版本特征，也不把唱片公司名强行当歌手**。 |
| **`crates/lemusic-provider`** | 扩展 `BiliProvider`：支持 `av -> bv` / 含文案短链提取 + 逐跳域名白名单校验、`suggest_keywords`（走无 Cookie 的 `public_client`）、返回搜索总条数/总页数（`numResults`/`numPages`）、拆分高/低优先级限流调度器、WBI 签名失效自动刷新重试 1 次。 |
| **`crates/lemusic-storage`** | 新增本地曲库检索接口 `search_local_tracks(query, limit)` 与批量状态回填接口 `hydrate_tracks(ids, bvids)`；在现有 SQLite 上新增 FTS5（或归一化索引列）以支持毫秒级本地检索。 |
| **`crates/lemusic-core`** | 对外暴露统一的 `search(req: SearchRequest) -> DomainResult<SearchResponse>`、`search_suggest(q: &str) -> DomainResult<Vec<SearchSuggestion>>` 与 `expand_video_tracks(bvid: &str)`；维护内存级 TTL LRU 缓存与 Singleflight 去重；保留旧 `search_or_parse_input` 兼容过渡封装直至前端切完。 |
| **`crates/lemusic-http` & `apps/desktop-tauri`** | 升级 `GET /api/v1/search`、新增 `GET /api/v1/search/suggest` 与 `GET /api/v1/videos/{bvid}/tracks`；Tauri IPC 暴露对应命令，保证 Web 与桌面契约 100% 一致。 |
| **`packages/core-sdk` & `packages/app-state` & `packages/ui-shared`** | 分离 `searchDraft` 与 `committedQuery`；引入 `searchSeq` + `AbortController`；实现本机搜索历史（`localStorage`）、防抖联想面板、筛选排序条、多 P 原地展开、分页加载更多与分级错误/降级卡片。 |

---

## 4. 统一输入意图识别（Smart Intent Router）

用户输入一段文本并提交后，服务端按确定性优先级依次判定意图，**绝不把任意 URL 丢给通用网络请求**，严格杜绝 SSRF：

| 优先级 | 输入类型 | 匹配规则与示例 | 处理动作与返回 `intent` |
| :---: | :--- | :--- | :--- |
| **1** | **B 站视频标识 / 链接** | 提取 `(?i)(BV[0-9A-Za-z]{10})` 或 `(?i)\bav(\d{4,12})\b`（支持 `bilibili.com/video/...`、分享文案夹带 BV 号、可选 `?p=(\d+)` 参数） | 1. 规范化 BV 号前缀为大写 `BV`（保留后 10 位 Base58 原大小写）；`av` 号通过 `view?aid=` 换取标准 `bvid`。<br>2. 调用 `expand_bili_video_tracks` 展开全部分 P，若带 `?p=N` 则标记 `highlight_part = N`。<br>3. 返回 `intent = "bili_video"`。 |
| **2** | **B 站短链 / 分享口令** | 从文本中正则提取 `https?://b23\.tv/[0-9A-Za-z_-]+`（允许前后含中文分享文案） | 1. 禁用自动重定向跟随，手写最多 3 跳重定向追踪，**每一跳均须通过 `assert_bili_host` 域名白名单校验**。<br>2. 将落地 URL 递归交回意图路由器（可能落地为 BV 视频、收藏夹、UP 主主页或合集）。<br>3. 解析失败时返回清晰错误提示，并允许用户一键改按关键词搜原文。 |
| **3** | **B 站收藏夹** | 匹配 `space.bilibili.com/.../favlist?...fid=(\d+)`、`fid=(\d{5,})` 或独立 `\bml(\d{5,})\b` | 分页拉取收藏夹（支持传递 `page`，不再在单次请求中硬循环拉满 10 页阻塞首屏！首屏返回第 1 页 20 首并支持继续翻页），返回 `intent = "bili_fav"` 及收藏夹标题/总数，附带“一键整夹导入为歌单”操作提示。 |
| **4** | **外部音乐平台歌单链接** | 匹配 `music.163.com`、`y.qq.com`、`open.spotify.com/playlist`、`kugou.com` 等已知外部歌单 URL 特征 | **不发起网络抓取**，直接返回 `intent = "external_playlist_hint"` 与识别出的平台名，前端在结果区展示引导卡片：“检测到网易云/QQ/Spotify 歌单链接，点击前往「跨平台导入工作台」一键匹配”。 |
| **5** | **UP 主主页 / 合集 / 系列（P1）** | 匹配 `space.bilibili.com/(\d+)`、`season_id=(\d+)`、`series_id=(\d+)` | 校验纯数字 ID 后调用对应 B 站空间投稿/合集接口，按页返回曲目列表（`intent = "bili_space"` / `"bili_collection"`），支持筛选音乐分区投稿。 |
| **6** | **纯本地曲库快捷查询** | 用户选择了 `scope = "local"` 或输入前缀 `local:` | 仅查询本地 SQLite（收藏、自建歌单、最近播放、已同步认证厂牌曲库），零外网请求，返回 `intent = "local_library"`。 |
| **7** | **通用音乐关键词** | 其他所有非空输入（长度上限 120 字符，超长自动截断并提示） | 触发“本地曲库命中 + B 站在线检索 + 音乐化重排 + 本地状态回填”完整管线，返回 `intent = "keyword"`。 |

> [!IMPORTANT]
> **BV 号大小写规范注意点**：B 站的 BV 号编码（Base58）是**大小写敏感**的！前缀 `BV` 固定大写，后 10 位必须保留原始大小写。旧代码用 `(?i)(BV[0-9A-Za-z]{10})` 若用户输入全小写 `bv1...` 会把错误的后 10 位当合法 BV 号。新路由器仅允许前缀 `bv`/`BV` 宽容归一化为 `BV`，后 10 位保持原样并在查询 `view` 接口后以接口返回的标准 `bvid` 为准。

---

## 5. 多源召回、音乐化重排与去重

### 5.1 双源协同召回

当用户执行关键词搜索时，根据 `scope` 参数决定召回范围：

- **`scope = "all"`（默认）**：
  - **本地前置区（仅 `page == 1` 返回，最多 5 条，作为独立分组 `local_matches`）**：并行检索用户已收藏/自建歌单/最近播放中精确或高度匹配的曲目，帮助用户 0 延迟直达自己已经整理/裁剪过歌词的熟歌；**不挤占在线分页结果数**。
  - **在线主结果区（`items`）**：调用 B 站 WBI 搜索接口（默认 `tid = 3` 音乐区，支持用户切换全站或音乐细分分区），真实透传 `page` 并读取上游 `numResults` / `numPages` 计算 `has_more`。
  - **智能零结果/少结果保护**：若用户未主动锁定“仅音乐区”，且默认音乐区第 1 页有效音乐结果 `< 3` 条（常见于冷门纯音乐、独立乐队、影视原声被投稿在影视/游戏/动画区），返回提示标识 `suggest_expand_all_zones = true`（或在满足限流预算时自动补充一次全站召回并标注来源分区），前端提供一键“扩展至全站搜索”。
- **`scope = "music_zone"`**：严格限定 B 站音乐区（`tid = 3` 或细分分区 `28` 原创 / `31` 翻唱 / `29` 现场 / `59` 演奏 / `30` VOCALOID / `193` MV / `130` 音乐综合）。
- **`scope = "local"`**：仅检索本地 SQLite 曲库 + 已离线同步的认证版权厂牌曲库，按相关度分页返回；**在离线或上游 429 冷却期间，前端也支持一键切入该视图**。

### 5.2 标题清洗、版本提取与字段分离

现网 `clean_bili_title` 直接删除了括号里的 `Live`、`翻唱`、`MV`、`纯享` 等字样，导致搜索页里用户根本分不清哪条是原唱、哪条是翻唱。重构后的解析器遵循“**先提取标签，再清洗标题，最后分离歌手与 UP 主**”三步法：

1. **提取版本与属性标签（`version_tags`）**：在剥离噪声前识别以下结构化标签（按枚举返回，前端以轻量徽标渲染）：
   - `official_mv`（官方 MV / Official Music Video / 官方音源）
   - `live`（现场 / Live / 演唱会 / 音乐节 / 音综现场 / 歌回）
   - `cover`（翻唱 / Cover / 弹唱 / 吉他弹唱）
   - `instrumental`（纯音乐 / 伴奏 / 消音 / 钢琴版 / 演奏）
   - `remix`（Remix / DJ / 变速 / 0.8x / Nightcore / 串烧）
   - `compilation`（合集 / 歌单 / 循环 / 1小时 / 完整专辑）
   - `non_music_noise`（教学 / 教程 / 扒谱 / Reaction / 解说 / 鬼畜 / 盘点 / 预告 / 花絮 / 采访 / 广告）
2. **提取干净曲名与可靠歌手**：
   - 支持 `《曲名》`、`「曲名」`、`歌手 - 曲名`、`曲名 - 歌手`、`歌手《曲名》` 等常见 B 站命名格式；剥离画质/营销后缀（`4K`、`60帧`、`Hi-Res`、`无损`、`戴耳机`、`听哭`、`#话题` 等）。
   - **歌手可靠性校验（`artist_reliable: bool`）**：
     - 识别结果若命中认证唱片公司名称列表（如“索尼音乐中国”、“杰威尔音乐”等）或通用搬运号模板，视为**非歌手名**，回退为 `artist = ""`（`artist_reliable = false`）。
     - 前端展示规则：`artist_reliable == true` 时主副栏展示 `歌手 · UP主`（两者相同时去重）；`artist_reliable == false` 时明确标注 `UP: <uploader>`，不再误导用户。
3. **保留原始展示上下文**：
   - `SearchResultItem` 除内嵌 `track: Track` 外，单独携带 `uploader`、`uploader_mid`、`is_verified_label`、`verified_label_name`、`play_count`、`tid`、`version_tags`、`part_count`（已知时）、`in_library`、`rank_score`、`rank_badges`（如 `官方厂牌`、`在曲库中`、`多P`、`高音质线索`）。

### 5.3 音乐化相关性重排算法（`order = "smart"`）

仅当排序模式为 **综合推荐（`smart`，默认）** 时执行音乐化重排；当用户主动切换为 `click`（播放最多）、`pubdate`（最新发布）、`stow`（收藏最多）时，**严格尊重所选维度顺序**，仅执行字段清洗、状态回填与极低噪提示，不破坏用户对“最新/最热”的预期。

#### 查询意图自适应豁免（关键防误伤机制）

在打分前先对规范化后的查询词 `Q` 做**用户意图检测**：
- 若 `Q` 明确包含 `翻唱` / `cover` → 本次搜索允许翻唱，翻唱项由减分转为 `+10` 加分；
- 若 `Q` 明确包含 `live` / `现场` / `演唱会` → 现场版加 `+10` 分，放宽时长上限至 `20 分钟`；
- 若 `Q` 明确包含 `伴奏` / `纯音乐` / `钢琴` / `演奏` → 豁免伴奏/演奏降权并加 `+10` 分；
- 若 `Q` 明确包含 `教学` / `扒谱` / `remix` / `dj` / `合集` / `歌回` → 豁免对应黑名单惩罚，让用户搜什么就给什么。

#### 100 分制可解释重排公式（与 `lemusic-importer` 共享内核）

对文本统一做 **Unicode NFKC + 小写折叠 + 繁简映射（常用音乐字表）+ 标点/空白去噪** 后，按以下六个维度计算综合分（总分钳位在 `[0, 100]`）：

| 维度 | 分值区间 | 计算规则 |
| :--- | :---: | :--- |
| **1. 文本相关性** | `0 ~ 40` | • 清洗后 `title` 精确等于查询词：`+40`<br>• `title` 完整包含查询词（去除空格后亦支持，解决 `周杰伦晴天` 无空格问题）：`+32`<br>• 按词元切分（空白/中英边界切分）全部命中 `title + artist + uploader`：`+28`<br>• 部分词元命中：按字符/词元覆盖率线性给分 `0 ~ 24`<br>• **强硬门控**：若词元覆盖率 `< 0.5`，无论来源多官方，均不得进入高优提权档。 |
| **2. 认证厂牌与分区权威度** | `0 ~ 22` | • **已核验固定 MID 的官方唱片公司账号**（单一真相源，**0 永不匹配，严禁仅靠用户名冒充**）且文本相关性 `>= 28` 且无 `non_music_noise` 标签且时长处于 `75s ~ 660s`：`+15`（标注 `官方厂牌`）<br>• B 站音乐分区（`is_bili_music_tid(tid)`）：`+7`（其中 MV 区 `193` / 原创 `28` 优先于综合区） |
| **3. 版本与音乐性匹配** | `-35 ~ +18` | • 含官方/无损/纯享/完整版线索（`official mv`、`无损`、`纯享`、`hi-res`、`flac`、`官方音源`）：`+8`<br>• 默认搜歌（未指定翻唱/Live/伴奏）：原曲/MV `+8`；Live `-2`；Cover `-10`；Remix/变速 `-12`；伴奏 `-22`<br>• 命中 `non_music_noise`（预告、花絮、访谈、教学、鬼畜、Reaction、广告、巡演开票等，且未被查询意图豁免）：**`-35`**（直接沉底） |
| **4. 时长合理性** | `-18 ~ +12` | • 常规单曲时长 `90s ~ 450s`：`+12`<br>• 可接受范围 `60s ~ 660s`：`+6`<br>• 极短切片 `< 35s`（大概率预告/短视频片段）：`-18`<br>• 超长视频 `> 1200s`（20 分钟以上合集/直播录像，未搜合集/歌回时）：`-12` |
| **5. 热度平滑项** | `0 ~ 6` | `min(6.0, log10(play_count + 1) * 0.85)` —— 用对数压缩，避免千万播放的鬼畜或老搬运压死几万播放的官方正版。 |
| **6. 本地曲库与反馈信号** | `-20 ~ +4` | • 已在用户“我喜欢”或歌单中：`+4`（标注 `在曲库中`）<br>• 用户曾点过“不再推荐这首歌”：主动搜索**绝不删除隐藏**（尊重用户主动查找权），仅适度降低排位 `-6` 并展示灰色提示；避免“我搜都搜不到”的困惑。 |

**确定性平分决胜（Tie-Breaker）**：分数差在 `0.01` 内时，依次按 `is_verified_label desc -> is_bili_music_tid desc -> play_count desc -> bvid asc` 稳定排序，确保相同响应每次排序完全一致。

### 5.4 去重与同曲版本折叠

1. **P0 必做（严格源去重）**：按 `bvid`（或 `bvid:part_index`）跨分页严格去重，防止翻页加载更多时出现重复条目。
2. **P1 增强（轻量同曲聚合）**：当列表内出现多条 `(normalized_title, normalized_primary_artist)` 高度一致且时长差 `<= 15s` 的视频时，保留得分最高的一条为主项，将其余搬运/备选版本收入 `alternatives: Vec<SearchResultItem>`（前端折叠显示“另有 N 个版本/音源”），既保持列表清爽，又方便用户一键换源试听。

### 5.5 本地状态回填（Hydration）

无论结果来自关键词搜索、BV 解析还是收藏夹展开，在返回给调用方前，统一执行一次本地 SQLite 批量回填（单次 `IN (...)` 查询，耗时 `< 2ms`）：
- 回填 `track.is_liked`（准确点亮爱心，不再恒为 `false`）；
- 若本地已存该 `track.id`，合并已解析的 `cid`、`quality_tier`、`trim_start_ms`、`trim_end_ms`、`analysis_status`、`analysis_method`、`lyric_offset_ms`，以及当 `is_user_edited == true` 时保留用户手动修正后的 `title` / `artist` / `album`；
- 附带 `in_library: bool` 与 `playlist_count: u32`，让用户一眼认出哪些歌已经收进歌单。

---

## 6. 统一数据结构与接口契约

### 6.1 核心领域模型（Rust / TypeScript 对齐）

```rust
// crates/lemusic-domain/src/search.rs (拟新增)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    #[default]
    All,        // 本地前置命中 + B 站搜索（默认音乐区，少结果提示扩全站）
    MusicZone,  // 仅 B 站音乐区（支持细分 tid）
    AllZones,   // B 站全站视频
    Local,      // 仅本地曲库与离线厂牌索引
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchSort {
    #[default]
    Smart,      // 音乐化综合重排（基于 totalrank 召回）
    PlayCount,  // 播放最多（click）
    Latest,     // 最新发布（pubdate）
    Favorites,  // 最多收藏（stow）
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchVersionFilter {
    #[default]
    All,
    OriginalOnly, // 优先原版 / MV，隐藏翻唱与伴奏
    Live,
    Cover,
    Instrumental,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchIntent {
    Keyword,
    BiliVideo,
    BiliFav,
    BiliSpace,
    ExternalPlaylistHint,
    LocalLibrary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionTag {
    OfficialMv,
    Live,
    Cover,
    Instrumental,
    Remix,
    Compilation,
    MultiPart,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
    #[serde(default)]
    pub scope: SearchScope,
    #[serde(default)]
    pub tid: Option<u32>,                // 可选音乐细分分区: 3/28/29/30/31/59/193
    #[serde(default)]
    pub sort: SearchSort,
    #[serde(default)]
    pub version: SearchVersionFilter,
    #[serde(default = "default_page")]
    pub page: u32,                       // 1..=50
    #[serde(default = "default_page_size")]
    pub page_size: u32,                  // 默认 20
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResultItem {
    pub track: Track,                    // 已完成清洗与本地状态回填
    pub uploader: String,                // 原始投稿 UP 主名（永不丢弃）
    pub uploader_mid: u64,
    pub artist_reliable: bool,           // false 时前端标注 "UP: <uploader>"
    pub is_verified_label: bool,         // 严格按已核验 MID 匹配
    pub play_count: u64,
    pub tid: u32,
    pub part_count: Option<u32>,         // 多 P 已知时返回，用于原地展开
    pub version_tags: Vec<VersionTag>,
    pub in_library: bool,                // 是否已在本地曲库/歌单中
    pub rank_score: f32,
    pub badges: Vec<String>,             // 如 ["官方厂牌", "MV", "在曲库中"]
    #[serde(default)]
    pub alternatives: Vec<SearchResultItem>, // P1: 同曲折叠候选
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchDegradeInfo {
    pub reason: String,                  // "rate_limited" | "network_error" | "offline"
    pub message: String,
    pub retry_after_sec: Option<u64>,
    pub fallback_to_local: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub normalized_query: String,
    pub intent: SearchIntent,
    pub scope: SearchScope,
    pub sort: SearchSort,
    pub page: u32,
    pub page_size: u32,
    pub total_estimate: Option<u64>,
    pub has_more: bool,
    pub local_matches: Vec<SearchResultItem>, // 仅 page=1 返回的本地曲库快速命中
    pub items: Vec<SearchResultItem>,
    pub highlight_part: Option<u32>,          // 解析含 ?p=N 视频链接时定位分 P
    pub collection_title: Option<String>,     // 收藏夹/多P视频/UP主标题
    pub collection_ref: Option<String>,       // 如 fid / bvid，便于“一键整夹导入”
    pub external_platform: Option<String>,    // 外部歌单链接嗅探出的平台名
    pub suggest_expand_all_zones: bool,       // 音乐区结果稀少时提示扩全站
    pub degrade: Option<SearchDegradeInfo>,   // 触发限流/异常降级本地时的结构化说明
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchSuggestion {
    pub kind: String,                    // "local_track" | "local_artist" | "keyword" | "intent_link"
    pub text: String,
    pub subtext: Option<String>,
    pub track: Option<Track>,            // local_track 类型支持点击直接播放
}
```

### 6.2 HTTP REST 与 Tauri IPC 接口定义

所有多端统一通过 `CoreTransport` 调用以下 3 个核心接口（桌面 Tauri IPC 与 Web HTTP 保持完全同构）：

| 接口（HTTP REST） | 对应 Tauri IPC | 参数与返回约定 |
| :--- | :--- | :--- |
| **`GET /api/v1/search`** | `search_music(req)` | 查询参数：`q`（必填，`1..=120` 字符）、`scope`（默认 `all`）、`tid`（可选）、`sort`（默认 `smart`）、`version`（默认 `all`）、`page`（`1..=50`）。<br>返回 `SearchResponse`。<br>**兼容过渡期**：若旧客户端仅传 `music_only=true/false` 与 `order=totalrank`，后端自动映射到新字段，保证平滑升级。 |
| **`GET /api/v1/search/suggest`** | `search_suggest(q)` | 查询参数：`q`（`1..=80` 字符）。<br>返回 `Vec<SearchSuggestion>`：最多 3 条本地曲库直达项 + 最多 1 条链接意图快捷提示 + 最多 6 条在线搜索联想词（来自无 Cookie 的 `public_client` 请求，上游失败时静默只返回本地联想，绝不抛错打扰输入）。 |
| **`GET /api/v1/videos/{bvid}/tracks`** | `expand_video_tracks(bvid)` | 路径参数：`bvid`（严格校验 `^BV[0-9A-Za-z]{10}$`）。<br>返回该视频全部已完成本地状态回填的分 P `Vec<Track>`，供搜索结果原地展开多 P 选集、单 P 试听或全集入队。 |

**错误码统一约定**（与 `docs/LeMusic-Web.md` 第 4.2 节对齐）：
- `400 Bad Request`：空查询、超长查询、非法 `bvid` 格式、非白名单短链或无法解析的链接。
- `404 Not Found`：视频已失效、私密收藏夹无权限或不存在。
- `429 Too Many Requests`：触发上游风控（响应体携带 `retry_after_sec`，且在线搜索在可能时返回 `200 OK` + `degrade.fallback_to_local = true` 与本地命中结果，而非直接白屏报错）。
- `502 / 504`：上游网络异常或超时；严禁透出原始 Cookie、签名地址或内部堆栈。

---

## 7. 前端多端交互与状态机设计

### 7.1 彻底修复状态与路由缺陷

1. **草稿与提交态分离（修复 `router.ts` 历史栈污染）**：
   - `searchDraft: Ref<string>`：绑定到 PC 顶栏与手机搜索页输入框的 `v-model`，打字时只触发本地过滤与 250ms 防抖联想，**绝不修改 URL**。
   - `committedQuery: Ref<string>`：仅在按下回车、点击搜索按钮、点击历史/联想词、或浏览器 `popstate` 恢复 `/search?q=...` 时更新，并同步 `history.pushState`。
   - URL 完整编码关键筛选态：`/search?q=晴天&scope=all&sort=smart`（默认参数省略），刷新页面或分享链接可完整恢复搜索视图。
2. **请求并发控制（防乱序覆盖）**：
   - 在 `appStore` 中维护单调递增 `searchSeq` 与当前 `AbortController`。
   - 每次新发起搜索（更换关键词、切换排序/范围/版本筛选）时：递增 `searchSeq`、立即 `abort()` 上一个未完成的 HTTP 请求、重置 `page = 1`。
   - 翻页加载更多（`loadMoreSearch()`）时：锁定 `loadingMore`，仅当返回的 `seq === searchSeq` 时才追加并按 `track.id` 去重。
   - 联想请求维护独立的 `suggestSeq` + 250ms 防抖，输入框失焦或已提交搜索后丢弃迟到的联想响应。

### 7.2 本机搜索历史与输入联想

- **本机搜索历史（严格本地存储）**：
  - 存入当前设备 `localStorage`（Key: `lemusic_search_history_v1`，上限 20 条，按最近使用时间倒序，重复提交自动置顶）。
  - 仅保存关键词与简短标题（避免把很长的原始链接整段塞入历史胶囊；BV/收藏夹可存为格式化短签）。
  - 支持单条删除（`×`）与“清空历史”。遵循 `docs/LeMusic-Account-Sync.md` 边界：**不同步到账号云端服务**。
- **聚焦下拉（PC / 桌面端）与搜索空态页（手机 PWA）**：
  - **未输入内容时**：展示“最近搜索”历史胶囊 + “支持粘贴 BV 号 / B 站链接 / 外部歌单链接”轻量提示条 + 可选本地最常听歌手快捷词（来自本地 `tasteSummary.top_artists`，纯本机计算，无需额外请求）。
  - **输入内容时**：实时展示分组联想列表：
    1. **本地曲库直达**（带封面与播放图标，点一下直接播，无需再等在线搜索）；
    2. **链接意图识别条**（若检测到粘贴了 BV 号/短链/外部歌单链接，顶部高亮展示“解析视频 BV1... / 前往跨平台导入”）；
    3. **关键词补全建议**（点击直接发起搜索，支持键盘 `↑ / ↓ / Enter / Esc` 操作）。

### 7.3 PC 桌面端 vs 手机端适配规范

| 交互点 | PC 网页 & Windows 桌面端 (`>= 768px`) | 手机网页 / PWA (`< 768px`) |
| :--- | :--- | :--- |
| **搜索入口与快捷键** | 顶栏常驻圆角胶囊搜索框（含右侧一键清空 `×` 按钮）；输入框外按 `Ctrl+K` 或 `/` 自动聚焦并全选；`Esc` 收起联想下拉 | 底部 4 Tab「搜索」进入独立搜索页并自动聚焦输入框；输入框使用 `type="search"` + `enterkeyhint="search"`，键盘回车即搜；带清晰清空按钮 |
| **筛选与排序栏** | 结果标题下方一行紧凑工具条：`[全部 / 仅音乐区 / 仅本地]` 分段器 + `[综合 / 播放最多 / 最新发布 / 收藏最多]` 排序胶囊 + `[全部版本 / 原版 / Live / 翻唱 / 伴奏]` 过滤 + 「播放全部」 | 横向可滑动筛选胶囊条（隐藏滚动条），所有筛选芯片最小触控高度 `36px~44px`，关键操作单手拇指可达 |
| **结果列表展示** | 复用 12 列曲目表格，升级列信息：歌曲名（安全关键词高亮）+ 版本/官方/在曲库徽标 + 多 P 展开按钮；歌手列区分「歌手」与「`UP:` 标识」；来源列显示分区/播放量；保留双击播放与悬停快捷操作 | 单列触控卡片（`min-h-[64px]`）：封面 + 曲名与轻量徽标 + 副标题（歌手或 `UP:` · 播放量 · 时长）+ 实时准确的爱心按钮 + `⋯` 拉起底部 `TrackActionSheet` |
| **本地曲库命中区** | 若 `local_matches` 非空，在在线列表顶部展示可折叠的「你的曲库中已有 N 首」精简卡片条，点击即播 | 顶部横向或紧凑 2–3 行展示「曲库中已有」，避免把在线结果顶出首屏 |
| **多 P 视频原地展开** | 点击行内「查看分 P / 展开选集」徽标，在列表下方平滑展开分 P 子列表（支持单 P 播放、收藏或整集入队） | 点击多 P 徽标拉起底部半屏 Bottom Sheet 展示分 P 列表 |
| **分页与加载状态** | 首次加载展示 6 行骨架屏（Skeleton）；列表底部提供「加载更多（已加载 X / 约 Y 条）」按钮，支持滚动接近底部自动触发 | 首次加载展示卡片骨架屏；触底自动加载更多，加载失败提供原地「点击重试」 |

### 7.4 分级空态与异常恢复

绝不把所有异常都糊成一句“暂无曲目”：

| 场景 | 界面呈现与可执行操作 |
| :--- | :--- |
| **音乐区 0 结果或 `< 3` 条** | 明确提示“音乐区匹配较少”，提供主按钮 **「在全站重新搜索」**，点击直接切 `scope = all_zones` 重搜。 |
| **全站 0 结果** | 提示“未找到与 `xxx` 相关的歌曲”，给出可点击建议：去掉多余标点/版本词、切换到「仅本地曲库」、或「粘贴 BV 号直接解析」。 |
| **触发上游风控（`429` / `-412` / `-352`）** | 顶部显示温和提示横幅（展示建议等待秒数 + 「扫码登录提升稳定性」按钮 + 「重试」按钮），**下方照常渲染本次命中的本地曲库结果**，不中断听歌。 |
| **粘贴外部歌单链接** | 展示专属引导卡片：“识别到网易云/QQ/Spotify 歌单链接”，一键携带链接跳转「跨平台歌单导入工作台」。 |
| **网络超时 / 离线** | 显示离线提示 + 「仅搜索本地曲库」快捷切换 + 「重新加载」按钮。 |

> [!CAUTION]
> **防 XSS 渲染红线**：B 站搜索接口原始标题中包含 `<em class="keyword">...</em>` 标签。后端必须继续执行纯文本剥离（`strip_html_tags`），前端高亮关键词时**禁止使用 `v-html`**，必须将文本拆分为纯文本片段数组后用 Vue 模板 `<span>` 安全渲染。

---

## 8. 播放队列、推荐联动与隐私边界

### 8.1 搜索结果播放与推荐信号修正

1. **队列构建规则**：
   - 点击单条搜索结果：默认以**当前可见且已加载的在线搜索结果列表**（或点击本地命中区时以本地命中列表）建立播放队列，从选中曲目开始播放；翻页加载更多时**不打断当前播放队列**。
   - 点击多 P 展开后的某一分 P：以该视频的全部分 P 建立队列，从选中分 P 开始播放。
   - 点击顶部「播放全部」：从第 1 首开始播放，队列来源与单行点击一致。
2. **修复 `PlaySearchResult` 推荐画像污染**（严格对齐 [LeMusic-Recommendation.md](./LeMusic-Recommendation.md) 第 5.1 节）：
   - 废除“刚点下搜索结果就立即以 `listen_ms = 0` 写入 `PlayEventType::SearchPlay`”的旧逻辑。
   - 改为在播放上下文中记录当前曲目的起播来源 `play_origin = Search`（不记录搜索词本身）。
   - 当且仅当该曲目实际有效播放时长 `>= 30s` 且有效音频覆盖率 `>= 50%` 时，在结算完播/切歌事件时叠加 `SearchPlay` 正向信号；若起播失败、音源失效、或 10 秒内即切走，绝不记入高意向加权。

### 8.2 隐私与凭据安全边界

| 数据 / 请求 | 归属与隔离规则 |
| :--- | :--- |
| **搜索词与搜索历史** | 仅存当前设备本机（浏览器 `localStorage` / 桌面本地状态），**绝不上传至个人账号同步服务**，也不向第三方歌词/识曲服务发送。 |
| **B 站凭据（`SESSDATA` / `bili_jct`）** | 仅用于 `assert_bili_host` 域名白名单内的 B 站核心接口（`api.bilibili.com` / `passport.bilibili.com`）；搜索联想等公开辅助接口强制使用零 Cookie 的 `public_client`。 |
| **用户输入链接防 SSRF** | 仅允许识别白名单格式与 `b23.tv` 短链；后端永远不对用户提交的任意域名发起 HTTP 请求。 |
| **与未来纯设备端架构兼容** | 保持 `lemusic-search` 纯计算特性（不依赖数据库或 HTTP 客户端，仅消费候选数组与本地快照），未来若按 [LeMusic-Account-Sync.md](./LeMusic-Account-Sync.md) 推进浏览器端 WASM 化，可直接编译复用同一套重排与清洗逻辑。 |

---

## 9. 抗风控、缓存与性能工程设计

### 9.1 前后台分级调度与全局熔断

当前 `BiliProvider` 中，后台推荐曲库同步（每 10 分钟定时任务）、批量歌单导入（每首 1–2 次搜索）与用户前台实时搜索共用同一把 `rate_gate` 锁，极易造成用户搜一首歌却被后台任务卡住，或后台批量请求触发 `-412` 连累前台搜索不可用。

重构方案如下：

1. **双优先级调度通道**：
   - **高优交互通道**（用户主动搜索、视频展开、音频流解析）：最小间隔 `250ms`，随时优先获取请求槽位。
   - **低优后台通道**（推荐曲库补全、跨平台歌单批量导入）：最小间隔 `1000ms`；每当高优通道在最近 `3 秒` 内有活跃请求时，后台通道自动礼让等待，绝不抢占用户交互预算。
2. **共享风控熔断器（Rate-Limit Cooldown）**：
   - 捕获 HTTP `412`/`429` 或业务码 `-412`/`-352`/`-509` 时，记录全局熔断截止时间 `cooldown_until`（前台搜索冷却 `30s` 起步，后台同步沿用 `1800s` 独立退避，互不把长冷却误伤到前台）。
   - 熔断期间收到新的在线搜索请求，直接返回 `degrade = { reason: "rate_limited", retry_after_sec, fallback_to_local: true }` + 本地曲库命中结果，不再继续向上游发请求加剧封禁。
3. **WBI 签名自愈**：
   - 当 `bili_get_wbi` 收到疑似 WBI 签名失效错误（如 `-403` 或非法请求码且当前 Key 已缓存超过 60 秒）时，自动清空 `wbi_keys` 重新拉取 `/x/web-interface/nav` 并重试 1 次。

### 9.2 多级缓存与并发合并（Singleflight）

在 `LeMusicCore` 内维护轻量内存缓存（零额外基础设施依赖）：

| 缓存层 | Cache Key | TTL | 容量上限 | 作用 |
| :--- | :--- | :---: | :---: | :--- |
| **搜索结果缓存** | `(norm_query, scope, tid, sort_raw, page, is_logged_in)` | 5 分钟 | 100 项（LRU） | 切回搜索页、浏览器前进后退、切本地版本筛选时 0 网络请求；重排与本地状态回填仍在命中后实时叠加，保证收藏态最新。 |
| **搜索联想缓存** | `norm_prefix` | 10 分钟 | 200 项（LRU） | 退格修改关键词时秒级响应，大幅降低联想接口 QPS。 |
| **视频详情/分 P 缓存** | `bvid` | 15 分钟 | 120 项（LRU） | 多 P 原地展开与后续立即播放复用 `cid` 与分 P 元数据，省去重复 `view` 请求。 |
| **Singleflight 请求合并** | 同搜索/联想 Key | 请求周期内 | — | 防止双击回车、多窗口同搜或快速反复切换导致并发发出完全相同的上游请求。 |

### 9.3 性能目标

| 指标 | 目标值 |
| :--- | :--- |
| 本地曲库检索 + 本地联想（P95） | `< 30 ms` |
| 缓存命中搜索响应（P95） | `< 15 ms` |
| 在线关键词搜索端到端响应（P95） | `< 800 ms` |
| 标题清洗 + 20 条结果重排 + 本地状态回填（CPU 耗时） | `< 5 ms`（正则全部 `OnceLock` 预编译） |

---

## 10. 分阶段实施路线与验收清单

### 10.1 实施里程碑

| 阶段 | 核心交付范围 | 依赖与风险控制 |
| :--- | :--- | :--- |
| **Phase 1 · P0 契约升级与缺陷修复** | 1. 抽出统一认证厂牌表与 `lemusic-search` 基础模块（意图路由 + 规范化 + `OnceLock` 标题/版本清洗 + 100 分制重排）。<br>2. 升级 `GET /api/v1/search` 与 Tauri `search_music` 返回 `SearchResponse`（含真实分页 `page`/`has_more`、排序 `smart/click/pubdate/stow`、范围切换、本地状态回填 `is_liked`）。<br>3. 修复短链分享口令提取与逐跳白名单校验、BV 规范化、`av` / `ml` 识别、外部歌单链接引导。<br>4. 修复前端 `router.ts` 历史栈污染 Bug、增加 `searchSeq` + `AbortController` 防竞态、修正 `SearchPlay` 写入时机。<br>5. 落地基础 TTL 缓存、分页加载更多与分级错误/风控降级 UI。 | 保留旧参数映射兼容，优先补齐 Rust 单元测试与 HTTP 集成测试，确保桌面端与 Web 端零回归。 |
| **Phase 2 · P1 完整听歌搜索体验** | 1. 上线本机搜索历史、聚焦联想面板（本地曲库直达 + 在线联想词）、`Ctrl+K`/`/` 快捷键与安全关键词高亮。<br>2. 上线本地曲库 FTS/归一化检索与 `local_matches` 融合展示，离线/限流可无缝切「仅本地」。<br>3. 上线 `GET /api/v1/videos/{bvid}/tracks` 与搜索结果中多 P 视频原地展开分 P。<br>4. 上线前后台双优先级限流调度与 WBI 自动刷新重试；支持版本快筛（原版 / Live / 翻唱 / 伴奏）与音乐细分分区切换。 | 联想接口严格走无 Cookie `public_client`，上游失败静默降级为纯本地联想，绝不阻塞输入体验。 |
| **Phase 3 · P2 聚合进阶与生态扩展** | 1. 上线同曲多源版本折叠（`alternatives`）与一键换源试听。<br>2. 支持 UP 主主页链接与合集/系列（Season/Series）解析浏览。<br>3. 若后续落地 [LeMusic-Account-Sync.md](./LeMusic-Account-Sync.md) 的设备直连/WASM 路线，将 `lemusic-search` 纯计算部分与推荐引擎一同编译导出，实现零分叉多端复用。 | 聚合折叠需基于严格时长与歌手校验，宁可不折叠也不错并不同歌曲。 |

### 10.2 发布前必测验收清单

#### 单元与集成测试（Rust）
- [ ] **意图识别矩阵**：覆盖标准 `BV`、小写 `bv` 前缀、`av` 号、含中文文案的 `b23.tv` 口令、非 B 站跳转短链拦截（SSRF 拒绝）、`favlist`/`fid=`/纯 `ml` 收藏夹、网易云/QQ/Spotify 歌单链接提示、普通关键词、空串与超长截断。
- [ ] **音乐化重排用例**：
  - 搜 `周杰伦晴天`（无空格）与 `周杰伦 晴天` 均优先排出原版/官方 MV，压低吉他教学、鬼畜、20 秒预告片（即使该预告片由官方唱片公司发布）。
  - 搜 `晴天 吉他教学` 或 `晴天 翻唱` 时，教学/翻唱自动豁免降权并排到前列。
  - 未核验 MID（`mid = 0`）或冒名用户名绝不命中 `is_verified_label`。
- [ ] **标题与字段分离**：验证 `【4K Hi-Res】周杰伦《晴天》Live 现场版` 正确拆出 `title = "晴天"`、`artist = "周杰伦"`、`version_tags = [Live]`；唱片公司账号无法提取歌手时 `artist_reliable = false`，不把公司名当歌手。
- [ ] **本地状态回填**：已收藏曲目在搜索结果中 `is_liked == true`；已人工改名/AI 裁剪的曲目在搜索结果中保留最新元数据。
- [ ] **限流与缓存**：相同查询 5 分钟内命中缓存不触发第二次上游请求；上游返回 `429`/`-412` 时正确返回 `degrade` 信息并附带本地命中结果。

#### 多端交互与回归测试（Desktop / PC Web / Mobile PWA）
- [ ] **防历史栈污染**：在 Web 搜索页连续输入 10 个字符并回车后，按 1 次浏览器返回键即回到上一页面（而非逐字回退）。
- [ ] **并发防竞态**：模拟第 1 次搜索延迟 2 秒、第 2 次搜索延迟 200ms，页面最终稳定展示第 2 次查询结果且加载态正确结束。
- [ ] **真实分页与去重**：连续翻页 3 页，结果持续追加且无重复 `bvid`，筛选条件切换后正确回到第 1 页。
- [ ] **播放与推荐联动**：搜索结果中点击试听 5 秒立刻切走，验证 `play_events` 中**不产生** `SearchPlay` 高权重记录；有效收听满 30 秒且覆盖率 `>= 50%` 后正常计入。
- [ ] **双端布局验收**：在 `390 × 844`（手机竖屏）、`768 × 1024`（平板）、`1440 × 900`（PC/桌面）验证搜索历史、联想下拉、筛选胶囊、多 P 展开与长标题截断均无遮挡与横向溢出，无 `v-html` XSS 风险。
