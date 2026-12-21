# LeMusic —— Windows 纯客户端 B 站智能音乐播放器项目书

> **文档版本**：v2.4（Windows 单 `.exe` · QQ 音乐风 · **核心与界面松耦合多端可移植架构 · 推荐系统详细规格修订**）  
> **项目暂定名**：LeMusic  
> **核心定位**：**Windows 首发单文件纯 `.exe`、100% 纯客户端（零自有服务端）、核心与界面彻底松耦合（可平滑移植至 macOS/Linux/Android/iOS）**；整体界面参考 **QQ 音乐桌面版**，以哔哩哔哩（Bilibili）视频为音源，支持**登录个人 B 站账号解锁高音质（192K / Hi-Res 无损 FLAC / 杜比全景声）**，集**端侧自动音乐识别、纯客户端智能推荐与跨平台歌单导入**于一体。  
> **文档范围**：市场与竞品功能调研、完整产品功能规格（PRD）、纯客户端核心算法方案、Windows 原生技术架构与开发路线图。

---

## 一、项目背景与定位

### 1.1 痛点洞察
当前数字音乐市场面临版权高度碎片化与商业化过载的双重矛盾：
1. **版权割裂与小众曲目缺失**：主流商业平台各自独占版权，而大量 ACG/二次元、翻唱、Live 现场、器乐演奏、同人曲、电台播客及未正式发行的版本集中在 B 站。
2. **B 站原生听歌体验割裂**：加载完整视频浪费流量与性能；大量 UGC 投稿夹杂片头寒暄、中间解说聊天、片尾“一键三连”求赞；不同视频音量忽大忽小；标题杂乱缺乏标准歌名/歌手/歌词。
3. **商业桌面客户端臃肿**：主流桌面端广告弹窗多、常驻内存高（往往 500MB~1GB+）、塞入直播/社交/带货等非听歌模块，背离“纯粹听歌”的初心。
4. **跨平台迁移成本高**：用户多年积累的网易云、QQ 音乐、Spotify 等歌单难以低成本迁移到新的免费/B 站音源播放器中。

### 1.2 项目定位与四大核心支柱
**LeMusic** 旨在打造一款**轻量、纯粹、高颜值、高智能**的 Windows 桌面音乐软件，坚持以下四大支柱：
- **100% 纯客户端（Zero-Backend / Local-First）**：无任何开发者维护的后端服务器，所有 B 站解析、音频流解码播放、AI 音乐识别、推荐计算、歌单匹配与数据存储均在用户本机执行。
- **端侧自动音乐识别**：自动把“视频”变成“纯音乐”——既能自动识别视频中的音乐片段（去片头片尾、拆长歌回），也能自动清洗标题/听歌识曲补全规范歌名、歌手与偏移校准歌词。
- **端侧智能推荐**：不靠云端大数据追踪，利用本地三层时间衰减画像 + 认证音乐厂牌高纯净本地曲库（可扩展混合召回）+ 端侧声学向量，提供懂你口味、离线可算的“每日推荐”与“私人漫游”。
- **无缝歌单迁移**：支持从网易云、QQ 音乐、酷狗、Spotify、Apple Music 及常见本地歌单格式一键导入，自动在 B 站精准匹配高质量音源。

---

## 二、市场调研：主流音乐软件与垂直竞品核心功能全景

为了确保 LeMusic 的基础体验不输大厂、同时精准切中差异化亮点，我们对当前**五大主流商业音乐软件**以及**主流 Windows 开源/B 站垂直播放器**进行了系统调研。

### 2.1 五大主流商业音乐软件核心功能对标

| 功能维度 | 网易云音乐 | QQ 音乐 | 汽水音乐 | Spotify | Apple Music |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **核心定位** | 独立音乐、歌单生态与评论社区 | 华语全曲库与大众娱乐生态 | 抖音短视频生态驱动的极简刷歌 | 全球算法天花板与多端无缝互联 | 极致纯净无广告、专辑与无损标杆 |
| **推荐与发现机制** | **每日推荐（日推）**、私人漫游、心动模式、风格雷达歌单、音乐日历 | **Daily 30**、场景/心情电台、猜你喜欢、榜单体系 | 类似短视频的**沉浸上下滑流式推荐**、实时反馈切歌算法 | **Discover Weekly**、Release Radar、随一天时段动态变化的 **Daylist**、AI Prompt 生成歌单 | 个性化电台、精选混音（Favorites/New Music Mix）、人工编辑策展 |
| **播放与音质能力** | Hi-Res、黑胶/音效滤镜、无缝播放、桌面歌词、动态黑胶播放页 | 臻品无损/母带/全景声、银河音效、**双语/音译歌词**、听歌识曲 | 轻量流式播放、基础至无损音质、低门槛沉浸切歌 | 最高无损/320k Ogg、**极致的 Gapless 与 Crossfade 淡入淡出**、Spotify Connect 跨设备接力 | 全库无损（最高 24-bit/192kHz）、杜比全景声、**Apple Music Sing 流体封面+逐字歌词** |
| **桌面端交互形态** | 经典左右分栏 + 评论侧栏 + 迷你模式 + 桌面歌词 | 经典分栏 + 丰富插件栏 + 桌面歌词 + 快捷键 | 极简播放流 + 抖音收藏互通 | **三栏经典布局**（侧栏导航 + 主视图 + 播放队列/详情栏） | 纯粹曲库导向（专辑/艺人/歌曲分类清晰），无广告弹窗 |
| **歌单导入/迁移** | 依赖文本导入或第三方工具 | 支持部分外部文本/截图识歌导入 | 深度绑定抖音收藏双向同步 | **原生集成歌单迁移工具**（如 TuneMyMusic 合作入口） | **原生系统级迁移工具**（集成 SongShift 能力一键导入他平台曲库） |
| **用户主要吐槽点** | 部分头部版权缺失、商业模块增多、客户端偏臃肿 | 广告与会员分层复杂（绿钻/SVIP/单曲付费） | 缺乏传统深度歌单与专辑管理体系 | 国内网络直连受限、部分华语/ACG 资源不全 | 强制订阅无免费版、歌词翻译覆盖不全、缺乏本土化功能 |

### 2.2 Windows 桌面端垂直竞品与硬核播放器调研

除大厂外，Windows 桌面端生态中以下两类产品最具参考价值：

1. **B 站音源开源桌面播放器（垂直竞品）**：
   - **Bili Music（Tauri + Rust + Vue 3）**：验证了 Tauri 在 Windows 下的极轻量优势；主打 B 站音乐区搜索/榜单、公开收藏夹一键导入、多 P 连播、动态光晕封面、迷你悬浮窗与桌面歌词。
   - **Biu Player**：核心亮点在于**长视频/现场 Live 切片拆分为单曲歌单**，以及多源歌词匹配（含视频字幕）。
   - **ccMusic**：核心亮点在于**跨平台歌单导入（网易云/QQ 音乐公开歌单逐首匹配 B 站音源）**、声学指纹识曲、本地音乐扫描与歌单去重。
2. **Windows 桌面高口碑本地/现代播放器核心硬指标**（如 Foobar2000、LePlayer、Salt/现代 WinUI 播放器）：
   - **桌面悬浮歌词**：支持窗口置顶、位置锁定、**鼠标穿透**（办公/打游戏不误触）、双语逐字滚动与样式定制。
   - **Windows SMTC & 全局快捷键**：完美接入系统媒体控制中心（任务栏缩略图按钮、物理媒体键、音量浮窗同步）与全局自定义热键。
   - **WASAPI 音频管线**：支持共享模式与**独占模式（Exclusive Mode / Bit-perfect）**，绕过 Windows SRC 重采样。
   - **响度均衡（ReplayGain / EBU R128）**：自动拉平不同曲目音量落差，避免切歌“轰头”。
   - **沉浸式播放页**：基于专辑封面动态取色（流光渐变 / Windows 11 Mica 云母材质）、大封面/黑胶旋转、实时频谱可视化。

### 2.3 调研结论与 LeMusic 的产品策略

| 策略分类 | 具体功能 | 决策理由 |
| :--- | :--- | :--- |
| **必须标配（追平大厂底线）** | QQ 音乐风清爽现代桌面 UI、流畅播控、队列抽屉/插播、歌词逐字/翻译、桌面穿透歌词、全局快捷键、Windows SMTC、响度均衡、本地缓存、沉浸式播放页 | Windows 桌面听歌的基本盘，直接决定留存率 |
| **核心差异化（做到极致）** | ① **纯单文件 `.exe` 极致轻量**（无安装向导、无散落 DLL、双击即运行）；<br>② **端侧自动音乐识别**（AI 去片头片尾 + 长歌回自动拆单曲 + 自动识曲与歌词偏移对齐）；<br>③ **跨平台歌单高精准迁移**（多维加权算法匹配 B 站最佳音源）；<br>④ **纯客户端智能推荐**（三层本地画像 + 厂牌本地池与混合召回 + 端侧声学向量 + 可撤销反馈闭环）；<br>⑤ **原生 Rust 音频引擎**（低内存、Gapless/Crossfade、WASAPI） | 解决 B 站听歌与跨平台迁移的真实痛点，形成显著护城河 |
| **坚决舍弃（保持纯粹）** | 社交动态/云村发帖、直播打赏、K 歌打分房间、开屏广告、账号强制绑定云端服务器 | 避免客户端臃肿、消除服务端成本与合规隐患 |

---

## 三、LeMusic 完整产品功能规格（PRD）

按 **P0（V1.0 首发核心）**、**P1（V1.5 完整体验）**、**P2（V2.0 生态进阶）** 三个梯度定义全部功能模块：

### 模块 1：音源检索与 B 站内容发现
- **[P0] 智能搜索中心**：
  - 支持关键词搜索（按相关性 / 播放最多 / 最新发布排序，支持一键限定“音乐区”或全站）；
  - 支持搜索联想词、搜索历史管理；
  - 支持直接粘贴 **BV 号、AV 号、`b23.tv` 短链、视频 URL、UP 主主页链接、收藏夹链接** 自动识别意图并跳转/解析。
- **[P0] 多 P 与列表解析**：
  - 自动展开多 P 视频分集，支持按单 P 试听、批量加入歌单或一键播放全集；
  - 支持解析并导入 B 站公开收藏夹（MediaList）与 UP 主投稿合集/系列（Season/Series）。
- **[P1] 发现页与音乐榜单**：
  - 聚合 B 站音乐区全站热门榜、原创音乐、翻唱、VOCALOID、演奏、现场 Live 等细分频道，提供类似主流 App 的“发现音乐”入口。

### 模块 2：专业音频播放引擎（Windows 深度优化）
- **[P0] 纯音频流直拉与多档高音质解锁**：
  - 仅提取 DASH 纯音频流，根据用户 B 站登录态与账号合法权限自动解锁对应最高音质：
    - **游客态（免登录）**：基础码率（64K / 132K AAC）；
    - **普通账号登录**：稳定解锁 **192K 高品质 AAC（`30280`）**；
    - **大会员账号登录**：自动解锁源视频支持的 **Hi-Res 无损音频（FLAC，`30251`）** 与 **杜比全景声（`30250`）**，并在播放条点亮对应音质徽章（`Hi-Res` / `Dolby` / `HQ`）。
  - 支持用户配置音质偏好（自动最高 / Hi-Res 无损优先 / 192K 平衡 / 省流模式），当视频无更高音轨或解码器不兼容时自动平滑降级；
  - 完整播控：播放/暂停、拖拽缓冲、上/下一曲、倍速（0.5x~2.0x）、循环模式（列表/单曲/随机/播完停止）、播放队列（下一首插播、拖拽排序、清空、队列持久化）。
- **[P0] 无缝切歌与淡入淡出**：
  - 下一曲提前 15 秒预解析音频流并预缓冲，支持 **Gapless（无缝衔接）** 与可调时长的 **Crossfade（淡入淡出）**。
- **[P0] 响度均衡（EBU R128 / ReplayGain）**：
  - 播放/缓存时自动计算目标响度（默认 -14 LUFS），消除不同 B 站投稿间巨大的音量差异，支持开关与防削波限幅（Limiter）。
- **[P1] 发烧级音频输出与音效**：
  - 支持切换 Windows 输出设备（耳机/音箱/蓝牙/DAC），支持 **WASAPI 共享模式与独占模式（Exclusive Mode）**；
  - 内置 10 段图形均衡器（EQ，含流行/摇滚/人声/ACG/低音增强等预设）、A-B 片段复读（学歌/扒谱场景）。

### 模块 3：端侧自动音乐识别引擎（核心亮点）
- **[P0] 音乐片段自动检测与切分（Auto-Trim & Auto-Split）**：
  - **L1 元数据时间轴优先**：自动读取视频分段章节（View Points）、简介及高赞评论中的“空降歌单时间轴”，毫秒级识别精准音乐起止点；
  - **L2 端侧 AI 音频自动识别**：无时间轴时，后台异步解码 PCM 并运行本地量化 ONNX 音频事件分类模型，自动标注 `Music` / `Speech` / `Silence` 区间：
    - **单曲去杂音模式**：自动跳过片头寒暄与片尾“三连求赞”，无缝进入正歌；
    - **长视频拆单曲模式**：针对直播歌回、专辑合集，自动按说话/静音间隔切分为多首“虚拟单曲（Virtual Tracks）”，支持一键转存为歌单。
  - **可视化微调**：在播放器进度条上高亮展示“音乐区间”，支持拖拽起止滑块微调、一键恢复原长，修改结果永久本地记忆。
- **[P0] 曲目元数据自动整理（标题清洗 + 听歌识曲）**：
  - **智能标题清洗**：本地规则引擎自动剥离 `【...】`、`4K`、`Hi-Res`、`纯享`、`翻唱` 等冗余标签，自动拆解标准 `歌名` 与 `歌手/演绎者`；
  - **声学指纹自动识曲**：针对无规范标题视频或拆出的歌回切片，自动截取音乐核心段（10~15 秒）提取 Chromaprint 声学指纹，客户端直连 **AcoustID / MusicBrainz** 免费开放库自动识别原曲信息；
  - **[P1] 高精度识曲扩展（BYOK）**：预留设置项，允许高级用户填入个人 API Key（如 ACRCloud / AudD）以大幅提升华语翻唱、Live 与新歌识曲命中率。
- **[P0] 智能歌词匹配与自动偏移校准**：
  - 依据识别后的规范歌名/歌手自动拉取公开歌词（支持 LRC 逐行、逐字、原文+中文翻译/罗马音音译，并支持回退读取 B 站 CC 字幕）；
  - **联动核心细节**：当某曲目自动裁剪了前 `N` 秒非音乐片头时，歌词引擎自动叠加 `+N` 秒偏移，并支持用户手动 `±0.5s` 微调并记住。

### 模块 4：纯客户端智能推荐系统（新增核心）
完全不依赖自有后端服务器，坚持**离线优先计算 + 后台低频增量建库**，在客户端本地闭环运行：
- **[P0] 每日推荐（Daily 30）**：
  - 按本地日期自动生成 30 首专属推荐歌单，**同日重开结果稳定不乱跳**；点击“换一批”时优先切换未曝光候选，并保留 **7 天曝光去重窗口**；
  - 融合长期偏好、近期漂移、收藏/自建歌单、搜索点播与探索配额，并展示**与主贡献因子对齐的可解释推荐理由**（如 *“你喜欢的歌手 · XXX”* / *“符合你的「城市流行」偏好”* / *“近期投稿”* / *“收藏回顾”*）。
- **[P0] 私人漫游（无限电台 FM）**：
  - 一键开启无限流式播放；顺着当前曲目与当下会话意图动态续播，强调情绪与风格连贯；
  - **实时会话纠偏**：播放中手动切歌或点“不喜欢”时，立即截断并重排后续预加载队列，且严禁将刚被跳过的曲目作为下一批种子。
- **[P0] 分级显式反馈与可撤销管理**：
  - 在推荐列表与播放器内支持四档显式反馈：**多推荐类似歌曲**、**少推荐类似歌曲**、**少推荐这位歌手**、**不再推荐这首歌（屏蔽）**；
  - 提供“管理推荐反馈”面板支持随时一键撤销，所有反馈与屏蔽状态统一持久化在 `lemusic-core` 的 SQLite 中（纳入本地备份与跨端移植范围，不依赖前端易失缓存）。
- **[P1] 双层候选池扩展 & 场景时段歌单（Daylist）**：
  - 在 V1 认证音乐厂牌高纯净本地曲库的基础上，按可开关策略平滑扩展 **B 站关联图谱 / 已关注音乐 UP 主新作 / ACG 与翻唱长尾召回**，兼顾主流正版音质与 B 站特色小众内容；
  - 支持单曲右键“以此曲开启相似电台”，并将分时段偏好（清晨/工作/傍晚/深夜）纳入排序因子，自动切换对应氛围的推荐池。
- **[P1] 本地听歌报告与画像透明度**：
  - 提供“我的音乐画像”页：展示常听风格标签、最爱歌手/UP 主、活跃听歌时段、累计听歌时长；支持一键重置画像（可选保留或清空播放历史）或屏蔽特定歌手/UP 主/关键词，算法完全透明可控。

### 模块 5：跨平台歌单导入与迁移引擎（新增核心）
让老用户 3 分钟把旧音乐软件的歌单完整搬进 LeMusic：
- **[P0] 多平台与多格式入口**：
  - **公开链接直导入**：支持粘贴 **网易云音乐、QQ 音乐、酷狗音乐、Spotify** 公开歌单分享链接，客户端本地解析歌单元数据（歌名、歌手、专辑、原曲时长）；
  - **纯文本批量导入（万能兜底）**：支持粘贴 `歌名 - 歌手`、`歌手 - 歌名` 或直接粘贴主流平台“分享文字歌单”内容，自动智能识别分隔符；
  - **标准文件导入**：支持导入 `.m3u` / `.m3u8`、`.csv`（兼容 Exportify / TuneMyMusic 导出）、`.json`（兼容 LX Music / Listen1 / MusicFree 备份文件）。
- **[P0] B 站音源后台智能匹配队列**：
  - 采用低并发令牌桶队列在后台逐首搜索 B 站候选视频，通过**多维加权评分算法**自动挑选最佳音源（优先原版/官方 MV/高音质纯享，规避解说、鬼畜、教学、伴奏误匹配）；
  - 支持导入前勾选偏好策略（如 *优先官方/原唱* vs *允许高质量翻唱/Live*）。
- **[P0] 匹配置信度分级与人工兜底工作台**：
  - 导入任务支持暂停/继续/断点续传；
  - 匹配结果自动分为三类：
    1. **高置信度（绿色）**：自动入库歌单；
    2. **待确认（黄色）**：列出 Top 5 B 站候选视频，用户可点击小喇叭原地试听、一键切换音源；
    3. **未匹配（红色）**：支持修改关键词重新搜索或导出未匹配清单。

### 模块 6：QQ 音乐风桌面 UI 与 Windows 原生深度集成
- **[P0] QQ 音乐桌面版风格布局与沉浸播放页**：
  - 整体视觉与交互深度参考 **QQ 音乐桌面版**：浅灰固定左侧导航栏 + 纯白高留白主内容区 + 标志性**翡翠绿（`#1ECE9A`）**高亮体系（同步支持深邃暗黑模式与多套主题色切换）；
  - 顶部无边框自定义通栏标题栏（导航箭头 + 胶囊搜索框 + 右侧 B 站账号头像/换肤/设置/窗控）；
  - 底部固定播放栏采用 QQ 音乐极具辨识度的**全宽顶边细进度条** + 居中翡翠绿圆形播放主按钮 + 右侧滑出式播放队列抽屉；
  - **上滑全屏沉浸播放页**：点击左下角封面平滑上滑展开，实时提取封面主色调渲染动态高斯模糊流光背景、大封面/黑胶唱盘切换、居中大字逐行/逐字滚动歌词、实时音频频谱可视化。
- **[P0] Windows 桌面悬浮歌词**：
  - 独立无边框置顶透明窗口；支持位置拖动、锁定后**鼠标完全穿透**（不遮挡游戏/文档点击）、字体/字号/配色/双行显示/描边透明度自定义。
- **[P0] 系统级交互集成**：
  - **Windows SMTC 原生对接**：支持键盘多媒体物理键、Windows 锁屏/音量浮窗显示歌名封面与切歌、**任务栏悬停缩略图快捷控制按钮**（上一首/播放暂停/下一首）；
  - **全局快捷键**：支持高度自定义（切歌、暂停、加减音量、收藏当前曲、显隐桌面歌词、呼出迷你窗），支持检测键位冲突；
  - **迷你悬浮窗 & 系统托盘**：支持关闭主窗口最小化到托盘常驻，支持贴边紧凑迷你播放条。

### 模块 7：本地曲库、缓存与混合管理
- **[P0] 歌单与曲库体系**：
  - 自建歌单（封面自定义、简介、分组文件夹、拖拽排序、批量多选、歌单内实时搜索与去重）、“我喜欢”、最近播放历史；
  - 曲目右键菜单：跳转原 B 站视频页、查看/编辑识别区间、切换 B 站替换音源（防原视频失效）、查看音频技术信息（码率/编码/采样率/响度 LUFS）。
- **[P0] 本地缓存与离线畅听**：
  - 边播边存，支持设定缓存目录与最大磁盘上限（如 2GB / 5GB / 10GB，超限按 LRU 自动清理未收藏缓存）；
  - 支持对整个歌单执行“一键缓存离线听”（仅本地播放使用，带合理限流）。
- **[P1] 本地音乐混合管理 & 指纹去重**：
  - 支持扫描本地硬盘文件夹（`.flac`/`.mp3`/`.wav`/`.m4a`/`.ogg`），读取内嵌标签与封面，与 B 站曲目混排在同一歌单中；
  - 支持基于 Chromaprint 指纹检测歌单中的重复歌曲（即使标题和 UP 主不同）并一键清理。

### 模块 8：B 站账号体系、安全与去中心化同步
- **[P0] B 站个人账号扫码登录（核心体验升级）**：
  - **免登录体验 + 扫码登录增强**：游客模式可直接使用全部基础功能；点击侧栏头像可弹出 **B 站官方扫码登录弹窗**（手机 B 站客户端扫码确认，无需在第三方输入密码）。
  - **登录后解锁的完整权益**：
    1. **高音质解锁**：普通账号解锁 **192K 高品质**，大会员账号依据自身合法权限解锁 **Hi-Res 无损（FLAC）** 与 **杜比全景声**（搭配 WASAPI 独占模式实现真无损输出）；
    2. **个人资产打通**：一键拉取并同步个人**公开 + 私密收藏夹**、稍后再看、关注 UP 主列表；
    3. **互动回馈 UP 主**：支持在播放器内一键对原视频执行 **点赞 / 收藏进 B 站收藏夹**；
    4. **推荐与抗风控增强**：为智能推荐增加“已关注音乐 UP 主新作雷达”召回通道，并大幅提升搜索与跨平台批量导入歌单时的接口稳定性。
  - **会话无感保活与严格安全隔离**：支持官方 `refresh_token` 静默续期防掉登录；所有凭证（`SESSDATA`、`bili_jct`、`refresh_token`）仅加密存于 **Windows Credential Manager（系统凭据管理器）**，且网络层强制白名单隔离——**仅允许向 `*.bilibili.com` / `*.bilivideo.com` 发送登录态**，绝不向任何第三方服务泄露。
- **[P1] 数据备份与零服务端多端同步**：
  - 一键导出/导入完整本地数据包（`.lemusic.json`：含歌单、虚拟切分点、自定义标题、听歌画像、推荐屏蔽词）；
  - 支持通过用户自有 **WebDAV**（坚果云、群晖/飞牛 NAS、Alist）或 **GitHub Gist** 自动增量同步配置。

---

## 四、松耦合纯客户端技术架构设计（Windows 首发 · 多端可移植）

### 4.1 架构核心原则：核心引擎与界面/平台彻底松耦合（Hexagonal Architecture）

为了确保当前 Windows 桌面端做到极致的同时，未来能够低成本移植到 **macOS、Linux、Android、iOS、Web 或其他 UI 框架（如 Flutter / 原生 WinUI / SwiftUI）**，工程采用 **Cargo Workspace 多 Crate 分层 + 端口适配器（Ports & Adapters）** 模式，在**编译期强制切断耦合**：

1. **核心层零 UI / 零 OS 依赖红线**：
   - 核心引擎 `lemusic-core` 及所有业务 Crate（解析、解码、DSP、AI 识别、推荐、导入、存储）**严禁引入 `tauri`、`windows` 或任何前端/系统专属依赖**；
   - 核心可以完全脱离界面以 **Headless 模式**独立编译与运行，方便自动化回归测试与 CLI 调试。
2. **核心 ↔ 界面通信契约（Command / Query + Event Bus）**：
   - **上行（UI → Core）**：界面仅通过强类型、可序列化的 `AppCommand`（如 `PlayTrack`、`Seek`、`Search`、`StartImport`、`StartQrLogin`）与 `AppQuery` 驱动核心，所有业务状态机与数据一致性完全收敛在 Core 内；
   - **下行（Core → UI）**：核心通过抽象的 `EventSink` 单向广播标准化 `CoreEvent`（如 `PlaybackStateChanged`、`ProgressTick`、`SpectrumFrame`、`RecognitionDone`、`ImportProgress`、`AuthChanged`），UI 层仅做响应式渲染，不存放复杂业务逻辑；
   - **前端同样解耦**：Web UI 不在组件里散落调用 Tauri `invoke`，而是统一通过抽象的 `CoreTransport` 接口通信（默认挂载 `TauriTransport`，可无缝替换为 `WebSocketTransport` 或 `MockTransport` 脱离桌面壳子独立开发界面）。
3. **系统能力反向依赖注入（Platform Ports Traits）**：
   - 所有操作系统相关能力在 `lemusic-domain` 中定义为 Trait（接口），由各端平台 Crate 注入实现：

| 平台能力 Trait（Port） | Windows 首发实现 (`lemusic-platform-win`) | 未来 macOS / Linux 移植 | 未来 Android / iOS 移植 |
| :--- | :--- | :--- | :--- |
| **`AudioOutputBackend`** | `cpal` (Windows WASAPI 共享/独占) | CoreAudio / ALSA-PipeWire | Oboe (AAudio) / AVAudioEngine |
| **`SecretStore`** | Windows Credential Manager (DPAPI) | macOS Keychain / Linux Secret Service | Android Keystore / iOS Keychain |
| **`SystemMediaBridge`** | Windows SMTC + 任务栏缩略图按钮 | MPNowPlayingInfoCenter / MPRIS | Android MediaSession / iOS MediaPlayer |
| **`PathProvider`** | `%LOCALAPPDATA%\LeMusic` 或便携目录 | `~/Library/Application Support` / XDG | App Private Storage |

4. **未来跨端移植复用率评估**：
   - **移植至 macOS / Linux 桌面端**：仅需实现 4 个平台 Trait，**复用 95%+ 代码**（全部 Rust 核心 + 全部 QQ 音乐风桌面前端 UI）；
   - **移植至 Android / iOS 移动端**：通过 **`UniFFI`** 或 **`flutter_rust_bridge`** 直接将 `lemusic-core` 编译为 `.so` / `.xcframework` 静态库接入，**100% 复用全部核心业务（B 站解析、AI 音乐识别、推荐引擎、跨平台歌单匹配、SQLite 存储与缓存）**，仅需编写移动端 UI 与 4 个平台 Trait。

### 4.2 Windows 首发单文件纯 `.exe` 技术栈定型

在严格遵守上述松耦合架构的前提下，Windows 首发壳子选用 **Tauri 2 + 全静态编译 Rust Workspace**，实现 **“编译后仅产出 1 个独立的纯 `LeMusic.exe`，零外挂 DLL/模型目录，双击即跑”**：

| 层次 | 选型 | 选型核心理由（重点保障单 `.exe` 产出） |
| :--- | :--- | :--- |
| **桌面容器** | **Tauri 2**（复用 Windows 内置 WebView2） | 前端 HTML/CSS/JS/图标全部编译打包进 `.exe` 内部资源段；Windows 10/11 系统自带 WebView2，**产物即为单个 `LeMusic.exe`（无需附带任何 `.dll` 或资源目录）** |
| **前端界面层** | **Vue 3 + TypeScript + Pinia + Tailwind CSS**（或 React 19） | 高度还原 QQ 音乐桌面版细腻动效与组件交互，Canvas/WebGL 流畅渲染频谱与波形，支持主窗口 + 独立桌面歌词窗 + 迷你窗 |
| **原生音频引擎（全静态）** | **Rust：`symphonia`（解码）+ `cpal`（WASAPI 输出）+ `ebur128`（响度）+ 自定义 DSP** | **100% 纯 Rust 静态编入 `.exe`，零 FFmpeg/外部 DLL 依赖！** 音频流由 Rust 直接带 Header 拉取、边存缓存边解码直出 WASAPI，原生支持 Hi-Res 无损独占输出、Gapless/Crossfade 与实时频谱 |
| **端侧 AI 识别（零 DLL）** | **纯 Rust 推理引擎 `tract-onnx`（首选）或静态链接 `ort` + `include_bytes!` 内嵌 INT8 模型** | **`tract-onnx` 为 100% 纯 Rust 实现的 ONNX 推理框架**，静态编入 `.exe`，彻底告别 `onnxruntime.dll`；约 4~5MB 的 INT8 量化 YAMNet 模型直接通过 Rust `include_bytes!()` 内嵌进 `.exe` 内存段，运行时零文件释放 |
| **声学指纹（全静态）** | **`rusty-chromaprint`（纯 Rust 实现）** | 零 C/C++ 外部库与 DLL 依赖，直接对内存 PCM 生成标准 Chromaprint 指纹 |
| **本地数据库（全静态）** | **`rusqlite`（开启 `bundled` 特性）** | 将 SQLite 3（WAL + FTS5）直接静态编译进 `.exe`，无需外挂 `sqlite3.dll` |
| **Windows 原生集成** | **`windows-rs` + CRT 静态链接（`+crt-static`）** | 原生实现 SMTC、任务栏缩略图按钮、Credential Manager、桌面穿透窗口；开启 MSVC 运行库静态链接，确保干净 Windows 环境双击 `.exe` 不报缺少 `vcruntime140.dll` |

#### 单文件 `.exe` 打包与数据目录策略
- **编译最终产物**：仅 **1 个 `LeMusic.exe`**（预计体积约 **18~28 MB**，已包含前端 UI、Rust 音频引擎、SQLite、纯 Rust AI 推理引擎与内嵌 4~5MB 量化音乐识别模型）。
- **纯净绿色数据存储**：运行时不在系统注册表写垃圾项；默认优先检测 `.exe` 同级目录是否存在 `portable` 标记（有则存同级 `LeMusic_Data/` 实现 U 盘随身带走），否则统一存入 `%LOCALAPPDATA%\LeMusic\`（存放 SQLite 数据库与本地音频缓存），保持单 `.exe` 极简整洁。

### 4.3 松耦合系统架构图（Core / Adapters / UI Shell 三层分离）

```mermaid
flowchart TD
    subgraph Shells["可替换 UI 壳层 (仅负责展示与转发，零业务逻辑)"]
        WinUI["Windows 首发壳: Tauri 2 + QQ音乐风 Web UI (单 exe)"]
        FutureMobile["未来扩展壳: Android / iOS (Flutter / Native via UniFFI)"]
        FutureMac["未来扩展壳: macOS / Linux (Tauri 2 复用同套 UI)"]
    end

    Bridge["统一解耦协议边界: AppCommand / AppQuery (上行) + CoreEvent Bus (下行)"]

    subgraph Core["lemusic-core: 100% 平台无关纯 Rust 核心引擎 (Cargo Workspace)"]
        Facade["Core Facade & 播放/任务状态机"]
        Audio["lemusic-audio (Symphonia 解码 / EBU R128 / 10段EQ / Crossfade / FFT)"]
        Recog["lemusic-recognizer (L1时间轴 / L2 纯Rust DSP与可选ONNX槽位 / 标题清洗 / Chromaprint)"]
        Recom["lemusic-recommender (三层本地画像 / 厂牌曲库与混合召回 / 日推与FM双轨排序 / 可撤销反馈)"]
        Import["lemusic-importer (多平台歌单解析 / B站多维加权匹配队列)"]
        Prov["lemusic-provider (B站 WBI / 扫码登录 / DASH / 收藏夹 / 限流)"]
        Store["lemusic-storage (SQLite WAL+FTS5 / LRU 磁盘缓存)"]
    end

    Ports["平台能力抽象接口 (Platform Ports Traits: AudioOutput / SecretStore / MediaBridge / Paths)"]

    subgraph Adapters["可替换 OS 平台适配器层"]
        WinAdapter["lemusic-platform-win (WASAPI / SMTC / Credential Manager / 桌面穿透 / 热键)"]
        OtherAdapter["未来适配器: macOS / Linux / Android / iOS"]
    end

    External["外部直连网络 (B站 API & CDN / 公开歌单 / AcoustID / 公开歌词库)"]

    WinUI <--> Bridge
    FutureMobile -.-> Bridge
    FutureMac -.-> Bridge
    Bridge <--> Facade
    Facade --> Audio
    Facade --> Recog
    Facade --> Recom
    Facade --> Import
    Facade --> Store
    Audio --> Prov
    Recog --> Audio
    Recog --> Prov
    Recom --> Prov
    Import --> Prov
    Audio --> Ports
    Facade --> Ports
    Ports --> WinAdapter
    Ports -.-> OtherAdapter
    Prov --> External
    Recog --> External
    Import --> External
```

---

### 4.4 核心子系统深度技术设计

#### 子系统 A：端侧自动音乐识别流水线（Auto-Recognition Pipeline）
为保证“点击即播、零阻塞等待”，识别流程与播放流程解耦并异步协同：

```mermaid
flowchart LR
    Input["新曲目进入播放/导入队列"] --> L1{"L1 检查章节/简介/评论时间轴"}
    L1 -- "命中有效时间轴" --> SaveSeg["写入精准音乐区间 (耗时 < 100ms)"]
    L1 -- "无时间轴" --> Decode["Symphonia 解码缓存音频为 16kHz 单声道 PCM"]
    Decode --> ONNX["纯Rust DSP声学分析 / 可选ONNX(YAMNet)分类后端 (零DLL)"]
    ONNX --> Post["后处理状态机 (平滑滤波 / 合并短间奏 / 过滤 < 20s 杂音)"]
    Post --> SaveSeg
    ONNX --> Embed["同步提取音频风格向量 (Audio Embedding) 存入 SQLite"]
    SaveSeg --> TrimPlay["播放器自动定位 trim_start 与 trim_end"]
    SaveSeg --> TagClean["标题噪声清洗 + 判断是否需要指纹识曲"]
    TagClean -- "标题不规范或歌回切片" --> FP["截取音乐中段 15s 计算 Chromaprint 指纹 -> AcoustID/BYOK"]
    TagClean -- "标题已规范" --> Lyric["匹配公开歌词 + 自动补偿 trim_start 偏移量"]
    FP --> Lyric
```

- **模型选型与资源评估（分阶段可插拔架构）**：
  - 通过 `MusicClassifierBackend` Trait 隔离分类与声学向量后端，零外部 DLL 依赖：
    - **V1 内置主力（纯 Rust DSP 引擎 `AcousticDspClassifier`）**：基于 16kHz 音频帧的 24 频带能量分布、频谱质心、平坦度、低频能量比、过零率方差与 RMS 能量，单首 4 分钟音频 CPU 耗时 `< 200ms`，同步完成音乐/人声/静音切分并输出 **32 维归一化声学风格向量（音色/节奏特征）**；
    - **V1.5+ 可选进阶槽位（`tract-onnx` + INT8 量化 YAMNet）**：预留 ONNX 推理后端，内嵌 4~6MB 量化模型输出 521 类 AudioSet 概率与高维 Embedding，进一步提升复杂播客/Live 场景的切分精度与声学表征能力。
  - 后处理状态机关键参数：帧步长 `0.48s~0.5s`，中值平滑滤波，允许曲中短暂说话/留白合并，丢弃 `< 20s` 的孤立 BGM 片段；长视频（`> 10 分钟`）若检出 `≥ 2` 段独立音乐区间，自动提示用户“检测到 N 首独立音乐，是否拆分为虚拟歌单”。

#### 子系统 B：纯客户端智能推荐系统详细设计（Zero-Backend Recommender）
在零自有服务端与 B 站风控双重约束下，推荐系统采用 **“离线优先本地曲库 + 严格噪声净化与实体归一化 + 三层时间衰减画像 + Daily 30 / FM 双轨排序 + 分级可撤销反馈”** 架构：

1. **候选池边界与分阶段召回架构（Catalog & Recall）**：
   - **V1 核心基线（已落地：高纯净认证厂牌本地曲库）**：
     - 后台静默同步 7 家 B 站官方机构认证音乐厂牌账号（索尼音乐中国、杰威尔音乐、相信音乐、环球音乐中国、华纳音乐国际、华研国际音乐、滚石唱片；未预设 `mid` 的账号首次联网精确匹配 `official_verify.type == 1` 企业认证号后持久化），**仅同步元数据，不预下载音频**，彻底规避实时拉流触发风控与杂视频污染；
     - 本地推荐排序直接基于 SQLite 缓存曲库毫秒级离线完成，不因网络抖动阻塞界面。
   - **V1.5/V2 双层混合召回演进（规划：补齐 ACG / 翻唱 / 独立音乐）**：
     - 保留认证厂牌本地池作为**高纯净底盘**，新增可按策略开关的扩展召回层（受独立请求预算与严格准入过滤约束）：
       1. **B 站原生关联图谱（`archive/related`）**：从用户高权重喜爱曲目抽样种子扩展，复用 B 站全站协同过滤覆盖独立音乐/ACG/Live；
       2. **已关注音乐 UP 主新作雷达**：登录态下低频增量拉取关注列表中音乐分区 UP 主的新投稿；
       3. **本地曲库遗珠唤醒**：从用户收藏夹与跨平台导入歌单中召回“久未播放但历史高分”的曲目（占比受配额约束）。

2. **B 站音源准入过滤、同曲多版本去重与标签特征工程**：
   - **严格非音乐噪声过滤（Admission Filter）**：
     - 时长硬约束：`75s ~ 660s`（排除短视频片段、预告片与超长演唱会合集）；
     - 分区与意图校验：必须命中 B 站音乐分区（`tid` 白名单）或标题显式包含 `MV / Official Audio / 歌词版 / 单曲 / 主题曲` 等正曲信号；
     - 黑名单词表剔除：命中 `预告 / 花絮 / 访谈 / 专访 / 幕后 / 合集 / 串烧 / 盘点 / 广告 / 教学 / 片段 / Reaction / Teaser / Trailer / Vlog / 伴奏 / 翻唱(厂牌池) / 混剪 / 巡演开票 / Shorts` 等词直接过滤；
     - 失效与不可播过滤：自动剔除 `is_invalid = 1` 及受限/无可用音频流曲目；多 P 视频默认索引规范单曲分 P，用户拆分的长歌回虚拟单曲反哺用户画像但不污染公共厂牌池。
   - **同曲异源实体归一化（Canonical Song Key）**：
     - 定义归一化主键 `key(track) = norm(artist) + ":" + norm(strip_version_tags(title))`（剥离 `(Live)`、`现场版`、`官方MV`、`歌词版`、`音源版`、`(Remix)`、`Official Audio/Music Video` 等版本后缀及标点大小写）；
     - 该主键统一用于**候选去重、近期播放降权、7 天曝光去重以及“不再推荐”跨版本屏蔽**，避免“屏蔽了 MV 版，明天又推 Live 版”或单日出现同一首歌多个版本。
   - **多源受控词表标签提取与稀疏缓解**：
     - 维护受控多维音乐标签词典（覆盖语种、曲风流派、情绪氛围、场景、年代、节奏、人声/器乐、版本形态、主题与影视/ACG 等 115+ 标准类目及中英文别名），采用**仅显式证据原则**与 **ASCII 英文词边界匹配**（如避免 `pop` 误匹配 `popular`）；
     - 按来源可靠性分级赋权：**B 站视频 Tag（`1.0`）> 原始标题（`0.85`）> 专辑名（`0.55`）> 视频简介前 350 字（`0.45`）> 歌词前 1500 字（`0.25`）**；
     - **稀疏度与准确性演进项（V1.5）**：① 引入曲库级 **IDF 逆文档频率降权**，防止“流行/国语/爱情”等泛标签淹没细分风格；② 扩大后台空闲期 B 站 `video_tags` 异步补全覆盖率，降低官方 MV 零标签比例；③ 增强英文标题与合作曲（`A feat. B` / `A & B`）的歌手解析，减少落入 `"未知歌手"` 导致的艺人偏好和打散上限失效。

3. **三层时间衰减用户画像、信号卫生与显式反馈闭环（存 SQLite）**：
   - **行为与资产信号权重规范**：
     - 显式资产：加入“我喜欢”（`+8.0`）、加入自建/导入歌单（`+6.0`）；
     - 主动高意向：搜索结果主动点播 `SearchPlay`（`+5.0`，30 天半衰期）；
     - 播放隐式反馈（按**真实累计收听时长**而非单次播放头位置判定，防止拖动进度条直奔副歌误判）：单曲循环 `Repeat`（`+4.0`）、高完播 `≥ 90%`（`+3.0`）、常规完播（`+1.0`）；分级切歌跳过 `< 10s`（`-5.0`）、`10~30s`（`-3.0`）、`≥ 30s` 提前切（`-1.0`）；同时区分 FM 主动切下一首与切换歌单/退出软件。
   - **三层时间衰减兴趣向量**：
     - **长期稳定画像（`Long`）**：半衰期 30 天，决定用户的底色口味与歌手偏好；
     - **近期兴趣漂移（`Week`）**：最近 7 天窗口，半衰期 3 天，捕捉阶段性循环风格；
     - **当下会话意图（`Session`）**：最近 3 小时内近 8 次播放，按 `0.78^i` 指数衰减，主导私人漫游的即时氛围走向；
     - **时段偏好画像（`TimeSlot`，V1.5 接入排序）**：按本地时间划分为 4 档（清晨 06~10 / 白天工作 10~18 / 傍晚放松 18~22 / 深夜 22~06），统计各时段标签分布并在样本不足时向 `Long` 平滑回退。
   - **分级显式负反馈与可撤销闭环**：
     - `more`（多推同类：`+12.0`）、`less`（少推同类：`-12.0`）、`less_artist`（少推该歌手：歌手分 `-50.0`）、`dislike`（按 `track_id` 与 `canonical key` 双重屏蔽，永久生效直至撤销）、`undo`（撤销该曲全部反馈并立即重算）；
     - 反馈记录与撤销历史**统一以 Core SQLite 为唯一数据源**（禁止仅存于前端 `localStorage`），保障便携模式、数据备份导出及跨端移植一致性。

4. **声学向量（`AudioEmbSim`）的缺失特征归一化与演进策略**：
   - **核心约束**：未播放过的新候选曲目尚未下载音频，无法直接获得 `audio_embedding`。为避免“老歌白拿声学加分、新歌恒为 `0`”的偏差：
     - **缺失值权重归一化**：当候选缺少 `audio_embedding` 时，仅在有效特征集合上做加权归一化，或将 `AudioEmbSim` 专项用于**本地遗珠/已分析曲库**重排；
     - **V1.5 声学泛化方案**：基于用户已播放并分析过的同歌手/同标签曲目计算**歌手级与标签级声学原型向量（Centroid）**，为未分析新歌提供近似声学先验；可选在空闲低带宽时仅对 Top-K 高潜候选做短片段预分析。

5. **冷启动策略与异常降级机制**：
   - **零历史冷启动（0 行为）**：优先复用用户已导入歌单 / 同步的 B 站收藏夹构建初始画像；若均为空，则按曲库先验质量（播放量对数、近期发布新鲜度）与多厂牌均衡打散输出，并在首次进入推荐页提供可选的 3~5 个初始曲风/语种快选。
   - **弱画像平滑（1~5 条记录）**：引入置信度系数 $\alpha = \min(1, N / N_0)$ 逐步放开个性化权重，避免用户偶然误点一首歌导致整页日推被单一风格锁死。
   - **建库未就绪/风控降级**：首次启动若本地曲库为空，同步等待设置上限（如 15s）防界面卡死；遇 B 站 `-412`/`-352` 限流或无网时，保留已有本地池离线出单，并在空池时清晰提示登录重试或一键跳转音乐馆热榜兜底。

6. **Daily 30 与私人漫游（FM）双轨精排、配额打散与可解释性**：
   - **特征归一化与双轨打分公式**（所有正向亲和度分量统一压至 `[0, 1]` 或经 `tanh`/clip 饱和截断至 `[-1, 1]`，防止单一热度或高频歌手碾压）：
     - **每日推荐（Daily 30，侧重长期稳定偏好 + 艺人 + 探索）**：
       $$\text{Score}_{\text{daily}} = 35\cdot\text{LongSim} + 20\cdot\text{WeekSim} + 25\cdot\text{ArtistPref} + 10\cdot\text{AudioSim}^* + 10\cdot\text{TimeSlotPref} + \text{Prior} + \text{Jitter}_{\text{day}} - \text{Penalties}$$
     - **私人漫游（FM，侧重当前种子连贯 + 会话即时情绪）**：
       $$\text{Score}_{\text{fm}} = 30\cdot\text{SeedSim} + 25\cdot\text{SessionSim} + 15\cdot\text{LongSim} + 10\cdot\text{WeekSim} + 10\cdot\text{ArtistPref} + 10\cdot\text{AudioSim}^* + \text{Prior} + \text{Jitter}_{\text{fm}} - \text{Penalties}$$
     - 其中 $\text{AudioSim}^*$ 在候选缺少声学向量时按有效特征重归一化（或采用歌手/标签声学原型），不直接产生“老歌溢价”；`Prior` 为播放量对数先验（上限截断）+ 30 天新作新鲜度加分；`Penalties` 包含：近期已播强惩罚（FM 权重远高于日推）、7 天日推曝光惩罚（`seen`）、用户未偏好“现场/混音”版本时的版本降权；`Jitter` 为确定性哈希扰动（日推绑定 `本地日期 + generation + track_id` 保证同日稳定，“换一批”递增 `generation`）。
   - **结构化配额与多样性打散（Slot Allocation & Diversity）**：
     - **Daily 30 六分组配额**（以 30 首为例）：核心强偏好（12）、喜爱歌手（6）、风格延伸（5）、30 天新作（3）、收藏回顾（2）、跨风格探索（2），确保探索与新作均匀穿插而非堆在队尾；
     - **艺人均衡约束**：同一已知歌手**不连续出现**，且单日最多 `≤ 3` 首；当候选池较小时（`≤ 2 × count`）自动平滑收紧至每轮优先分散艺人，确保连续“换一批”依然不重复且不破上限；
     - **换一批与状态一致性**：`refresh` 优先排除上一批所有 `canonical key`，耗尽未曝光曲目后再优雅回退；FM 播放绝不消耗日推的 `refresh_pending` 状态。
   - **可解释推荐理由对齐**：
     - 推荐理由必须依据**实际贡献分最高的主导特征**动态归因（而非固定 `if-else` 静态顺序），并与来源厂牌/通道标签联合展示。

7. **纯客户端工程边界与离线评测体系**：
   - **网络预算与风控退避**：启动延迟 20s 后再执行后台增量分页补全，每轮固定间隔限速（`≥ 1200ms`），单轮最多补全有限条视频标签；一旦触发 `-412`/`-352` 立即写入 `retry` 时间戳进入 **30 分钟全局冷却退避**。
   - **本地计算性能预算**：随着本地 `play_events` 积累至数万条、曲库达上万首，采用事件窗口截断 + **物化画像缓存（按行为版本号失效重算）**，确保单次日推/FM 重排耗时 `< 50ms`。
   - **离线回放与回归评测指标**：
     - 离线时间切分回放：按时间取前 80% `play_events` 构画像，评估后 20% 喜欢/高完播曲目的 `HitRate@30` 与 `NDCG@30`；
     - 健康度指标：单日最大歌手占比（`≤ 10%`）、7 天曝光重复率、曲库零标签占比、非音乐杂视频漏网率；
     - 自动化回归套件：覆盖冷启动、连续“换一批”无重复、小池均衡、FM 秒切立刻转向、负反馈与撤销、同曲多版本屏蔽一致性。

#### 子系统 C：跨平台歌单导入与 B 站智能匹配引擎
把外部歌单 `{title, artist, album, duration_ms}` 精准转化为 B 站音轨，是影响用户迁移体验的生死线。

1. **多源解析适配层（Playlist Parsers）**：
   - 网易云音乐 / QQ 音乐 / 酷狗音乐 / Spotify 公开歌单链接解析器（纯客户端模拟标准 Web 请求读取公开歌单列表；若某平台风控升级导致链接解析失败，无缝引导用户使用“一键复制文字歌单”或 `.csv`/`.m3u8` 兜底导入）。
   - 标准化输出为统一中间结构 `ImportTrackItem { raw_title, clean_title, artists[], album, duration_ms }`。

2. **多维加权 B 站音源匹配算法（Smart Bilibili Matcher）**：
   - **搜索词生成**：自动构造主查询 `"{clean_title} {primary_artist}"`（必要时回退仅查歌名或附加 `纯享`/`MV`/`无损`）。
   - **候选过滤（黑名单机制）**：若原曲名不含对应词，对候选视频标题包含 `教学 / 教程 / 扒谱 / 伴奏 / 消音 / 吉他谱 / Reaction / 解说 / 盘点 / 鬼畜 / 混剪` 的结果施加大幅降权或直接剔除。
   - **候选综合评分（满分 100 分）**：
     - **标题文本相似度（30 分）**：清洗后歌名完全包含/归一化编辑距离得分；
     - **歌手/演绎者匹配度（20 分）**：标题或 UP 主名是否包含原唱歌手（若用户勾选“允许翻唱”，翻唱标签不扣分）；
     - **时长贴合度（25 分 — 极其关键）**：原曲有 `duration_ms` 时，若 $|\Delta t| \le 10\text{s}$ 得满分；$10\text{s} < |\Delta t| \le 30\text{s}$（考虑 B 站片头片尾冗余）得 18 分；偏差超过 90 秒大幅扣分（直接排除 10 分钟解说或 30 秒高潮片段）；
     - **分区与来源权威度（15 分）**：音乐区/官方认证号/高点赞投币比加分，非音乐区降权；
     - **热度和音频质量线索（10 分）**：标题含 `Hi-Res / 无损 / 官方MV / 现场版 / 纯享` 及合理播放量加分。
   - **置信度分级与防风控队列**：
     - `Score ≥ 75`：自动匹配成功；`50 ≤ Score < 75`：标记“待人工确认”并缓存 Top 5 候选供试听切换；`< 50`：标记“未找到”。
     - 严格限流：批量导入默认并发度 `1~2`，请求间隔随机抖动 `600ms~1200ms`，并支持持久化任务状态（关机重启可断点续传），避免触发 B 站 `-412`/`-352` 限流。

#### 子系统 D：B 站账号认证、会话保活与高音质路由引擎
为保证高音质稳定加载、长期免重复扫码以及绝对的账号安全，认证与选流模块在 Rust 核心层独立封装：

1. **官方 Web 扫码登录流程（Zero-Password）**：
   - 调用 `passport.bilibili.com/x/passport-login/web/qrcode/generate` 获取 `qrcode_key` 与登录 URL，前端实时渲染二维码；
   - 以 2 秒间隔轮询 `qrcode/poll` 状态机（未扫码 → 已扫码待确认 → 确认成功 / 二维码过期一键刷新）；
   - 登录成功后从响应 Cookie 与 JSON 中提取 `SESSDATA`、`bili_jct`、`DedeUserID` 与 `refresh_token`，立即通过 `windows-rs` 写入 **Windows Credential Manager**（基于当前 Windows 用户 DPAPI 加密，不落明文文件），并请求用户信息接口刷新头像、昵称与会员状态（`vipStatus`）。
2. **Cookie 无感自动续期（防掉登录）**：
   - 应用启动及每 24 小时后台调用 `cookie_info` 接口检查是否需要刷新；若返回需刷新，利用本地保存的 `refresh_token` 按官方刷新协议完成自动续期并更新凭据库，做到一次扫码、长期稳定使用。
3. **高音质智能选流与解码兼容策略**：
   - 请求 `x/player/wbi/playurl` 时携带 `fnval=4048`（开启全部 DASH 扩展音轨，包含 `dash.flac` 与 `dash.dolby` 节点）与 `fourk=1`；
   - **音质路由优先级与兼容兜底**：

| 音质档位 | B 站音轨 ID / 节点 | 编码格式 | 所需账号权限 | 解码与输出策略 |
| :--- | :--- | :--- | :--- | :--- |
| **Hi-Res 无损** | `30251`（`dash.flac.audio`） | FLAC（最高 24-bit/96kHz+） | 大会员 + 源视频支持 | `symphonia` 原生无损解码 → WASAPI 独占 Bit-perfect 直出 |
| **杜比全景声** | `30250`（`dash.dolby.audio`） | E-AC-3 / AC-4 | 大会员 + 源视频支持 | 优先检测本地解码支持；若遇不兼容编码自动无缝回退至 Hi-Res 或 192K，避免无声 |
| **高品质 HQ** | `30280`（`dash.audio`） | AAC ~192kbps | 普通登录账号 | `symphonia` 原生解码，平衡音质与带宽的首选主力档位 |
| **标准音质** | `30232`（`dash.audio`） | AAC ~132kbps | 游客 / 登录账号 | 网络较差或省流模式使用 |
| **流畅音质** | `30216`（`dash.audio`） | AAC ~64kbps | 游客 / 登录账号 | 弱网极限保底 |

   - **严格域名隔离**：Rust `reqwest` 构建两套独立客户端——`BiliAuthClient`（仅携带用户 Cookie，强制校验目标 Host 属于 `*.bilibili.com` / `*.bilivideo.com`）与 `PublicClient`（完全无 Cookie，用于外部歌单解析、AcoustID、公开歌词请求），从代码架构上杜绝凭据外泄。

---

### 4.5 核心数据库设计（SQLite Schema 概览）

```sql
-- 1. 原始 B 站视频/本地文件源表
CREATE TABLE media_sources (
    id              TEXT PRIMARY KEY,          -- 如 'bili:BV1xx:123456' 或 'local:sha256'
    source_type     TEXT NOT NULL,             -- 'bilibili' | 'local'
    bvid            TEXT,
    cid             INTEGER,
    part_index      INTEGER DEFAULT 1,
    origin_title    TEXT NOT NULL,
    uploader        TEXT,
    uploader_mid    INTEGER,
    bili_tid        INTEGER,                   -- B 站分区 ID
    tags_json       TEXT,                      -- 视频标签 JSON
    cover_url       TEXT,
    total_dur_ms    INTEGER NOT NULL,
    analysis_status TEXT DEFAULT 'pending',    -- 'pending' | 'done' | 'failed'
    analysis_method TEXT,                      -- 'chapter' | 'comment' | 'onnx_ai' | 'manual'
    is_invalid      INTEGER DEFAULT 0,         -- 原视频是否失效
    created_at      INTEGER NOT NULL
);

-- 2. 逻辑曲目表（1 个视频源可对应 1 首或多首切分出的虚拟单曲）
CREATE TABLE tracks (
    id              TEXT PRIMARY KEY,
    source_id       TEXT NOT NULL REFERENCES media_sources(id),
    title           TEXT NOT NULL,             -- 清洗或识别后的规范歌名
    artist          TEXT NOT NULL,             -- 规范歌手/演绎者
    album           TEXT,
    trim_start_ms   INTEGER DEFAULT 0,         -- 音乐段起点
    trim_end_ms     INTEGER NOT NULL,          -- 音乐段终点
    loudness_lufs   REAL,                      -- EBU R128 响度值
    chromaprint     TEXT,                      -- 声学指纹（识曲与去重）
    audio_embedding BLOB,                      -- 声学特征向量（V1 为 32 维 DSP 向量，可扩展 ONNX Embedding）
    lyric_content   TEXT,                      -- 缓存歌词内容
    lyric_offset_ms INTEGER DEFAULT 0,         -- 额外人工偏移量
    is_user_edited  INTEGER DEFAULT 0,
    created_at      INTEGER NOT NULL
);

-- 3. 歌单与关联表
CREATE TABLE playlists (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    description     TEXT,
    cover_url       TEXT,
    origin_type     TEXT DEFAULT 'local',      -- 'local' | 'bili_fav' | 'bili_season' | 'imported'
    origin_ref      TEXT,                      -- 外部来源 ID/URL
    sort_order      INTEGER DEFAULT 0,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE playlist_tracks (
    playlist_id     TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id        TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position        INTEGER NOT NULL,
    added_at        INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, track_id)
);

-- 4. 播放行为日志（驱动纯客户端智能推荐与听歌报告）
CREATE TABLE play_events (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id        TEXT NOT NULL,
    played_at       INTEGER NOT NULL,
    hour_of_day     INTEGER NOT NULL,          -- 0~23，用于时段推荐画像
    listen_ms       INTEGER NOT NULL,          -- 真实累计收听时长（防拖动误判）
    completion_rate REAL NOT NULL,             -- 完播率 0.0 ~ 1.0
    event_type      TEXT NOT NULL              -- 'complete' | 'skip' | 'like' | 'dislike' | 'search_play' | 'repeat'
);

-- 4.1 推荐引擎状态、曲库与反馈持久化表（Core 唯一数据源，涵盖备份与便携模式）
CREATE TABLE recommendation_data (
    bucket          TEXT NOT NULL,             -- 'songs' | 'daily' | 'feedback' | 'video_tags' | 'verified' | 'updated' | 'cursor' | 'sync'
    id              TEXT NOT NULL,
    data            TEXT NOT NULL,             -- 结构化 JSON（曲库条目/日推快照与7天seen/显式反馈与撤销元数据/分页游标/限流冷却）
    PRIMARY KEY (bucket, id)
);

-- 5. 跨平台歌单导入任务表（支持断点续传与候选切换）
CREATE TABLE import_jobs (
    id              TEXT PRIMARY KEY,
    platform        TEXT NOT NULL,             -- 'netease' | 'qq' | 'kugou' | 'spotify' | 'text' | 'file'
    target_playlist TEXT NOT NULL,
    total_count     INTEGER NOT NULL,
    matched_count   INTEGER DEFAULT 0,
    status          TEXT NOT NULL,             -- 'running' | 'paused' | 'completed'
    created_at      INTEGER NOT NULL
);

CREATE TABLE import_job_items (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id          TEXT NOT NULL REFERENCES import_jobs(id) ON DELETE CASCADE,
    raw_title       TEXT NOT NULL,
    raw_artist      TEXT,
    raw_duration_ms INTEGER,
    match_status    TEXT DEFAULT 'pending',    -- 'pending' | 'auto_ok' | 'review' | 'failed'
    match_score     REAL,
    selected_bvid   TEXT,
    candidates_json TEXT                       -- Top 5 候选视频 JSON，供人工一键试听切换
);

-- 6. 音频磁盘缓存索引表（LRU 管理）
CREATE TABLE audio_cache (
    cache_key       TEXT PRIMARY KEY,          -- 'bvid:cid:quality_id'
    file_path       TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL,
    quality_id      INTEGER NOT NULL,
    is_pinned       INTEGER DEFAULT 0,         -- 是否为离线收藏固定缓存
    last_accessed   INTEGER NOT NULL
);
```

---

## 五、Windows 端 UI 风格与页面结构（参考 QQ 音乐桌面版）

整体界面深度汲取 **QQ 音乐桌面版** 清爽、克制、高辨识度的视觉语言，同时去除广告、直播与冗余社交入口，做到“上手零学习成本、视觉极致纯粹”：

### 5.1 视觉与色彩规范
- **默认浅色主题（经典 QQ 音乐质感）**：左侧导航栏浅灰 `#F6F6F6` + 主内容区纯白 `#FFFFFF` + 底部播放栏纯白微投影 + 标志性**翡翠绿主题强调色 `#1ECE9A`（悬停 `#1AB888`）**，选中态使用翡翠绿实心圆角胶囊或翠绿文字高亮。
- **暗黑模式与主题切换**：一键切换深邃暗色（侧栏 `#171718` / 主区 `#1E1E20` / 翡翠绿高亮）或自定义主题强调色（支持跟随 Windows 系统深浅色）。
- **徽章与细节语言**：列表中歌曲名右侧紧跟精致圆角微标——`Hi-Res`（金边）、`HQ`（绿边）、`AI已裁剪`（浅蓝/浅绿微标，悬停展示跳过时长），视觉秩序清晰统一。

### 5.2 主窗口经典框架布局

```text
+-------------------+-------------------------------------------------------------+
|  [LeMusic Logo]   |  < >  [ 🔍 搜索歌曲/歌手/粘贴BV号或歌单链接... ]   [头像/VIP] 🎨 ⚙ - □ × |
+-------------------+-------------------------------------------------------------+
|  在线音乐          |                                                             |
|  ● 推荐 (日推/FM)  |   Hi，今日为你推荐                              [刷新一批]   |
|  ○ 音乐馆 (榜单)   |   +----------+  +----------+  +----------+  +----------+    |
|  ○ 发现雷达        |   | 私人漫游 |  | 每日30首 |  | 深夜纯音 |  | 关注新作 |    |
|                   |   +----------+  +----------+  +----------+  +----------+    |
|  我的音乐          |                                                             |
|  ♡ 我喜欢          |   歌单歌曲列表 / 搜索结果 / 跨平台导入工作台                   |
|  ⬇ 本地和缓存      |   -------------------------------------------------------   |
|  ⏱ 最近播放        |   歌曲名 [Hi-Res][AI裁剪]    歌手/UP主       来源      时长  |
|  ⇄ 导入外部歌单    |   1. 曲目 A                  歌手甲        B站原版  03:45 |
|                   |   2. 曲目 B  [▶ ♡ + ⋯]       歌手乙        歌回切分 04:12 |
|  创建的歌单   [+]  |                                                             |
|  ▸ 我的收藏歌单    |                                        (右侧浮层抽屉按需滑出:|
|  ▸ 网易云迁移歌单  |                                         播放队列 / AI识别微调)|
|                   |                                                             |
|  B站收藏夹    [↻]  |                                                             |
|  ▸ 默认音乐收藏夹  |                                                             |
+-------------------+-------------------------------------------------------------+
| ════════════════════════●━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ | <-- 全宽顶边细进度条(含AI跳过段高亮)
| [封面] 歌曲名 - 歌手      🔀  ⏮  ( ▶ )  ⏭  🔊       [Hi-Res] [音效] [词] [≡队列] |
+---------------------------------------------------------------------------------+
```

### 5.3 核心视图交互细节
1. **顶部无边框通栏标题栏（56px）**：集成历史前进/后退、居中偏左的圆角胶囊搜索框（支持下拉热搜、历史记录与剪贴板 BV/歌单链接智能嗅探），右侧为 **B 站登录头像/大会员身份徽章**、一键换肤、设置与窗口控制按钮。
2. **左侧固定导航栏（210px）**：严格按 QQ 音乐桌面版三大分组——**在线音乐**（推荐 / 音乐馆 / 发现雷达）、**我的音乐**（我喜欢 / 本地和缓存 / 最近播放 / 导入外部歌单）、**创建的歌单 & B 站收藏夹**（支持折叠、拖拽排序与一键同步）。
3. **底部固定播放栏（72px）**：
   - **全宽顶边细进度条**：贴合播放栏最上沿贯穿整个窗口，静息态 2px 极简利落，悬停加粗至 4px 并显示时间预览气泡；其中被端侧 AI 识别跳过的前奏/片尾区段以浅灰斜纹/半透明段直观标出；
   - **居中主控区**：标志性翡翠绿圆形大播放/暂停键，左右对称排布上一首/下一首、循环模式与音量弹窗；
   - **右侧工具区**：音质徽章弹窗（一键切换 `Hi-Res` / `HQ` / `标准`）、音效/EQ 开关、**“词”桌面悬浮歌词开关**、播放队列与 AI 识别微调抽屉按钮（从右侧平滑滑出，不挤压主内容区）。
4. **上滑全屏沉浸歌词页**：点击左下角专辑封面从底部平滑上滑展开；封面主色调生成细腻流光模糊背景，左侧大尺寸圆角封面/黑胶唱盘，右侧居中大字逐行/逐字翡翠绿高亮歌词（支持双语翻译、歌词微调及切换到“波形区间裁剪”面板）。
5. **独立桌面悬浮歌词窗 & 迷你窗**：无边框透明置顶窗，锁定后鼠标完全穿透不干扰办公与游戏；关闭主窗口可最小化至 Windows 系统托盘。

---

## 六、性能指标、兼容性与风险合规控制

### 6.1 Windows 性能与兼容性目标
- **系统支持**：Windows 10（1903 及以上，64 位）与 Windows 11（完整支持新版 SMTC 与系统主题跟随）。
- **分发形态**：**单一纯可执行文件 `LeMusic.exe`**（预计体积 18~28MB，零外挂 DLL、免安装、无注册表污染、双击直接运行；可选开启同级目录便携模式随 U 盘带走）。
- **核心性能指标**：
  - 冷启动进入主界面：**≤ 1.2 秒**；
  - 首帧出声耗时：在线流 **≤ 1.5 秒**，本地缓存 **≤ 100 毫秒**；
  - 后台常态播放内存占用：**≤ 150MB**（Tauri + Rust 原生音频）；
  - 端侧 AI 识别速度：单首 4 分钟音频 CPU 推理 **≤ 2.5 秒**（低优先级后台线程池运行，绝不造成播放爆音或界面掉帧）。

### 6.2 版权合规与技术风控红线
1. **严格合规边界**：
   - 坚持开源/个人学习纯客户端定位，**非商业化、无广告、不收费、无自建音频存储或转发服务器**；
   - **绝不绕过任何 B 站大会员、付费视频或版权地区限制**；
   - 保留显眼的原视频 UP 主署名与“去 B 站原页支持三连”快捷按钮。
2. **风控与接口变动应对**：
   - 将 B 站与外部歌单解析逻辑全部隔离为可插拔的 `Provider` 模块，接口变动时可快速发版修复；
   - 所有批量操作（歌单导入匹配、收藏夹全量同步）内置**自适应限速与退避重试**，发现风控错误码（`-412`/`-352`）立即降速并提示用户扫码登录或暂停。
3. **体验兜底机制**：
   - 自动识别模型置信度低时默认不裁剪，保证音乐完整不误切；
   - 歌单中原视频失效时灰显提示，提供“一键全站自动重匹配替代音源”按钮，延长歌单生命周期。

---

## 七、Windows V1.0 开发里程碑（12 周排期）

| 阶段 | 周期 | 核心交付内容 | 量化验收标准 |
| :--- | :--- | :--- | :--- |
| **M1：核心技术 PoC 验证** | 第 1~2 周 | ① Tauri 2 + 全静态 Rust 单 `.exe` 工程初始化；<br>② WBI 签名与 DASH 纯音频流解析；<br>③ `symphonia + cpal(WASAPI)` 发声 Demo；<br>④ 纯 Rust `tract-onnx` + 内嵌量化 YAMNet 检测音乐区间 Demo | 编译产出单文件 `.exe` 无外部 DLL；输入任意 BV 号纯音频稳定播放；本地模型对 10 个测试视频准确标出音乐段 |
| **M2：账号认证、原生播放与 Windows 集成** | 第 3~4 周 | B 站扫码登录（Windows Credential Manager 加密存储 + 自动续期）与 **192K/Hi-Res 高音质选流**；本地流式缓存（LRU）、响度均衡（EBU R128）、Gapless/Crossfade、队列管理、Windows SMTC + 任务栏按钮 + 全局快捷键 | 扫码登录可稳定解锁 192K / Hi-Res FLAC（大会员）并直出 WASAPI；连续播放 2 小时无断流；支持物理媒体键与锁屏控制 |
| **M3：自动音乐识别引擎落地** | 第 5~6 周 | L1 章节/评论时间轴解析 + L2 ONNX 异步切分与歌回拆分 + 标题清洗 + `rusty-chromaprint` 识曲 + 歌词匹配与偏移补偿 | 播放含废话片头视频自动跳过并歌词精准对齐；长歌回视频可一键拆为虚拟单曲歌单 |
| **M4：跨平台歌单导入与匹配引擎** | 第 7~8 周 | 网易云/QQ/酷狗/Spotify 链接解析 + 文本/M3U8/CSV/JSON 导入 + 多维加权 B 站匹配队列 + 人工试听切换工作台 | 导入 100 首主流华语/ACG 歌单，自动匹配准确率 ≥ 80%，全程无风控阻断且支持断点续传 |
| **M5：纯客户端智能推荐与沉浸 UI** | 第 9~10 周 | 三层时间衰减本地画像 + 厂牌本地曲库与混合召回架构 + Daily 30（同日稳定/7 天去重/6 组配额）与 FM（切歌即时重排）+ 分级可撤销反馈（Core SQLite 统一存储）+ 沉浸式动态流光播放页 + 桌面穿透悬浮歌词 + 迷你窗 | 通过离线时间切分回放与场景回归测试：非音乐杂视频漏网率趋近 0%、单日同歌手 `≤ 3` 首、连续换一批优先无重复、FM 秒切与屏蔽反馈实时生效且可撤销；桌面歌词锁定后完美鼠标穿透 |
| **M6：打磨测试与 V1.0 发布** | 第 11~12 周 | 失效视频一键换源、B 站私密收藏夹双向同步与一键点赞/收藏、JSON 备份、性能优化、静态单文件 `LeMusic.exe` 体积裁剪（LTO + UPX/Strip 评估）与多机兼容性测试 | 在无开发环境的纯净 Windows 10/11 机器上双击单个 `LeMusic.exe` 直接运行，无阻塞性 Bug，发布 `v1.0.0` |

---

## 八、松耦合工程目录结构（Cargo Workspace 多 Crate 分离）

通过 Rust Workspace 在编译期强制隔离核心代码、平台适配与前端壳子，确保任何核心模块都无法反向依赖 UI 或 Windows API：

```text
LeMusic/
├── Cargo.toml                        # Cargo Workspace 根配置（统一管理依赖与单 exe 静态编译选项）
├── docs/                             # 项目书、协议契约文档、测试集清单
├── crates/                           # 【核心层】100% 平台无关、UI 无关，可直接复用到所有终端
│   ├── lemusic-domain/               # 领域模型、错误码、AppCommand/CoreEvent 协议、Platform Ports Traits
│   ├── lemusic-provider/             # B 站 WBI/扫码认证/DASH/收藏夹/关联图谱 + 外部歌单链接解析器
│   ├── lemusic-audio/                # Symphonia 解码、EBU R128、10段EQ、Crossfade、FFT 频谱（无 OS 耦合）
│   ├── lemusic-recognizer/           # L1 时间轴、L2 纯 Rust DSP 32 维特征/可选 tract-onnx 槽位、标题清洗、Chromaprint
│   ├── lemusic-recommender/          # 三层本地画像、厂牌曲库同步与混合召回、标签词表、日推/FM 双轨排序与反馈闭环
│   ├── lemusic-importer/             # 跨平台歌单导入队列、多维加权 B 站音源匹配引擎
│   ├── lemusic-storage/              # SQLite(bundled) 迁移与 DAO、音频 LRU 磁盘缓存管理
│   └── lemusic-core/                 # 核心门面（组装上述所有 Crate，对外暴露唯一 Command/Event 接口）
├── platforms/                        # 【平台适配层】按操作系统隔离实现 Platform Ports Traits
│   ├── lemusic-platform-win/         # Windows 首发适配：WASAPI、SMTC、Credential Manager、桌面穿透、全局热键
│   └── (future) lemusic-platform-*/  # 未来扩展：macOS / Linux / Android / iOS 适配器
├── apps/                             # 【客户端壳层】薄 UI 壳，严禁编写核心业务逻辑
│   ├── desktop-tauri/                # Windows 首发单文件 LeMusic.exe 工程
│   │   ├── src-tauri/                # 极薄 Tauri 桥接层（把 lemusic-core 接到 Tauri Command/Event）
│   │   └── web-ui/                   # QQ 音乐风 Vue 3 / React 前端（通过抽象 CoreTransport 通信，可 Mock 独立运行）
│   │       ├── src/transport/        # CoreTransport 抽象层（TauriTransport / MockTransport）
│   │       ├── src/windows/          # 主窗口、独立桌面穿透歌词窗、迷你悬浮窗
│   │       ├── src/components/       # 播放条、波形区间裁剪条、频谱 Canvas、歌单列表
│   │       └── src/stores/           # 轻量视图状态同步（订阅 CoreEvent）
│   ├── headless-cli/                 # 无界面命令行工具（用于脱离 UI 快速验证拉流/AI识别/歌单匹配）
│   └── (future) mobile-app/          # 未来移动端工程（通过 UniFFI / flutter_rust_bridge 直接调用 crates/lemusic-core）
└── tests/                            # 脱离界面的核心自动化集成测试套件
```

---

## 九、下一步推进建议

项目书已经细化到可直接指导架构搭建与编码的粒度。如果你对这份方案整体认可，下一步推荐按以下顺序启动：
1. **确认前端框架**：Vue 3 还是 React？（Rust + Tauri 2 核心已定型，不影响底层）。
2. **进入 M1 技术验证（PoC）**：先用 1~2 天跑通两个最核心的风险点——**“B 站 WBI + DASH 纯音频直拉通过 Rust WASAPI 发声”** 与 **“本地 ONNX（YAMNet）识别视频音乐区间”**，验证无误后立即搭建完整桌面端界面。
