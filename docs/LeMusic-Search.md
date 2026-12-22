# LeMusic 搜索系统重构设计方案

**方案稿 v2.1 · 2026-12-21**　适用范围为 Windows 桌面端、PC Web、手机 Web / PWA 与 Headless CLI。本文基于当前工程实现（`feat/web-player@62ada84`）进行全面诊断，重点解决**“搜歌手结果不准、混杂合集/AI 翻唱/教学/乐评”**、**“歌名与歌手展示经常错误或写反”**，以及分页、缓存、并发竞态与抗风控等核心问题。本文档不直接修改现有运行代码，供评审确认后按阶段实施。

关联文档：[LeMusic项目书.md](../LeMusic项目书.md) · [多端架构设计文档.md](./多端架构设计文档.md) · [LeMusic-Recommendation.md](./LeMusic-Recommendation.md) · [LeMusic-Web.md](./LeMusic-Web.md) · [LeMusic-Account-Sync.md](./LeMusic-Account-Sync.md)

---

## 1. 核心痛点与重构目标

LeMusic 的定位是**面向听歌场景的多端音乐播放器**，而不是一个套壳的 B 站视频搜索框。

在当前版本中，搜索采用的是最原始的**“把用户输入直接丢给 B 站视频搜索 → 再用简单正则硬猜歌名和歌手”**路径。这套路径在真实听歌场景下暴露出两大最影响体验的根本缺陷，外加一系列交互与工程问题：

1. **搜歌手（如“周杰伦 / 陈奕迅 / 邓紫棋 / 林俊杰 / YOASOBI”）结果极不准确**：
   - B 站视频搜索本质是“内容相关性 + 视频热度”，而不是“歌手作品目录”。直接搜一个歌手名，前 20 条充斥着**两小时串烧合集、AI 翻唱（AI周杰伦/RVC）、吉他教学、乐评盘点、演唱会 Vlog、饭拍、甚至蹭歌手名的模仿视频**；同一首热门歌的不同搬运还反复占坑，真正想听的歌手代表作单曲反而找不全。
2. **歌名与歌手展示经常不准确（甚至写反或残缺）**：
   - B 站视频标题是非结构化自由文本，而现网 `clean_bili_title` 存在多项硬伤：含噪声词的方括号被整块删光导致歌名消失、`歌名 - 歌手` 被一律按 `歌手 - 歌名` 拆反、杰威尔/相信音乐常见的 `周杰伦【晴天】Official MV` 模板无法识别、非书名号标题的 `Official MV / 4K / 纯享版` 尾部后缀残留、唱片公司或搬运号被直接填进“歌手”栏。
3. **搜索基础设施薄弱**：
   - 前端写死第 1 页与默认排序，无法翻页和切排序；已收藏的歌曲爱心显示灰色；多 P 视频无法原地展开；Web 端每敲一个字就污染浏览器历史栈；无并发防竞态、无搜索历史与联想、无结果缓存、前后台共用一把限流锁。

为此，本方案确立五条核心设计原则：

1. **“标准音乐目录 + B 站直搜”双轨融合**：默认用标准音乐曲库视角回答“搜歌手 / 搜歌曲”（歌名、歌手、专辑、代表作顺序 100% 准确，播放时按需精准绑定最佳 B 站音源并支持一键换源）；同时保留全面增强的「B 站直搜 / 翻唱与现场」轨道，覆盖翻唱 UP 主、歌回、二创、VOCALOID 与 BV/收藏夹链接解析。
2. **区分“搜歌手”与“搜单曲”意图**：搜歌手时展示歌手直达卡与去重后的原唱代表作单曲列表，严格过滤 AI 翻唱、合集串烧、教学与乐评；搜歌名或显式搜“Live / 翻唱 / 伴奏 / 教学”时则精准顺应意图，不误伤。
3. **歌名展示可信分级、来源透明不造假**：标准目录曲目使用规范元数据且不被正则覆写；B 站直搜结果使用重构后的 `TitleParser v2` 提取「曲名 / 歌手 / 版本徽标 / 原始 UP 主」，绝不把唱片公司或搬运号伪装成歌手，低置信度标题诚实标注并保留原标题可查。
4. **本地优先、离线可用、跨端契约一致**：所有检索优先结合本地曲库与离线认证厂牌库；桌面端、PC Web、手机 PWA、CLI 共用 `lemusic-core` 统一搜索契约与单一真相源，并反哺歌词匹配与歌单导入。
5. **抗风控、防竞态、护隐私**：浏览标准曲目零消耗 B 站搜索配额，仅在播放/入单时按需精准绑源并持久化映射缓存；前台搜索优先级高于后台任务；搜索词与搜索历史严格留在本机设备，绝不携带 B 站凭据请求第三方接口。

---

## 2. 当前实现深度诊断

以下诊断基于当前工作区实际代码逐层盘点：

| 维度 | 现网位置 | 现状与具体缺陷 | 重构决策 |
| :--- | :--- | :--- | :--- |
| **搜歌手召回失真** | `crates/lemusic-core/src/lib.rs` (`L802-L824`)<br>`crates/lemusic-provider/src/bili.rs` (`L900-L986`) | 仅拿歌手名调一次 `search_type=video&tids=3&order=totalrank`；不识别“搜歌手”意图，不查本地/认证厂牌曲库，未过滤 **AI 翻唱（AI/RVC/SVC）**、合集串烧、盘点乐评，不按曲名去重；唱片公司发的 20 秒预告片反而因硬置顶排第一。 | 引入**双轨融合搜索**：默认「歌曲/歌手」轨走标准音乐目录 + 按需精准绑源；「B 站直搜」轨增加歌手子意图识别、多路定向召回、AI 翻唱/合集强过滤与同曲去重。 |
| **歌名/歌手展示错误** | `crates/lemusic-recognizer/src/title_cleaner.rs` (`L4-L90`)<br>`crates/lemusic-core/src/lib.rs` (`L1903-L1936`) | 存在 **7 类典型解析灾难**（见第 6.1 节详细样例）：括号含噪声词时整块误删、`歌名 - 歌手` 拆反、`歌手【歌名】` 官标不识别、双书名号抓错专辑名、无空格连字符不切分、无书名号时不删尾部后缀、唱片公司/搬运号冒充歌手；且每次调用重复编译 5 个 `Regex`、吞掉 `Live/翻唱/MV` 版本信息。 | 轨道一直接采用标准曲库元数据；轨道二全面重写为 **`TitleParser v2`**（`OnceLock` 预编译、6 步解析、四层消歧、保留版本徽标与置信度、严格分离 `artist` 与 `uploader`）。 |
| **意图解析与链接提取** | `crates/lemusic-core/src/lib.rs` (`L769-L800`)<br>`crates/lemusic-provider/src/bili.rs` (`L543-L563`) | 仅识别 `BV`、`b23.tv`、`favlist`/`fid=`；不支持 `av`、纯 `ml` 收藏夹号、`?p=N` 分 P、UP 主主页/合集、外部歌单链接嗅探；带中文文案的 `b23.tv` 分享口令直接 `Url::parse` 报错；短链重定向未逐跳校验域名；小写 `bv` 前缀未规范化。 | 构建 **Smart Intent Router**：规范提取白名单标识、逐跳校验短链防 SSRF、识别外部歌单链接并引导至导入工作台。 |
| **厂牌白名单分裂** | `crates/lemusic-domain/src/models.rs` (`L314-L327`)<br>`crates/lemusic-recommender/src/catalog.rs` (`L5-L13`) | 认证厂牌表维护两份；`models.rs` 中 4 个未核验 MID 的厂牌仅凭用户名匹配，存在冒充风险；搜索置顶未排除非单曲/预告片。 | 统一单一真相源 `VerifiedLabelCatalog`（严格按已核验 MID 匹配，0 永不匹配），纳入 100 分制重排而非无条件硬置顶。 |
| **分页、排序与多 P** | `packages/app-state/src/appStore.ts` (`L395`)<br>`packages/ui-shared/src/components/MainContentViews.vue` (`L396-L447`) | 前端写死 `order="totalrank", page=1`；无分页加载、无排序与版本筛选；关键词搜出的多 P 专辑视频无标识也无法原地展开分 P。 | 升级结构化响应 `SearchResponse`（含 `has_more`、`total_estimate`），开放排序/筛选/分页与 `GET /api/v1/videos/{bvid}/tracks` 原地展开分 P。 |
| **本地曲库融合与状态回填** | `crates/lemusic-core/src/lib.rs` (`L1932`) | 不检索本地曲库；结果硬编码 `is_liked: false` 与 `AnalysisStatus::Pending`，**已收藏歌曲爱心显示灰色**，且丢失之前已完成的 AI 裁剪和人工修正元数据。 | 新增本地即时检索通道与返回前 SQLite 批量状态回填（Hydration），实时还原 `is_liked`、`cid`、裁剪区间与人工元数据。 |
| **前端路由、竞态与推荐信号** | `apps/web-app/src/router.ts` (`L97-L100`)<br>`packages/app-state/src/appStore.ts` (`L387-L404`)<br>`packages/playback-web/src/webAudioEngine.ts` (`L236-L245`) | 1. `router.ts` 监听输入框绑定的 `searchQuery`，每敲一个字就 `pushState`。<br>2. `runSearch` 无 `requestSeq` / `AbortController`，存在慢请求覆盖新结果竞态。<br>3. 点击搜索结果立即以 `listen_ms=0` 写入 `SearchPlay`（+5.0），点错秒切也污染推荐画像。 | 分离 `searchDraft` 与 `committedQuery`；引入 `searchSeq` + `AbortController`；仅在有效听满 `>= 30s` 且覆盖 `>= 50%` 时结算 `SearchPlay`。 |
| **限流与缓存** | `crates/lemusic-provider/src/bili.rs` (`L52, L183-L191`) | 搜索零缓存；前台搜索与后台曲库同步、批量导入共用单把 `rate_gate` 锁，互相阻塞；WBI Key 提前失效无自愈重试。 | 前后台双优先级调度 + 全局熔断 + 多级 TTL LRU 缓存 + Singleflight + `work_source_map` 持久化映射 + WBI 自愈重试。 |

---

## 3. 整体架构：双轨融合搜索模型

### 3.1 为什么必须采用“双轨融合”

单靠 B 站视频搜索去解决听歌需求，天生受限于视频站的 UGC 标题随意性和非单曲内容泛滥；而单靠标准音乐目录，又会失去 B 站独有的翻唱、Live、歌回、VOCALOID 和链接解析优势。

因此，新架构将搜索拆分为**互为补充、一键切换的两条轨道**，统一收口在 `lemusic-core`：

- **轨道一：「歌曲 / 歌手」（标准音乐模式，关键词默认入口）**
  - **怎么搜**：优先检索 **本地曲库 + 离线认证厂牌库**，并并行查询 **无 Cookie 公开音乐元数据目录**（iTunes Search API / 复用现有 `lyrics.rs` 的公开网易云、QQ 音乐曲目目录，支持设置页开关与 2 秒超时熔断降级）。
  - **展示什么**：**歌手直达卡片 + 100% 干净的标准单曲列表**（标准歌名、标准歌手、标准专辑、标准原曲时长、版本标签）。搜“周杰伦”出来的是《晴天》《七里香》《稻香》《夜曲》《青花瓷》……零串烧、零教学、零 AI 翻唱、歌名零误差。
  - **怎么播（按需精准绑源）**：浏览结果时**零消耗 B 站搜索配额**；用户点击播放时，先查本地曲库 / 认证厂牌库 / 持久化 `work_source_map` 缓存（命中则 **0 额外搜索秒播**），未命中时携带**精确标准歌名 + 主歌手 + 标准原曲时长**调用 100 分制音源匹配引擎，自动选出最佳 B 站高音质原版音源起播，并支持一键**「切换音源（Top 5 候选）」**。
- **轨道二：「B 站直搜 / 翻唱与现场」（UGC 直搜模式）**
  - **适用场景**：用户主动切 Tab、输入含 B 站特征词（`翻唱`/`歌回`/`VOCALOID`/`弹唱`/`BV号`/`收藏夹链接`）、或外部元数据目录不可用/用户关闭外部目录时自动接管。
  - **全面升级**：区分“搜歌手”与“搜歌名”子意图、针对搜歌手做 MV/官方定向补召回与 AI 翻唱/合集强过滤、接入全新的 **`TitleParser v2`** 彻底修正歌名/歌手展示、100 分制重排、原地展开多 P、批量回填本地收藏与识别状态。

### 3.2 端到端数据流

```mermaid
flowchart TB
    UI["多端搜索 UI (Desktop / PC Web / Mobile PWA / CLI)"]
    Draft["输入态: searchDraft + 本机历史 + 防抖联想"]
    Router["Smart Intent Router (链接/标识识别 + 关键词子意图分类)"]

    subgraph TrackA["轨道一: 标准音乐模式 (默认关键词入口)"]
        LocalCat["本地曲库 + 离线认证厂牌库 (< 20ms)"]
        ExtCat["无 Cookie 公开音乐目录 (iTunes / 公开曲库, 2s 熔断)"]
        WorkMerge["歌手聚合 + 标准单曲去重 + work_source_map 命中标记"]
        LazyBind["按需精准绑源 (点击播放/预解析下一首 -> 100分匹配 + Top5 换源)"]
    end

    subgraph TrackB["轨道二: B 站增强直搜 / 链接解析模式"]
        BiliCache["TTL LRU 缓存 + Singleflight + 高优调度器"]
        BiliApi["B 站 WBI 搜索 / MV 定向 / View / Fav"]
        TitleV2["TitleParser v2 (括号词级去噪 + 官标模板 + 四层消歧)"]
        Rerank["100 分制音乐重排 + AI翻唱/合集过滤 + 同曲折叠"]
    end

    Hydrate["本地状态批量回填 (is_liked / cid / AI裁剪 / 人工元数据)"]
    Resp["统一结构化响应 SearchResponse"]

    UI --> Draft
    Draft -- "提交查询 (searchSeq + AbortSignal)" --> Router
    Router -- "BV / AV / b23.tv / 收藏夹 / 显式UGC / 切换直搜" --> BiliCache
    Router -- "常规歌手/歌名关键词" --> LocalCat
    Router -- "常规歌手/歌名关键词" --> ExtCat
    LocalCat --> WorkMerge
    ExtCat -- "超时/关闭时自动降级" --> BiliCache
    ExtCat --> WorkMerge
    WorkMerge --> Hydrate
    BiliCache --> BiliApi --> TitleV2 --> Rerank --> Hydrate
    Hydrate --> Resp --> UI
    UI -. "播放待绑源标准曲目 / 切换音源" .-> LazyBind
    LazyBind --> BiliCache
```

### 3.3 模块职责边界

| 模块 | 职责与演进 |
| :--- | :--- |
| **`crates/lemusic-domain`** | 新增 `search.rs` 强类型契约：`SearchRequest`、`SearchResponse`、`SearchResultItem`、`ArtistCard`、`SearchMode`、`QueryKind`、`SearchIntent`、`VersionTag`、`TitleConfidence`、`SourceBindStatus`、`ResolvedSourceResult`、`VerifiedLabelCatalog`（单一认证厂牌真相源）。 |
| **`crates/lemusic-search`（新增）** | 100% 平台无关、纯计算搜索内核：负责 Smart Intent Router、关键词子意图分类、文本规范化（NFKC / 繁简 / 别名）、**`TitleParser v2`**、AI 翻唱与噪音过滤、100 分制音乐重排、歌手/单曲去重与折叠（同时供 `lemusic-importer` 复用，消除两套打分逻辑分叉）。 |
| **`crates/lemusic-provider`** | 1. 扩展 `BiliProvider`：支持 `av -> bv`、含中文口令的 `b23.tv` 提取与逐跳白名单校验、读取搜索总页数/总数、无 Cookie 联想词接口、前后台双优先级调度器、WBI 自愈重试。<br>2. 新增 `CatalogMetaProvider`（严格走无 Cookie `public_client`）：整合 iTunes Search API 与现有 `lyrics.rs` 公开元数据接口，提供标准歌手与标准单曲检索，内置 2 秒超时熔断与 10 分钟缓存。 |
| **`crates/lemusic-recognizer`** | `title_cleaner.rs` 委托/迁移至 `TitleParser v2`（`OnceLock` 预编译正则），保证搜索、歌单导入、推荐入库、端侧识别使用同一套高精度解析规则。 |
| **`crates/lemusic-storage`** | 新增：① 本地曲库与离线厂牌库检索 `search_local_tracks` / `search_local_artists`（支持 SQLite FTS5 或归一化索引）；② 批量状态回填 `hydrate_tracks`；③ 持久化标准曲目-音源绑定表 `work_source_map`（记忆高分绑定及用户手动换源选择）。 |
| **`crates/lemusic-core`** | 暴露统一入口 `search(req)`、`search_suggest(q)`、`resolve_search_source(work, pref)`、`expand_video_tracks(bvid)`；维护多级内存 TTL LRU 缓存与 Singleflight 并发去重。 |
| **`crates/lemusic-http` & `apps/desktop-tauri`** | 升级 `GET /api/v1/search`，新增 `GET /api/v1/search/suggest`、`POST /api/v1/search/resolve-source`、`GET /api/v1/videos/{bvid}/tracks`；桌面 Tauri IPC 暴露完全同构的命令。 |
| **`packages/*`（前端共享层）** | 分离 `searchDraft` 与 `committedQuery`；增加 `searchSeq` + `AbortController`；实现双 Tab 切换、歌手直达卡、标准曲目按需播/一键换源、多 P 原地展开、本机历史与联想、安全关键词高亮与分级异常降级。 |

---

## 4. 智能意图识别与查询分类

用户输入提交后，依次经过**两层确定性路由器**。全过程严禁向用户输入的任意未知 URL 发起网络请求（防 SSRF）。

### 4.1 第一层：链接与结构化标识路由

| 优先级 | 输入类型 | 匹配规则与示例 | 处理动作与 `intent` |
| :---: | :--- | :--- | :--- |
| **1** | **B 站视频标识 / 链接** | 提取 `BV[0-9A-Za-z]{10}`（允许前缀 `bv` 归一化为 `BV`，**严格保留后 10 位 Base58 原大小写**）或 `\bav(\d{4,12})\b`，同时解析可选 `?p=(\d+)` | `av` 通过 `view?aid=` 换取标准 `bvid`；自动调用 `expand_bili_video_tracks` 展开全部分 P，记录 `highlight_part = N`；返回 `intent = "bili_video"`。 |
| **2** | **B 站短链 / App 分享口令** | 从含中文文案的任意文本中提取 `https?://b23\.tv/[0-9A-Za-z_-]+` | 禁用自动重定向，手写最多 3 跳追踪，**每一跳均须通过 `assert_bili_host` 校验**；落地 URL 递归交回路由器（可落地为视频/收藏夹/UP 主）。 |
| **3** | **B 站收藏夹** | 匹配 `favlist`、`fid=(\d{5,})` 或独立 `\bml(\d{5,})\b` | 按页拉取（默认第 1 页 20 首支持翻页，避免旧版单次循环 10 页阻塞首屏），返回收藏夹名、总数与“一键整夹导入”入口（`intent = "bili_fav"`）。 |
| **4** | **外部音乐平台歌单链接** | 匹配 `music.163.com`、`y.qq.com`、`open.spotify.com/playlist`、`kugou.com` | **不发外网抓取**，返回 `intent = "external_playlist_hint"`，前端渲染引导卡一键带链接跳转「跨平台导入工作台」。 |
| **5** | **UP 主主页 / 合集（P1）** | 匹配 `space.bilibili.com/(\d+)`、`season_id=(\d+)`、`series_id=(\d+)` | 校验纯数字 ID 后按页拉取该 UP 主音乐分区投稿或合集曲目（`intent = "bili_space"`）。 |
| **6** | **纯本地曲库快捷模式** | 用户选择 `scope = "local"` 或输入前缀 `local:` | 仅查本地 SQLite + 离线厂牌库，零外网请求（`intent = "local_library"`）。 |

### 4.2 第二层：关键词子意图分类（决定怎么召回与怎么排）

当输入为普通关键词（非链接）时，路由器进一步判断 `query_kind`，避免把“搜歌手”当成“搜视频”处理：

| `query_kind` | 判定信号（满足任一即可触发） | 默认路由与行为 |
| :--- | :--- | :--- |
| **`artist_query`（搜歌手 / 乐队）** | 1. 精确命中本地曲库/离线厂牌库已知歌手表或常用中英文别名表（如 `周杰伦`/`Jay Chou`、`陈奕迅`/`Eason`、`邓紫棋`/`G.E.M.`、`林俊杰`/`JJ Lin`、`五月天`/`Mayday`、`YOASOBI`）；<br>2. 公开音乐目录返回高置信度精确歌手实体（`exact_artist_match`）；<br>3. 用户从联想面板点击了「歌手」建议项。 | • **标准模式**：顶部展示**歌手直达卡**，下方按代表作热度列出该歌手原唱单曲（去重，每首歌唯一）。<br>• **B 站直搜模式**：启动**歌手专向增强**（优先本地/认证厂牌单曲 + 补召回 MV 区 + 强过滤 AI 翻唱/串烧/乐评 + 歌手归属校验 + 同曲去重）。 |
| **`artist_and_song`（歌手 + 歌名）** | 查询词拆分为已知歌手 + 其余有效词（支持有空格 `周杰伦 晴天` 及无空格前缀/后缀剥离 `周杰伦晴天`）。 | • **标准模式**：精准锁定目标曲目置顶，附带原版/热门 Live 版本。<br>• **B 站直搜模式**：把拆出的歌手与歌名作为锚点输入 `TitleParser v2`（彻底防拆反）和重排打分器。 |
| **`ugc_explicit`（显式 B 站特征查询）** | 查询词含明显 B 站/二创/指定版本特征词：`翻唱`、`cover`、`AI翻唱`、`歌回`、`鬼畜`、`弹唱`、`吉他谱`、`教学`、`VOCALOID`、`洛天依`、`初音`、`UP主`、`纯享合集`、`1小时`。 | 若用户未手动锁定模式，**自动优先呈现「B 站直搜」结果**，并豁免对应版本/噪音词惩罚，顺应用户明确诉求。 |
| **`song_or_general`（歌名 / 专辑 / 歌词 / 泛词）** | 其他通用音乐关键词（如 `晴天`、`富士山下`、`夜跑`、`粤语抒情`）。 | • **标准模式**：优先匹配标准单曲（精确歌名置顶），同步融合本地曲库命中；若公开目录无高相关命中，无缝回落至 B 站增强直搜。 |

---

## 5. 双轨召回、按需精准绑源与歌手检索专向优化

### 5.1 轨道一：「歌曲 / 歌手」标准音乐模式（根治搜歌手与歌名不准）

#### 1. 三源融合构建干净曲目列表
1. **本地曲库 + 离线认证厂牌库（最高优先，`< 20ms`）**：
   - 直接按标准化歌手名/曲名查询本地 SQLite `tracks` 与 `recommendation_data("songs")`；
   - 凡命中的曲目天生带有已验证的 `bvid`，直接标记 `source_status = "ready"`（绿色「官方源 / 已就绪」徽标）。
2. **公开音乐元数据目录（`CatalogMetaProvider`，无 B 站 Cookie）**：
   - 并行请求高可用公开音乐元数据接口（优先 **iTunes Search API**，辅以复用 `crates/lemusic-provider/src/lyrics.rs` 的公开网易云/QQ 音乐曲目检索），**单源超时 `2.0s`**，结果缓存 `10 分钟`；
   - 抽取标准结构：`canonical_title`、`canonical_artist`、`canonical_album`、`reference_duration_ms`、`release_year`、`artwork_url`、`version_tags`；
   - 按 `(norm(canonical_title), norm(primary_artist), version_bucket)` 跨源去重归并：若同一首歌已在本地曲库或 `work_source_map` 绑定表中，直接继承已绑定的 `bvid`/`cid` 与 `is_liked` 状态。
   - **当 `query_kind == artist_query` 时**：过滤掉仅“作词/作曲/被提及/翻唱致敬”的非本人主唱曲目（严格要求 `primary_artist` 或合唱主歌手列表包含目标歌手），按代表作热度排序，保证前 20 首全部是该歌手本人演唱的经典单曲！
3. **可控与降级**：
   - 设置页提供「使用公开音乐目录优化搜索与歌名展示」开关（默认开启，并明确说明“仅发送搜索词，绝不发送 B 站凭据”）；
   - 当用户关闭开关、断网、或所有公开目录均超时失败时，自动无感切入轨道二（B 站增强直搜）或本地曲库，并在界面给温和提示。

#### 2. 按需精准绑源（Lazy Source Binding）与一键换源
用户在标准音乐模式点击播放某首尚未绑定 `bvid` 的曲目时，执行 `POST /api/v1/search/resolve-source`：

1. **一级秒命中（0 网络请求）**：
   - 查持久化表 `work_source_map`（用户手动选定源永久有效，自动高分源 TTL 7 天）；
   - 查本地 SQLite `tracks` 与离线认证版权厂牌库 `recommendation_data("songs")`：若 `(norm_title, primary_artist)` 匹配且时长差 `<= 15s`，直接秒播认证官方源！
2. **二级精准在线匹配（复用升级后的 `lemusic-importer` 100 分制引擎）**：
   - 构造精准查询 `"{canonical_title} {primary_artist}"`（必要时结合 MV 分区 `tid=193` 或音乐区 `tid=3` 补搜）；
   - **核心杀手锏 — 精确原曲时长锚定（`reference_duration_ms`）**：因为标准曲目自带精确到秒的原曲时长（如《晴天》`269s`），打分器可直接一刀切死 30 秒预告片、8 分钟吉他教学、2 小时合集串烧和变速剪辑；同时严格惩罚 AI 翻唱与未请求的翻唱/伴奏！
   - 产出 Top 5 候选（均经过 `TitleParser v2` 与噪音标注），按最高分分三档执行：
     - **高置信（`score >= 75` 或认证厂牌精确匹配）**：直接解析音频流起播，并写入 `work_source_map`；
     - **中置信（`48 <= score < 75`，如仅找到高质量 Live 或翻唱）**：起播并弹出轻量 Toast“已匹配到 Live/翻唱版本 · 点击切换音源”；
     - **低置信 / 未命中（`< 48`）**：不乱播无关视频，提示“暂未在音源站找到匹配原版”并提供「查看 B 站直搜」与「允许翻唱/Live 重试」按钮。
3. **一键切换音源 & 批量播放防风控**：
   - 播放条和曲目「更多」菜单提供 **「切换音源」** 面板，展示该曲目的 Top 5 候选（显示 UP 主、版本徽标、时长、播放量与原地小喇叭试听）；用户选定后以 `user_pinned = true` 写入 `work_source_map`，之后永久记住该选择。
   - 点击标准单曲列表的「播放全部」时，**严禁一次性并发解析整个队列**！队列中仅当前曲与即将播放的下一首（提前 15 秒）按需解析，彻底杜绝触发 B 站 `-412` 风控。
   - **元数据保护规则**：经标准音乐目录创建并绑源的 `Track`，在 `tracks` 表中标记 `metadata_source = "catalog"`，保留标准 `title` / `artist` / `album`，`origin_title` 记录原视频标题；**端侧自动识别默认不覆盖 `catalog` 或 `user_edited` 来源的规范歌名与歌手**，同时大幅提升下游歌词匹配命中率。

---

### 5.2 轨道二：「B 站直搜 / 翻唱与现场」增强模式

针对翻唱、Live、歌回、二创、冷门独立音乐及降级场景，对 B 站直搜进行深度改造：

#### 1. 搜歌手专向增强（解决 B 站直搜歌手杂音泛滥）
当轨道二检测到 `query_kind == artist_query`（如搜 `周杰伦`、`陈奕迅`、`周深`）且 `sort == smart` 时：
- **三路融合召回（仅第 1 页执行，缓存 5 分钟）**：
  1. 本地曲库 + 离线认证厂牌库中 `primary_artist == query` 的单曲（优先放入 `local_matches` 或高置信单曲池）；
  2. B 站音乐区常规检索 `keyword={artist}, tid=3`；
  3. B 站音乐 MV / 官方定向补召回 `keyword="{artist} MV", tid=193`（仅当常规页有效单曲不足 10 条且未触及风控预算时触发）。
- **歌手检索专属反噪音与归属过滤**：
  - **AI 翻唱严厉拦截**：新增黑名单词组 `ai翻唱`、`ai翻`、`ai演唱`、`ai翻唱版`、`ai{歌手名}`、`rvc`、`svc`、`diff-svc`、`so-vits`、`克隆音色`（除非用户查询明确包含 `ai`）。
  - **合集/串烧/盘点/八卦拦截**：过滤或重罚 `合集`、`全集`、`串烧`、`连播`、`歌单`、`金曲榜`、`盘点`、`十大`、`top10`、`top20`、`1小时`、`一小时`、`循环播放`、`深度解析`、`乐评`、`人物志`、`专访`、`采访`、`反应`、`reaction`、`抢票`、`vlog`、`模仿`、`声线`、`像{歌手}`、`写给别人`。
  - **同歌手同曲名去重**：在歌手检索结果中，按清洗后的 `norm(title)` 去重——比如《晴天》有 6 个搬运视频时，只保留得分最高的 1 个主项，其余折叠入 `alternatives`，把前 20 个坑位留给 20 首不同的歌！

#### 2. 100 分制音乐化重排公式（`sort = "smart"`）

仅在 `sort == smart` 时执行重排；用户主动切换「播放最多 / 最新发布 / 最多收藏」时严格尊重上游维度顺序，仅做 `TitleParser v2` 清洗与本地状态回填。

**查询意图自适应豁免**：若查询词明确含 `翻唱`/`cover`、`live`/`现场`、`伴奏`/`纯音乐`/`钢琴`、`ai`、`教学`/`扒谱`、`合集`/`歌回`/`remix`，自动豁免对应惩罚并将对应版本标签由减分转为 `+10` 加分。

| 维度 | 分值区间 | 核心计算规则（总分钳位 `[0, 100]`） |
| :--- | :---: | :--- |
| **1. 文本与实体相关性** | `0 ~ 38` | • 清洗后 `title` 精确等于目标歌名：`+38`<br>• 搜歌手场景下：`parsed.artist` 精确匹配目标歌手（含别名）且非蹭热度/非 AI 翻唱：`+34`；仅标题顺带提及而主歌手不是目标歌手：`<= +12`<br>• 歌手+歌名双命中（支持无空格与繁简归一）：`+36`<br>• 词元覆盖率 `< 0.5` 时触发硬门控，禁止享受官方提权。 |
| **2. 认证厂牌与分区权威度** | `0 ~ 22` | • **已核验固定 MID 的官方唱片公司账号**（`VerifiedLabelCatalog`，`0` 永不匹配）且相关度 `>= 26` 且无噪音标签且时长 `75s ~ 660s`：`+15`（标 `官方厂牌`）<br>• B 站音乐分区（`is_bili_music_tid`）：`+7`（MV 区 `193` / 原创 `28` 额外 `+2`）。 |
| **3. 版本与音乐性匹配** | `-40 ~ +18` | • 含官方/无损/纯享/完整版线索：`+8`<br>• 默认听歌意图下：原版/官方 MV `+8`；Live `-2`；Cover `-12`；Remix/变速 `-14`；伴奏 `-24`<br>• 命中 **AI 翻唱** 或 **非音乐噪音**（教学、鬼畜、预告、花絮、访谈、盘点、合集串烧、Reaction 等，且未被查询豁免）：**`-40`**（直接沉底）。 |
| **4. 时长合理性** | `-18 ~ +12` | • 标准单曲 `90s ~ 450s`：`+12`；可接受 `60s ~ 660s`：`+6`<br>• 极短切片 `< 35s`：`-18`；超长合集/录像 `> 1200s`（未搜合集/歌回/演唱会时）：`-14`。 |
| **5. 热度平滑项** | `0 ~ 6` | `min(6.0, log10(play_count + 1) * 0.85)`，对数压缩防营销号霸榜。 |
| **6. 本地曲库与反馈信号** | `-6 ~ +4` | • 已在用户“我喜欢”或歌单中：`+4`（标 `在曲库中`）<br>• 用户曾点过“不再推荐”：主动搜索**不隐藏**，仅降权 `-6` 并轻灰提示。 |

**确定性平分决胜**：分差 `< 0.01` 时按 `is_verified_label desc -> is_bili_music_tid desc -> play_count desc -> bvid asc` 稳定排序。

---

## 6. 彻底重做歌名与歌手展示（`TitleParser v2`）

本节专门针对“**歌名展示也不准确**”的问题，彻底取代现网 `crates/lemusic-recognizer/src/title_cleaner.rs`。

### 6.1 现网 `clean_bili_title` 的 7 大典型翻车案例对照

| # | 真实 B 站视频标题 | UP 主 | 现网错误结果 | `TitleParser v2` 目标结果 |
| :---: | :--- | :--- | :--- | :--- |
| **1** | `【周杰伦 晴天 无损】纯享版` | 怀旧音乐铺 | 歌名：`纯享版`<br>歌手：`怀旧音乐铺`（**整块括号被删光**） | 歌名：`晴天` · 歌手：`周杰伦` · 标签：`无损/纯享` · `UP: 怀旧音乐铺` |
| **2** | `晴天 - 周杰伦 (高音质无损)` | 音乐分享君 | 歌名：`周杰伦`<br>歌手：`晴天`（**写死左边是歌手导致反写**） | 歌名：`晴天` · 歌手：`周杰伦`（**四层消歧纠偏**） |
| **3** | `周杰伦 Jay Chou【晴天 Sunny Day】Official MV` | 杰威尔音乐 | 歌名：`周杰伦 Jay Chou 晴天 Sunny Day Official MV`<br>歌手：`杰威尔音乐`（**官标模板不识别+厂牌当歌手**） | 歌名：`晴天`（副标 `Sunny Day`）· 歌手：`周杰伦` · 标签：`官方MV` · 厂牌：`杰威尔音乐` |
| **4** | `周杰伦《稻香》2008年专辑《魔杰座》官方MV` | 经典华语台 | 歌名：`稻香`<br>歌手：`周杰伦 2008年专辑`（**双书名号残留脏字**） | 歌名：`稻香` · 歌手：`周杰伦` · 专辑线索：`魔杰座` · 标签：`官方MV` |
| **5** | `电影《不能说的秘密》同名主题曲《不能说的秘密》周杰伦` | 影视金曲 | 歌名：`不能说的秘密`<br>歌手：`影视金曲`（**前缀超长被弃用**） | 歌名：`不能说的秘密` · 歌手：`周杰伦` |
| **6** | `周杰伦-晴天 4K60帧 Hi-Res无损完整版` | 发烧音频 | 歌名：`周杰伦-晴天 4K60帧 Hi-Res无损完整版`<br>歌手：`发烧音频`（**无空格连字符不切+无书名号不删后缀**） | 歌名：`晴天` · 歌手：`周杰伦` · 标签：`Hi-Res` |
| **7** | `YOASOBI「アイドル」Official Music Video` | Ayase / YOASOBI | 歌名：`YOASOBI「アイドル」Official Music Video`<br>歌手：`Ayase / YOASOBI`（**不识别日文书名号与英文官标后缀**） | 歌名：`アイドル` · 歌手：`YOASOBI` · 标签：`官方MV` |

### 6.2 `TitleParser v2` 六步解析管线规范

所有正则均使用 `std::sync::OnceLock<Regex>` 启动预编译，零重复编译开销。输入 `(origin_title, uploader, uploader_mid, query_context)`，输出 `ParsedTitle`：

1. **Step 1 · 预处理与安全文本规范**
   - HTML 反转义并剔除 `<em class="keyword">` 等标签；
   - Unicode NFKC 标准化（全角字母数字空格转半角，保留中文全角书名号与括号语义）；
   - 剥离尾部 `#话题标签`、常见颜文字/Emoji、以及开头的引导歌词句（如 `“故事的小黄花...”《晴天》` 检测到引号句后紧跟明确书名号时优先剥离引号句）。
2. **Step 2 · 版本与噪音标签提取（先提取，绝不丢失）**
   - 在删除装饰词之前，扫描整串标题提取结构化 `version_tags`（`OfficialMv`、`Live`、`Cover`、`Instrumental`、`Remix`、`Compilation`）与 `noise_flags`（`AiCover`、`Tutorial`、`Commentary`、`Trailer`、`Mashup`）；
   - 特别保护：**曲名内部本身包含相关字样**（如真实歌名《Live Forever》《Cover Me》）时，优先保护书名号内部核心词不被当作版本后缀剥离。
3. **Step 3 · 括号内“词级去噪”而非整块误删（修复灾难 #1）**
   - 遇到 `【...】`、`[...]`、`(...)`、`（...）` 时：
     - **先检查是否为唱片公司标准模板** `^<歌手前缀>\s*[【\[]([^】\]]+)[】\]]`（如杰威尔/相信音乐/华纳常用 `周杰伦 Jay Chou【晴天 Sunny Day】Official MV`）：当括号前存在有效歌手前缀、且括号内含曲名而非纯画质标签时，**直接将括号内容识别为候选歌名**！
     - 否则，对括号内按空白/斜杠/`|` 切分，**只剔除命中的画质/营销噪声词**（`4K`、`8K`、`60帧`、`HDR`、`Hi-Res`、`FLAC`、`无损`、`纯享`、`完整版`、`官方MV`、`动态歌词`、`戴耳机`、`高能`、`听哭`等）；若剔除后仍剩实质文本（如 `周杰伦 晴天`），**保留剩余文本参与后续主解析**，彻底杜绝“括号带个无损就把歌名删光”的惨案！
4. **Step 4 · 书名号提取与双书名号消歧（修复灾难 #4、#5、#7）**
   - 统一识别 `《...》`、`「...」`、`『...』`；
   - 当出现多个书名号时，检测紧贴左书名号前的上下文词（`专辑`/`电影`/`影视`/`电视剧`/`网剧`/`动画`/`番剧`/`动漫`/`游戏`/`综艺`/`节目`/`演唱会`/`巡演`）——紧跟这些词的书名号标记为 `context_ref`（影视/专辑来源），**选择另一个书名号作为真正曲名**；若紧跟 `主题曲`/`片头曲`/`片尾曲`/`插曲`/`OP`/`ED` 后的书名号，直接选为曲名。
5. **Step 5 · 分隔符切分与 `A - B` 四层消歧（修复灾难 #2、#6）**
   - 依次支持带空格分隔符（` - `、` — `、` – `、` | `、`｜`、` / `）与**安全无空格分隔符**（`中文-中文`、`歌手-曲名`，内置白名单保护 `Hi-Res`、`Lo-Fi`、`K-Pop`、`J-Pop`、`R&B`、`A-Lin`、`G-Dragon`、`T-ara`、`G.E.M.`、`AC-DC` 等合法带连字符词汇，绝不拦腰劈断！）。
   - 切出左右两侧 `(L, R)` 后，**严禁默认左边是歌手**，按以下四层置信度依次判定方向：
     1. **查询上下文锚定**：若本次搜索已识别出目标歌手 `Q_artist`（如用户搜 `周杰伦`），匹配 `Q_artist` 的一侧确定为 `artist`，另一侧为 `title`；若识别出目标歌名 `Q_song` 同理反向锚定；
     2. **本地/已知歌手库匹配**：查内存 `known_artists` 集合（来自本地曲库 + 离线厂牌库 + 内置高频歌手表），仅一侧命中时确定该侧为 `artist`；
     3. **结构与版本特征**：包含 `feat.`/`ft.`/`&`/`×` 合唱标记或 `中文名 + 英文艺名`（如 `周杰伦 Jay Chou`、`陈奕迅 Eason Chan`、`林俊杰 JJ Lin`）的一侧判定为 `artist`；包含版本词（`Live`/`MV`/`Remix`/`伴奏`）的一侧判定为 `title`；
     4. **UP 主线索（排除厂牌与搬运号）**：若 `uploader` 不属于唱片公司或搬运聚合号且与一侧匹配，则该侧倾向 `artist`；均无依据时才回退默认 `Artist - Title` 并降低置信度。
6. **Step 6 · 全局尾部噪声剥离、歌手合法性校验与置信度分级**
   - 对所有路径产出的 `title`（无论有无书名号）统一做**尾部循环剥离**：去除末尾的 `Official Music Video`、`Official Video`、`Official Audio`、`Official MV`、`Lyric Video`、`Music Video`、`官方MV`、`官方音源`、`官方完整版`、`完整版`、`纯享版`、`歌词版`、`动态歌词`、`超高音质`、`无损音质`、`高音质`、`4K`/`8K`/`60帧`/`HD`/`HQ`/`FLAC`/`Hi-Res`、`202x年...` 等；
   - 对 `artist` 执行**厂牌与搬运号过滤**：若命中 `VerifiedLabelCatalog`（索尼/杰威尔/相信/环球/华纳/华研/滚石等）或聚合搬运号关键词（`音乐台`、`音乐馆`、`音乐搬运`、`无损音乐`、`发烧音频`、`怀旧金曲`、`歌词分享`、`MV合集`），则置 `artist = ""`、`artist_reliable = false`，前端明确渲染 `UP: <uploader>`；
   - 输出四级置信度 `TitleConfidence`：
     - `CatalogVerified`：来自标准音乐目录或已人工确认；
     - `ParsedHigh`：命中明确官标/书名号/查询锚定/已知歌手双侧验证；
     - `ParsedLow`：仅靠启发式分隔符切分或无歌手线索；
     - `RawFallback`：无结构标题党（如纯鸡汤文案），保留清理标签后的精简原标题，不硬造假歌名，并在播放触发端侧识曲/歌词匹配成功后自动回写校准。

---

## 7. 统一数据结构与接口契约

### 7.1 核心领域模型（Rust / TypeScript 对齐）

```rust
// crates/lemusic-domain/src/search.rs (拟新增)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    #[default]
    MusicCatalog, // 轨道一：标准单曲 / 歌手模式（默认）
    BiliDirect,   // 轨道二：B 站直搜 / 翻唱与现场模式
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    #[default]
    All,          // 本地曲库 + 当前轨道在线检索
    MusicZone,    // 仅 B 站音乐区（支持细分 tid）
    AllZones,     // B 站全站视频
    Local,        // 仅本地曲库与离线认证厂牌库
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchSort {
    #[default]
    Smart,        // 综合相关度 / 音乐化重排
    PlayCount,    // 播放最多（click）
    Latest,       // 最新发布（pubdate）
    Favorites,    // 最多收藏（stow）
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchVersionFilter {
    #[default]
    All,
    OriginalOnly, // 优先原版 / 官方 MV，排除翻唱、AI 翻唱与伴奏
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
pub enum QueryKind {
    ArtistQuery,
    ArtistAndSong,
    SongOrGeneral,
    UgcExplicit,
    DirectResource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleConfidence {
    CatalogVerified,
    ParsedHigh,
    ParsedLow,
    RawFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceBindStatus {
    Ready,        // 已有确定 bvid（本地曲库 / 认证厂牌 / 映射缓存 / B 站直搜）
    LazyPending,  // 标准目录单曲，点击播放时按需精准绑定 B 站音源
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionTag {
    OfficialMv,
    Live,
    Cover,
    AiCover,
    Instrumental,
    Remix,
    Compilation,
    MultiPart,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtistCard {
    pub name: String,
    pub aliases: Vec<String>,
    pub avatar_url: Option<String>,
    pub local_track_count: usize,
    pub catalog_track_count: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
    #[serde(default)]
    pub mode: Option<SearchMode>,        // None 时由路由器按子意图智能选择
    #[serde(default)]
    pub scope: SearchScope,
    #[serde(default)]
    pub tid: Option<u32>,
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
    pub track: Track,                    // 清洗/标准元数据 + 本地状态回填后曲目
    pub work_key: Option<String>,        // 标准曲目唯一键 norm(artist)::norm(title)
    pub source_status: SourceBindStatus,
    pub title_confidence: TitleConfidence,
    pub artist_reliable: bool,           // false 时前端明确展示 "UP: <uploader>"
    pub uploader: String,                // 原始 UP 主（标准未绑源曲目为空）
    pub uploader_mid: u64,
    pub is_verified_label: bool,         // 严格按已核验 MID 匹配
    pub play_count: u64,
    pub tid: u32,
    pub part_count: Option<u32>,
    pub version_tags: Vec<VersionTag>,
    pub in_library: bool,
    pub rank_score: f32,
    pub badges: Vec<String>,             // ["官方厂牌", "MV", "在曲库中", "已就绪"]
    #[serde(default)]
    pub alternatives: Vec<SearchResultItem>, // 同曲折叠备选源（P1/P2）
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub normalized_query: String,
    pub mode: SearchMode,                // 本次实际执行的轨道
    pub intent: SearchIntent,
    pub query_kind: QueryKind,
    pub scope: SearchScope,
    pub sort: SearchSort,
    pub page: u32,
    pub page_size: u32,
    pub total_estimate: Option<u64>,
    pub has_more: bool,
    pub artist_card: Option<ArtistCard>, // 搜歌手时顶部展示的歌手直达卡
    pub local_matches: Vec<SearchResultItem>,
    pub items: Vec<SearchResultItem>,
    pub highlight_part: Option<u32>,
    pub collection_title: Option<String>,
    pub collection_ref: Option<String>,
    pub external_platform: Option<String>,
    pub suggest_expand_all_zones: bool,
    pub degrade: Option<SearchDegradeInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchDegradeInfo {
    pub reason: String,                  // "rate_limited" | "catalog_unavailable" | "offline"
    pub message: String,
    pub retry_after_sec: Option<u64>,
    pub fallback_to_local: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveSourceRequest {
    pub work_key: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub reference_duration_ms: Option<u64>,
    #[serde(default)]
    pub allow_covers: bool,
    #[serde(default)]
    pub force_refresh: bool,             // 用户点击“切换音源”时拉最新 Top 5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveSourceResponse {
    pub work_key: String,
    pub confidence: String,              // "high" | "medium" | "none"
    pub selected: Option<Track>,         // 已绑定 bvid 且保留标准元数据与本地状态
    pub candidates: Vec<SearchResultItem>, // Top 5 备选音源供试听/手动切换
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchSuggestion {
    pub kind: String,                    // "artist" | "local_track" | "keyword" | "intent_link"
    pub text: String,
    pub subtext: Option<String>,
    pub track: Option<Track>,
}
```

### 7.2 HTTP REST 与 Tauri IPC 接口定义

| 接口（HTTP REST） | 对应 Tauri IPC | 参数与契约说明 |
| :--- | :--- | :--- |
| **`GET /api/v1/search`** | `search_music(req)` | 查询参数：`q`（`1..=120` 字符）、`mode`（可选 `music_catalog`/`bili_direct`）、`scope`、`tid`、`sort`、`version`、`page`（`1..=50`）。返回 `SearchResponse`；向后兼容旧 `music_only` / `order` 参数。 |
| **`GET /api/v1/search/suggest`** | `search_suggest(q)` | 查询参数：`q`（`1..=80` 字符）。返回分组联想：最多 2 条歌手直达 + 3 条本地曲库直达 + 1 条链接识别 + 5 条在线关键词建议（上游失败静默仅返回本地联想）。 |
| **`POST /api/v1/search/resolve-source`** | `resolve_search_source(req)` | 为标准曲目按需精准匹配最佳 B 站音源，返回主选 `Track` 与 Top 5 备选 `candidates`；同时提供 `POST /api/v1/search/pin-source` 保存用户手动换源偏好至 `work_source_map`。 |
| **`GET /api/v1/videos/{bvid}/tracks`** | `expand_video_tracks(bvid)` | 校验 `^BV[0-9A-Za-z]{10}$`，返回已完成本地状态回填的全部分 P `Vec<Track>`，支持多 P 视频原地展开。 |

**状态码约定**：参数非法 `400`，资源失效 `404`，上游风控 `429`（在线检索若本地有命中可优雅返回 `200` + `degrade` 提示），上游异常 `502/504`；严禁透出签名 URL、Cookie 或原始堆栈。

---

## 8. 前端多端交互与状态机设计

### 8.1 修复状态管理与路由历史栈污染

1. **草稿与提交态分离**：
   - `searchDraft: Ref<string>` 绑定输入框 `v-model`，打字仅触发防抖联想，**绝不触发 `history.pushState`**；
   - `committedQuery: Ref<string>` 仅在回车、点搜索、点历史/联想或 `popstate` 恢复时变更，并同步 URL：`/search?q=周杰伦&mode=music_catalog&sort=smart`（默认值省略）。
2. **防竞态控制**：
   - 维护单调递增 `searchSeq` 与 `AbortController`：新查询或切 Tab/切筛选时递增 `searchSeq`、立即 `abort()` 旧请求并重置 `page = 1`，过期响应一律丢弃；
   - 翻页加载更多锁定 `loadingMore`，按 `work_key` / `track.id` 严格去重追加。

### 8.2 双轨搜索视图与“歌手/歌名”精准体验

1. **顶部双 Tab 切换条（搜索页核心交互）**：
   - **`歌曲 / 歌手`（默认）** | **`B 站直搜 / 翻唱与现场`**（切 Tab 保留当前关键词，立即按所选轨道加载）。
2. **歌手直达卡片（`artist_card != null` 时显示）**：
   - 展示歌手头像/首字徽标、标准歌手名与英文别名、本机已收藏/同步曲数，提供 **「播放热门单曲」** 主按钮与快捷子筛（原唱单曲 / 现场 Live / 全部相关）。
3. **歌名与来源展示规范**：
   - **标准音乐模式**：展示 100% 干净的标准歌名、标准歌手、标准专辑与原曲时长；右侧显示轻状态标（已绑定官方源/本地已有显示绿色圆点或 `官方源`；待绑源曲目点击即解析秒播），行操作栏与播放器内均提供 **「切换音源」** 入口。
   - **B 站直搜模式**：
     - 歌名使用安全纯文本分段高亮（**严禁 `v-html` 防 XSS**），紧跟轻量版本徽标（`官方MV`、`Live`、`翻唱`、`伴奏`、`多P`）；
     - 歌手列严格区分：`artist_reliable == true` 显示歌手名（悬停或副行可见 `UP: xxx`），`artist_reliable == false` 明确显示 `UP: xxx`；
     - `title_confidence == RawFallback` 时轻灰标注，悬停或点击 `⋯` 可查看完整原始视频标题 `origin_title`。
4. **PC / 桌面端与手机 PWA 适配**：
   - **PC / 桌面（`>= 768px`）**：顶栏常驻胶囊搜索框 + 一键清空 `×` + `Ctrl+K` / `/` 聚焦 + `Esc` 收起联想；结果页支持多 P 行内展开、Top 5 换源浮层、12 列高密度表格。
   - **手机 PWA（`< 768px`）**：底部「搜索」Tab 自动聚焦、`type="search"` + `enterkeyhint="search"`；筛选与双 Tab 采用横向可滑胶囊；多 P 展开与 Top 5 换源使用底部半屏 Bottom Sheet，所有触控热区 `>= 44 × 44px`。
5. **本机搜索历史与分级降级提示**：
   - 本机 `localStorage` 保存最多 20 条搜索历史（支持单删/清空，不同步云端），空态展示最近搜索 + 本机常听歌手快捷词（来自本地 `tasteSummary.top_artists`）；
   - 音乐区 0 结果提供「在全站重搜」按钮；标准目录无命中/超时自动切轨道二并说明；触发 B 站 429 风控时展示倒计时 + 「扫码登录」入口 + 照常渲染本地曲库命中。

---

## 9. 播放队列、推荐联动、歌词增益与隐私边界

1. **播放队列与按需绑源协同**：
   - 点击列表单曲按当前已加载结果建队；若队列中存在 `LazyPending` 标准曲目，仅当前曲与即将播放的下一首（提前 15 秒）触发 `resolve_search_source`，绝不批量轰炸上游接口；
   - 切换音源后立即无缝替换当前曲音源并记忆到 `work_source_map`。
2. **修正 `SearchPlay` 推荐信号污染**（对齐 [LeMusic-Recommendation.md](./LeMusic-Recommendation.md) 第 5.1 节）：
   - 取消点击搜索结果瞬间写入 `listen_ms = 0` 的 `SearchPlay` 事件；
   - 改为在播放上下文记录 `play_origin = Search`（不记录搜索词），仅在有效播放时长 `>= 30s` 且有效覆盖率 `>= 50%` 时于播放结算阶段叠加 `SearchPlay` 正向信号。
3. **对歌词与推荐的正向增益**：
   - 经标准音乐模式入库的曲目天然拥有精确的标准歌名、主歌手、专辑与原曲时长，下游 `fetch_public_lyrics`（网易云/QQ/酷狗/LRCLIB）与本地推荐画像（`primary_artist` 统计）准确率同步大幅提升。
4. **隐私与安全边界**：
   - 搜索词与搜索历史仅保留在当前设备本地，不上传至个人账号同步服务；
   - `CatalogMetaProvider`（iTunes / 公开曲目目录）与搜索联想强制使用无 Cookie 的 `public_client`，绝不泄露 B 站 `SESSDATA` / `bili_jct`；
   - 用户粘贴的任何非白名单 URL 绝不由后端直接请求（防 SSRF）。

---

## 10. 抗风控、缓存与性能工程设计

### 10.1 前后台双优先级调度与全局熔断

将 `BiliProvider` 的单一 `rate_gate` 拆分为两条带礼让机制的调度通道：
- **高优交互通道**（用户主动搜索、按需单曲绑源、视频展开、音频解析）：最小间隔 `250ms`，随时优先获取槽位；
- **低优后台通道**（推荐曲库后台补全、跨平台歌单批量导入）：最小间隔 `1000ms`；只要高优通道近 `3s` 内活跃，后台通道自动让行；
- **独立退避熔断**：遇 HTTP `412`/`429` 或 `-412`/`-352`/`-509` 时，前台搜索进入 `30s` 冷却并降级返回本地曲库（后台曲库同步保持 `1800s` 独立退避，不把长冷却连累到前台）；遇 WBI 签名提前失效自动刷新 Key 并重试 1 次。

### 10.2 多级缓存体系

| 缓存层 | 介质 | Cache Key | TTL / 容量 | 作用 |
| :--- | :--- | :--- | :---: | :--- |
| **公开音乐目录缓存** | 内存 LRU | `(norm_query, kind, page)` | 10 分钟 / 150 项 | 搜歌手/翻页/回退零外网请求。 |
| **标准曲目→音源映射表 (`work_source_map`)** | **SQLite 持久化** | `work_key` | 自动绑源 7 天；用户手动换源永久 | 同一首歌二次播放/跨会话听歌 **0 搜索秒播**，并永久记住用户偏好的音源版本。 |
| **B 站搜索结果缓存** | 内存 LRU | `(norm_query, scope, tid, sort, page, is_logged_in)` | 5 分钟 / 100 项 | 切回搜索页、切本地版本快筛零重复请求（本地状态每次实时叠加回填）。 |
| **联想词缓存** | 内存 LRU | `norm_prefix` | 10 分钟 / 200 项 | 退格微调关键词毫秒响应。 |
| **视频分 P 缓存** | 内存 LRU | `bvid` | 15 分钟 / 120 项 | 多 P 原地展开与立即播放复用 `cid`。 |
| **Singleflight 并发合并** | 内存 | 同查询 / 绑源 Key | 请求周期内 | 合并重复并发请求，防双击或并发触发风控。 |

### 10.3 性能指标目标

| 指标 | 目标值 |
| :--- | :--- |
| 本地曲库检索 + 离线厂牌命中 + 本地联想（P95） | `< 30 ms` |
| 缓存命中搜索响应（P95） | `< 15 ms` |
| 轨道一标准音乐目录搜索端到端（P95） | `< 600 ms` |
| 轨道二 B 站在线搜索端到端（P95） | `< 800 ms` |
| `TitleParser v2` + 20 条结果重排 + 状态回填（CPU） | `< 5 ms` |

---

## 11. 分阶段实施路线与验收清单

### 11.1 实施里程碑

| 阶段 | 核心交付范围 | 风险与兼容控制 |
| :--- | :--- | :--- |
| **Phase 1 · P0 准确度基石与核心缺陷修复** | 1. 新增 `crates/lemusic-search`，落地 **`TitleParser v2`**（覆盖全部 7 类真实脏标题样本、`OnceLock` 预编译、四层消歧、严格分离歌手与 UP 主）与统一 `VerifiedLabelCatalog`。<br>2. 落地 **Smart Intent Router**（含 `av`、`ml`、带文案 `b23.tv` 逐跳防 SSRF、外部歌单引导）与**关键词子意图分类**（搜歌手 vs 搜单曲）。<br>3. 升级轨道二（B 站直搜）：加入 **AI 翻唱/合集/盘点强过滤**、搜歌手 MV 补召回与同曲去重、100 分制重排、真实分页与**本地状态回填（修复已收藏爱心灰色）**。<br>4. 升级 `GET /api/v1/search` 契约，修复前端 `router.ts` 历史栈污染、增加 `searchSeq` + `AbortController` 防竞态、修正 `SearchPlay` 结算时机。 | 保留旧查询参数映射兼容；先用 50+ 条真实脏标题单测锁定 `TitleParser v2` 准确率。 |
| **Phase 2 · P1 标准音乐模式（双轨融合）与完整交互** | 1. 落地 `CatalogMetaProvider`（无 Cookie iTunes + 公开曲目目录，2s 熔断 + 设置开关）与 **`work_source_map` 持久化绑源表**。<br>2. 上线默认轨道一「歌曲 / 歌手」模式：**歌手直达卡**、代表作单曲列表、按需精准绑源（`POST /api/v1/search/resolve-source`）与**「切换音源（Top 5 候选）」**。<br>3. 上线本机搜索历史、聚焦联想面板（歌手直达 + 本地曲库直达 + 关键词建议）、`Ctrl+K`/`/` 快捷键、安全关键词高亮、多 P 原地展开（`GET /api/v1/videos/{bvid}/tracks`）。<br>4. 上线前后台双优先级限流调度、多级 TTL LRU 缓存与 WBI 自愈重试。 | 标准曲目批量播放严格限制“仅当前曲 + 下一首预解析”；外部目录全部失败时自动无感降级轨道二。 |
| **Phase 3 · P2 聚合进阶与生态扩展** | 1. 轨道二上线同曲多源折叠（`alternatives`）与一键换源试听。<br>2. 支持 UP 主主页链接与合集/系列（Season/Series）解析浏览。<br>3. 推进 `lemusic-search` 纯计算层与推荐引擎同步适配 WASM，支撑 [LeMusic-Account-Sync.md](./LeMusic-Account-Sync.md) 的多端统一演进。 | 同曲折叠需严格校验规范歌手与时长差，宁可不折也不错并。 |

### 11.2 发布前必测验收清单

#### 准确度与核心算法验收（Rust 单元与集成测试）
- [ ] **`TitleParser v2` 50+ 真实脏标题回归集**：全面覆盖第 6.1 节全部 7 类场景——含噪声词的括号（`【周杰伦 晴天 无损】`）、反写（`晴天 - 周杰伦`）、无空格连字符（`周杰伦-晴天` 且不劈断 `Hi-Res`/`A-Lin`/`K-Pop`）、杰威尔/相信音乐官标（`周杰伦 Jay Chou【晴天 Sunny Day】Official MV`）、双书名号（专辑/电影名消歧）、日文书名号（`「」「」`）、唱片公司/搬运号拒填歌手。
- [ ] **搜歌手专项验收**：分别搜索 `周杰伦`、`陈奕迅`、`邓紫棋`、`林俊杰`、`YOASOBI`：
  - 轨道一顶部正确出现歌手卡片，前 15 首均为该歌手本人代表单曲，**0 串烧、0 教学、0 AI 翻唱、0 同曲重复、0 歌名残留后缀**；
  - 轨道二（关闭外部目录或切到 B 站直搜时）前 10 条中 AI 翻唱/20 秒预告片/2 小时串烧/乐评全部被压低，认证厂牌预告片不再硬置顶。
- [ ] **意图豁免与链接安全**：搜 `晴天 吉他教学` / `晴天 翻唱` / `AI周杰伦` 时对应结果正常排前；含中文文案的 `b23.tv` 正常解析，跳转非 B 站域名的恶意短链被严格拦截；网易云/QQ/Spotify 歌单链接弹出导入引导。
- [ ] **按需绑源与防覆写**：点击标准单曲能基于 `reference_duration_ms` 精准锁定原版音源并写入 `work_source_map`；二次播放命中映射表 0 搜索秒播；用户手动换源后永久生效；端侧识别不覆盖 `CatalogVerified` 的标准歌名与歌手。
- [ ] **本地状态回填**：已收藏曲目在双轨结果中均正确显示 `is_liked == true`。

#### 多端交互、并发与稳定性验收（Desktop / PC Web / Mobile PWA）
- [ ] **路由与防竞态**：Web 搜索页输入 10 个字回车后按 1 次浏览器返回键即返回上一页；模拟第 1 次慢请求（2s）与第 2 次快请求（200ms），最终稳定展示第 2 次结果。
- [ ] **批量播放防风控**：在歌手标准曲目页点「播放全部」（30 首），验证只对第 1 首发起绑源请求，切歌或临近尾声才预解析第 2 首，绝不产生 30 次并发请求。
- [ ] **推荐信号纯净性**：搜索点播试听 5 秒即切走，验证 `play_events` 无 `SearchPlay` 污染；有效听满 30 秒且覆盖 `>= 50%` 正常计入。
- [ ] **多端断点与安全**：在 `390 × 844`、`768 × 1024`、`1440 × 900` 验收双 Tab、歌手卡、多 P 展开、切换音源弹层、限流降级横幅与纯文本安全高亮（无 `v-html` XSS）。
