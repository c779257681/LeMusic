# LeMusic Web 部署与使用

首版采用个人共享曲库模式。手机和电脑打开同一个地址，共享收藏和歌单。各浏览器独立播放。原 Windows 版仍可单独使用，原有本地歌单不会自动导入。

## Docker Compose

将源码包解压至独立目录，在包含 `compose.yaml` 的目录运行下列命令。构建需要 Docker Compose v2、Linux 容器和可访问 Docker Hub、npm 与 crates.io 的网络。

```sh
docker compose up -d --build
docker compose ps
docker compose logs --tail=50 lemusic
```

打开 [本机播放器](http://127.0.0.1:8080)，访问 [健康检查](http://127.0.0.1:8080/healthz) 应看到 `{"ok":true}`。健康检查覆盖进程和曲库，不请求 B 站。主机只需运行 Docker，无需另装 Rust、Node.js、数据库或音频设备。

### 在手机上使用

默认仅允许本机访问。在 `compose.yaml` 同级新建 `.env`，将下面的示例 IP 换成运行 Docker 的主机实际局域网地址，再次执行 `docker compose up -d`。

```dotenv
LEMUSIC_BIND=192.168.1.20
LEMUSIC_PORT=8080
```

手机与主机连接同一个可信网络，浏览器打开 `http://192.168.1.20:8080`。防火墙只放行可信设备。服务未内置登录，任何可访问的人都可以修改或删除歌单。请勿直接开放公网端口。外网使用时应由带认证的 HTTPS 反向代理转发整个站点，保留 Range 请求头并关闭音频响应缓冲。

### 更新和备份

更新源码后再次运行 `docker compose up -d --build`。SQLite 数据库保存在命名卷 `music-data` 的 `/data` 目录。保持 Compose 项目名不变。执行 `docker compose down -v` 会删除数据卷。

备份时先让服务停止写入，再复制整个数据目录。下面的命令在项目目录执行，每次使用新的备份目录名。

```sh
docker compose stop lemusic
docker compose cp lemusic:/data ./lemusic-backup
docker compose start lemusic
```

恢复时先备份现有数据，停止服务，复制同一份备份目录中的数据库及其伴随文件到空的可写数据卷，确保容器内 node 用户有写权限，再启动服务。

## 浏览器操作

- 搜索歌曲、歌手、BV 号或带 BV 号的视频链接。输入 BV 号可以查看各分 P。普通关键词搜索默认使用音乐区并优先排列已识别的版权账号。
- 电脑单击选中，双击歌曲或点序号播放。空格暂停或继续。手机轻触歌曲播放，底部导航切换页面，轻触迷你播放器封面展开。
- 爱心对应固定的「我喜欢」。更多菜单可加入自建歌单。移出歌曲或删除歌单不改变已经生成的播放队列。
- 支持顺序播放、单曲循环、随机播放和队列管理。播放位置留在当前页面，关闭或刷新页面会结束当前播放。手机浏览器可能要求手动点播放或限制后台播放。
- 仅使用访客可访问的公开音源。B 站不可达、地区限制、版权限制、音源过期或浏览器缺少 AAC 支持都可能导致无法播放。遇到 502 或 504 请先检查部署主机的 DNS 和外网连接。429 表示请求受限，请稍后再试。

## 本地开发与验证

使用稳定版 Rust 和 Node.js 24.2 以上版本。Vue + Vite 构建网页，Node.js 内置 HTTP 与 SQLite 模块托管网页和曲库，常驻 Rust 子进程调用项目现有音源库。后端没有额外 npm 运行依赖。

```sh
cargo build --locked -p lemusic-web-provider
npm ci --prefix apps/web-ui
npm --prefix apps/web-ui run build
node apps/web-server/server.mjs
```

默认监听 `127.0.0.1:8080`，数据库位于 `apps/web-server/data`。直接运行时支持 `HOST`、`PORT`、`DATA_DIR` 和 `PROVIDER_BIN`。开发前端时可另开终端运行 `npm --prefix apps/web-ui run dev`，默认代理到本机 8080。

```sh
cargo test --locked -p lemusic-provider -p lemusic-web-provider
node --test apps/web-server/server.test.mjs apps/web-ui/browser.test.mjs
```

浏览器测试使用独立临时目录和模拟音源，要求先完成前端构建。默认查找 Windows Edge，其他环境通过 `CHROME_BIN` 指定 Chromium 系浏览器可执行文件的绝对路径。未找到浏览器时该组测试会跳过。部署后还应在手机与电脑实测真实音源播放、进度拖动、跨设备刷新及容器重建后的歌单保留。
