# LeMusic 网页端与多端部署说明

> 完整架构设计与接口契约见 [多端架构设计文档.md](./多端架构设计文档.md)。

## 架构概览

LeMusic 网页端直接复用纯 Rust 核心引擎 `crates/lemusic-core` + 网关库 `crates/lemusic-http` + 前端共享包 `packages/*`（**无 Node.js 服务端运行时依赖**），支持三种运行形态：

1. **Docker / NAS 自托管全时服务（推荐）**：纯 Rust `lemusic-server` 单二进制 + 静态构建的 `apps/web-app/dist`，内存占用 `< 80MB`，手机（PWA）与电脑浏览器共用同一曲库、歌单、日推画像与音频 LRU 缓存。
2. **本机直接运行 `lemusic-server`**：构建前端后单命令启动服务端。
3. **桌面客户端内置局域网伴侣**：在 Windows `LeMusic.exe` 的「设置 → 局域网网页伴侣」中一键开启，同一 Wi-Fi 下的手机/平板浏览器可直接流式听歌或无线遥控电脑 WASAPI 音箱。

---

## 方式一：Docker Compose 一键部署（推荐）

```bash
# 公网/局域网暴露前强烈建议设置访问口令
export LEMUSIC_BIND=0.0.0.0
export LEMUSIC_PORT=8080
export LEMUSIC_ACCESS_PASSWORD="your-strong-password"

docker compose up -d --build
```

- 默认仅绑定 `127.0.0.1:8080`；如需局域网或反向代理访问，设置 `LEMUSIC_BIND=0.0.0.0`。
- 数据持久化在 Docker Volume `music-data`（容器内 `/data`）：
  - `accounts.db`：多用户账号（PBKDF2-HMAC-SHA256 密码哈希）、角色与邀请码；
  - `users/<user_id>/`：每个用户完全隔离的 `lemusic.db`（歌单、我喜欢、播放历史、AI 推荐画像、设置）与 AES-256-GCM 加密的个人音源凭据 `bili_credentials.enc`；
  - `cache/`：所有用户全局共享的音频 LRU 磁盘缓存（任意用户缓存过的歌曲，其他成员播放时直接秒开复用，节省服务器流量）；
  - **旧单用户升级无缝迁移**：首次初始化管理员账号时，若检测到旧版 `/data/lemusic.db` 存在，会自动迁移到该管理员的独立目录下。
- 健康检查地址：`GET /healthz` 或 `GET /api/v1/health`。

### 环境变量说明

| 变量 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `HOST` | `127.0.0.1`（容器内 `0.0.0.0`） | 监听地址 |
| `PORT` | `8080` | 监听端口 |
| `LEMUSIC_DATA_DIR` | `./lemusic_data`（容器内 `/data`） | 账号库、各用户数据与共享音频缓存目录（兼容旧 `DATA_DIR`） |
| `LEMUSIC_WEB_DIST` | 自动探测 `apps/web-app/dist` | 网页前端构建产物目录 |
| `LEMUSIC_AUTH_MODE` | `accounts` | `accounts`（默认，多用户独立账户 + 共享缓存）或 `legacy`（旧单口令模式） |
| `LEMUSIC_REGISTRATION_MODE` | `invite_only` | `invite_only`（默认，仅邀请码注册/管理员创建）、`open`（自由注册）或 `closed`（仅管理员创建） |
| `LEMUSIC_ACCESS_PASSWORD` | 空 | 多账户模式下用于保护**首次管理员初始化**（防公网抢注）；`legacy` 模式下作为访问口令 |
| `LEMUSIC_MASTER_KEY` | 自动生成随机密钥文件 | AES-256-GCM 凭据加密与会话签名主密钥（留空自动生成 `/data/.master.key`） |

---

## 方式二：本地源码构建与开发

```powershell
# 1. 构建 PC + 手机自适应网页端（PWA）
npm.cmd --prefix apps\web-app run build

# 2. 启动纯 Rust 网页服务端
$env:HOST = "127.0.0.1"
$env:PORT = "8080"
$env:LEMUSIC_WEB_DIST = "apps\web-app\dist"
cargo run -p lemusic-server
```

浏览器访问 `http://127.0.0.1:8080`；手机端访问时支持通过浏览器菜单「添加到主屏幕」以 PWA 全屏运行，并接入系统锁屏/蓝牙耳机 Media Session 媒控。

---

## 方式四：GitHub Actions + SSH 自动部署到公网 VPS（已配置 CI/CD）

本分支已内置完整的 GitHub Actions 工作流：
- `.github/workflows/ci.yml`：每次 `push` / PR 自动运行前端 `tsc` + 构建（含 Tailwind 共享包样式防回归检测）、Linux 核心/服务端测试、Windows 全工作区测试与 Docker 镜像 `/healthz` 冒烟。
- `.github/workflows/web-cd.yml`：每次推送到 `feat/web-player`（或打 `web-v*` Tag）自动构建 Docker 镜像推送到 GHCR（`ghcr.io/c779257681/lemusic`），随后通过 SSH 自动更新公网 VPS 并校验 `/healthz` 健康状态。
- `.github/workflows/desktop-release.yml`：打 `v*` Tag 或手动触发时，自动构建 Windows 单文件 `LeMusic.exe` 并发布到 GitHub Release。

### 一次性配置步骤（VPS + GitHub Secrets）

#### 1. 在 VPS 上初始化目录与环境变量

```bash
# 确认已安装 Docker 和 Docker Compose 插件
docker --version && docker compose version

# 创建部署目录并准备 .env（CI 永远不会覆盖你的 .env）
sudo mkdir -p /opt/lemusic && sudo chown "$USER:$USER" /opt/lemusic
cat > /opt/lemusic/.env <<'EOF'
LEMUSIC_BIND=127.0.0.1
LEMUSIC_PORT=8080
LEMUSIC_ACCESS_PASSWORD=请替换成强口令
LEMUSIC_MASTER_KEY=
EOF
chmod 600 /opt/lemusic/.env
```

> 若暂不配域名反代、直接用 `http://VPS_IP:8080` 访问，可将 `LEMUSIC_BIND` 改为 `0.0.0.0` 并放行 8080 端口（**强烈建议配合 HTTPS 反代使用**，手机 PWA 安装与 Media Session 体验完整）。参考反代配置见 [deploy/Caddyfile.example](../deploy/Caddyfile.example) 与 [deploy/nginx.conf.example](../deploy/nginx.conf.example)。

#### 2. 在 VPS 上生成专用部署 SSH 密钥

```bash
ssh-keygen -t ed25519 -C "lemusic-github-cd" -f ~/.ssh/lemusic_deploy -N ""
cat ~/.ssh/lemusic_deploy.pub >> ~/.ssh/authorized_keys
chmod 600 ~/.ssh/authorized_keys
# 复制下面输出的整段私钥，下一步填入 GitHub Secret DEPLOY_SSH_KEY
cat ~/.ssh/lemusic_deploy
```

#### 3. 在 GitHub 仓库配置 Secrets

打开仓库 **Settings → Secrets and variables → Actions → New repository secret**：

| Secret 名称 | 必填 | 说明 |
| :--- | :--- | :--- |
| `DEPLOY_HOST` | 必填 | VPS 公网 IP 或域名 |
| `DEPLOY_USER` | 必填 | SSH 登录用户名（须具备执行 `docker` 权限，如加入 `docker` 组） |
| `DEPLOY_SSH_KEY` | 必填 | 上一步生成的 `~/.ssh/lemusic_deploy` 完整私钥内容 |
| `DEPLOY_PORT` | 可选 | SSH 端口，默认 `22` |
| `DEPLOY_PATH` | 可选 | VPS 部署目录，默认 `/opt/lemusic` |
| `DEPLOY_KNOWN_HOSTS` | 可选 | 固定主机指纹（`ssh-keyscan -p 22 <VPS_IP>` 输出），提升 SSH 严格校验安全性 |
| `GHCR_READ_TOKEN` | 仅私有包必填 | 若 GHCR 包设为私有，需填入带 `read:packages` 权限的 PAT；若仓库和 GHCR 镜像为公开（Public），留空即可 |

> **ARM64 VPS 提示**：默认构建 `linux/amd64` 镜像以保证 2~3 分钟极速发布。如果你的 VPS 是 ARM64（如 Oracle Cloud ARM / 树莓派），只需在 GitHub **Settings → Secrets and variables → Actions → Variables** 新增变量 `DOCKER_PLATFORMS` = `linux/arm64`（或 `linux/amd64,linux/arm64`）。

配置完成后，以后只要往 `feat/web-player` 执行 `git push`，GitHub Actions 就会自动完成测试 → 构建镜像 → 推送 GHCR → SSH 更新 VPS → 健康检查！

---

## 方式三：Windows 桌面端与局域网伴侣

```powershell
# 1. 构建桌面端前端与网页端前端
npm.cmd --prefix apps\desktop-tauri\web-ui run build
npm.cmd --prefix apps\web-app run build

# 2. 运行全工作区单元测试与 HTTP/WS 集成测试
cargo test --workspace

# 3. 编译单文件桌面端 LeMusic.exe
cargo build --release -p lemusic
```

在桌面端「设置」页中可一键启停局域网网页服务（默认端口 `19730`，可选访问口令），手机端打开网页后可在播放栏自由切换 **`本机浏览器播放`** 与 **`遥控桌面端播放`**。

### 桌面端与网页端共用同一套账户与设置

- 打开桌面端 `LeMusic.exe` 后，点击顶栏 **「云端同步」** 或进入 **「设置 → 连接云端账号」**，填入你部署好的服务器地址（如 `http://<VPS_IP>` 或 `https://music.example.com`）并用同一个账号登录。
- 连接后，桌面端与手机/电脑网页端实时共用：**账号与管理员后台（成员/邀请码）、歌单、「我喜欢」、最近播放、AI 推荐画像、主题/EQ/音质设置，以及同一账户下的扫码音源登录态**（一处扫码两边生效）。
- 桌面端音频仍保持**本机直连拉流 + 本地 WASAPI 输出 + 桌面悬浮歌词**，不会额外消耗 VPS 流量；随时可点击「断开云端」切回纯本地离线模式。
