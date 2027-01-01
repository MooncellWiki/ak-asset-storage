# Arknights Asset Storage

明日方舟（官服）游戏资源追踪、归档与解包调度服务，为 [PRTS Wiki](https://prts.wiki) 提供资源浏览、版本对比、数据表及 API/MCP 查询能力。

## 功能概览

- **Android 热更追踪与归档**：按区服轮询 Android 资源版本，将热更清单里的全部 AssetBundle 归档至 S3，按内容哈希跨服去重。
- **PC 客户端归档（可选）**：独立追踪国服、台服、韩服、日服和英文服的 PC 客户端版本与安装文件清单，按文件校验值去重归档原始文件，支持跨版本对比和历史文件下载。
- **自动触发解包**：同服已有上一版时，新 Android 资源版本会触发 [Torappu](https://github.com/MooncellWiki/torappu) 差分解包。国服解包目录里的资源清单、物品需求与剧情资源索引会自动导入。
- **Web 界面与只读接口**：内置基于 [PRTS Design](https://mooncellwiki.github.io/prts-design/) 的前端页面，提供版本列表、变更对比、资源清单、文件预览、剧情资源检索与 PC 客户端归档浏览；同时暴露 REST API（附 `/api/v1/scalar` 交互文档）和可选的 MCP 只读接口。

## 文档导航

- [DEVELOPMENT.md](DEVELOPMENT.md) — 本地开发环境搭建、日常开发、Torappu 解包目录及历史版本补录
- [CONTRIBUTING.md](CONTRIBUTING.md) — 贡献流程、代码规范、测试与 SQLx 离线缓存维护
- [e2e/README.md](e2e/README.md) — 端到端测试环境与运行方式
- [example.toml](example.toml) — 完整配置模板与字段注释

## 项目结构

服务由两个常驻进程组成：`server` 负责对外提供 Web 页面、REST API、静态解包文件与 MCP 接口；`worker` 负责轮询上游版本、下载归档、触发解包及监听导入。

- `src/api/` — Axum 路由、HTTP 接口、OpenAPI 文档、MCP 端点与内置前端托管
- `src/database/` — 基于 SQLx 的 PostgreSQL 数据访问层
- `src/external/` — 上游接口、S3 存储、SMTP 邮件、Kubernetes Job、GitHub Actions 与 `plocate` 搜索封装
- `src/service/` — `server` 与 `worker` 共用的业务流程
- `src/worker/` — 定时轮询任务与解包产物目录监听
- `src/commands/` — CLI 子命令入口
- `app/` — Vue 3 + TypeScript 前端应用
- `migrations/` — PostgreSQL 数据库迁移脚本
- `deploy/k3s/` — 本地 k3s 依赖与集群 RBAC 部署示例

## 快速开始

### 仅开发前端

无需安装 PostgreSQL、RustFS 或启动本地后端，直接将接口与资源请求代理到线上实例即可：

```bash
pnpm install
just dev-frontend
# 如需代理到其他环境，可覆盖地址：
# AK_DEV_BACKEND=https://your-instance.example pnpm dev
```

### 完整本地开发

需要先准备本地 k3s（PostgreSQL + RustFS）与配置文件，完整步骤请看 [DEVELOPMENT.md](DEVELOPMENT.md)。初始化完成后，一行命令即可在 tmux 中同时启动后端与前端：

```bash
just dev
```

### 构建镜像

Dockerfile 不负责构建前端，构建镜像前需先产出 `dist/` 并作为 `frontend` 构建上下文传入：

```bash
pnpm build
docker buildx build --build-context frontend=dist .
```

## 常用 CLI 命令

所有子命令均通过 `-c <config.toml>` 指定配置文件（默认 `config.toml`），也支持全局参数 `--worker-threads <N>`：

| 命令                                                       | 说明                                                                      |
| ---------------------------------------------------------- | ------------------------------------------------------------------------- |
| `ak-asset-storage server`                                  | 启动 Web 与 API 服务（启动时自动执行数据库迁移并维护 `plocate` 文件索引） |
| `ak-asset-storage worker`                                  | 启动后台任务：轮询新版本、归档资源、触发解包并监听导入文件                |
| `ak-asset-storage seed --csv-path <file>`                  | 从 CSV 批量导入历史 Android 版本                                          |
| `ak-asset-storage import-manifest --res-version <res>`     | 手动导入指定版本的资源清单映射                                            |
| `ak-asset-storage import-launcher-manifest <meta.json>...` | 补录一个或多个 PC 启动器历史清单                                          |
| `ak-asset-storage import-item-demand`                      | 手动导入物品需求数据                                                      |
| `ak-asset-storage import-story-usage`                      | 手动导入剧情资源引用索引                                                  |
| `ak-asset-storage version`                                 | 输出当前版本与构建提交号                                                  |

### 手动选服

Android 命令接受 `CN`、`TW`、`KR`、`JP`、`EN`，大小写均可。

```bash
ak-asset-storage worker --region JP,KR
ak-asset-storage seed --region JP --csv-path versions.csv
ak-asset-storage import-manifest --region JP --res-version "$res"
```

- `worker` 默认读取 `ak.regions`。指定 `--region` 会在本次运行中覆盖 Android 轮询、下载和解包队列的区服范围。`--region JP --region KR` 与 `--region JP,KR` 等效。PC 归档和目录监听保持原配置。
- `seed` 和 `import-manifest` 每次选择一个区服，默认 CN，无需事先将该服加入 `ak.regions`。CSV 每行写 `resVersion,clientVersion`，不带表头。
- `seed` 只导入历史版本和热更清单，不触发解包。命令成功后，由启用了该服的 `worker` 在后台归档 AB。通过 `GET /api/v1/version?region=JP` 查看各版本的 `isReady`。旧脚本请移除 `seed --concurrent`。
- `import-launcher-manifest` 支持 `--region CN` 和 `--region TW`，适用于历史 `game_files` 清单。参数必须与文件中声明的区服一致。

## 配置说明

应用使用 TOML 配置文件，完整字段见 [example.toml](example.toml)。

### 密钥环境变量覆盖

以下敏感字段支持通过环境变量注入（适合 Docker / Kubernetes Secret）。环境变量非空时会覆盖 TOML 中的对应值，配置了环境变量时也可以从 TOML 中省略对应密钥字段：

| 配置项                 | 环境变量               |
| ---------------------- | ---------------------- |
| `database.uri`         | `DATABASE_URI`         |
| `s3.access_key_id`     | `S3_ACCESS_KEY_ID`     |
| `s3.secret_access_key` | `S3_SECRET_ACCESS_KEY` |
| `mailer.auth.password` | `MAILER_AUTH_PASSWORD` |
| `torappu.token`        | `TORAPPU_TOKEN`        |
| `torappu.github.token` | `TORAPPU_GITHUB_TOKEN` |

> 可选的 `[mailer]` 与 `[torappu.github]` 仍需在 TOML 中保留非密钥字段以启用对应功能。

### 核心配置要点

- **`[server]`**：`host` 用于拼接对外下载链接（如 MCP 返回的文件地址）。生产环境应设为对外提供 `/storage`、`/assets`、`/gamedata` 的公网地址；本地使用 `just dev` 时会默认指向 Vite 代理端口 `http://localhost:25173`。
- **`[ak]`**：Android 区服与上游地址。`GET /api/v1/version` 按完整 `resVersion`（以 `YY-MM-DD-HH-MM-SS` 开头）从小到大排序返回，末尾即最新版本；如需补录历史版本，参见 [补录历史 Android 资源版本](DEVELOPMENT.md#补录历史-android-资源版本)。
- **`[torappu]`**：配置解包结果目录 `asset_base_path`（其下应包含 `raw/` 与 `gamedata/`）、手动解包接口鉴权令牌 `token`，以及基于 `plocate` 的文件搜索索引。
- **`[torappu.kubernetes]`（可选）**：启用后，检测到新版本会自动在集群中拉起非 root 的 Torappu 解包 Job。集群凭据按 `$KUBECONFIG` → `~/.kube/config` → Pod ServiceAccount 顺序解析；集群部署请参考 [deploy/k3s/rbac.yaml](deploy/k3s/rbac.yaml) 创建独立的 `ak-asset-extractor` 无权限账号，并在集群侧配置准入策略限制允许的镜像、挂载路径与安全上下文。

### Android 热更归档

默认只追踪国服。要开启五服归档，在现有 `[ak]` 下加入 `regions`，保留国服的两个地址。

```toml
[ak]
regions = [
  "CN",
  "TW",
  "KR",
  "JP",
  "EN"
]
conf_url = "https://ak-conf.hypergryph.com/config/prod/official/Android"
asset_url = "https://ak.hycdn.cn/assetbundle/official/Android/assets"
```

- 每服独立轮询，按区服和 `resVersion` 判重。首次入库只归档 AB。以后每次发现新资源版本，worker 归档全部 `abInfos`，同时按配置提交解包任务。未变化的文件复用同服已完成版本里的记录。所有区服共用 `worker --concurrent` 个下载名额。
- 同一套数据库和对象存储只运行一个 worker。各服在进程内按解压内容的 SHA-256 协调上传。升级前先结束仍在下载的旧版 `seed`，避免多个进程同时写入同一对象。
- 解包需要配置 `[torappu.kubernetes]` 并使用支持 [分服解包](https://github.com/MooncellWiki/torappu/pull/146) 的镜像。各服共用原 Job 名称和镜像入口。国服保留完整任务，外服默认执行 GameData、StoryArchive 和 LevelArchive。详见[自动调度](DEVELOPMENT.md#自动调度)。
- `[launcher]` 只控制 PC 客户端归档。邮件通知、首页版本列表和清单自动监听仍针对国服。
- 在「文件 → 数据表」中先选区服，再选版本。切换区服会打开目标服的 `latest`，并保留当前文件或目录的相对路径。例如，国服的 `gamedata/latest/excel/` 切到日服后为 `gamedata/JP/latest/excel/`。文件搜索限定在当前区服和版本内。
- 上线时先迁移数据库并升级 server 和 worker，再启用外服。已有 Android 记录自动归入 CN。首次归档会下载每个新增区服的完整清单所列资源，请预留带宽和存储空间。

### 资源包查询

`GET /api/v1/version?region=JP` 和 `GET /api/v1/bundle/history?region=JP&path=完整路径` 可按区服查询，省略 `region` 时返回国服数据。拿到版本 ID 后，通过 `GET /api/v1/version/{id}/files` 获取该版本的完整 AB 列表。跨版本的 `/api/v1/bundle` 搜索默认限定国服，传入 `version` 时按指定版本查询。

版本对比页通过 `GET /api/v1/bundle/history?path=完整路径` 查询历次变化。接口按资源版本从新到旧返回首次出现和每次内容变化，连续相同的内容只保留最早一条。资源包移动后，页面分别查询新旧路径。

搜索框用 `GET /api/v1/bundle?version=ID&path=关键词&limit=5` 在最新版本内按字面子串匹配路径。输入完整 SHA-256 时，仍用 `hash` 参数跨版本查找。

### PC 客户端归档（可选）

在 `worker` 配置中加入 `[launcher]` 即可开启 PC 客户端追踪。省略整个配置段会关闭此功能，仅添加空段则沿用国服默认值。以下示例启用五个区服，若只需要海外服，移除 `"CN"` 即可。

```toml
[launcher]
regions = [
  "CN",
  "TW",
  "KR",
  "JP",
  "EN"
]
yostar_version = "1.8.1"
poll_interval_seconds = 300
concurrency = 4
retry_interval_seconds = 60
max_retries = 3
download_timeout_seconds = 900
```

关键说明：

- 各区服独立轮询，共用 `concurrency` 个归档任务。单个区服请求失败或长时间无响应不影响其他区服，也不会触发 Torappu 解包 Job。更新时请一并升级 server 与 worker，并应用数据库迁移。旧记录自动归入 CN。
- CN 和 TW 通过各自的 `batch_proxy` 查询版本，保留上游加密的 `game_files` 清单，并校验文件大小和 MD5。TW 使用 GRYPHLINK 台服渠道，默认参数已内置，可通过 `tw_latest_url` 和 `tw_request` 单独覆盖。
- KR、JP、EN 通过 Yostar 的 `game/config`、`game/config/json` 和 `advanced/game/download/cdn` 获取版本、清单及主备下载地址。这三个区服只提供一个版本号，安装包版本和游戏版本均保留该原始字符串。原始 JSON 清单按字节保存，清单 MD5 在本地计算，同版本重新发布的不同清单会分别保留。CDN 地址可以是任意 HTTP/HTTPS 链接，清单不变但地址更换时，会更新已入库版本的地址并重试失败的文件。
- Yostar 区服校验文件大小和 CRC64/XZ，接口以十进制字符串返回 `crc64`，此时 `md5` 为空。相同内容按校验算法、校验值与大小跨版本、跨区服去重。上游路径去掉开头的斜线后若重复，仅在大小和校验值一致时合并。
- **去重与存储路径**：文件校验通过后，原始字节流上传至对象存储的 `launcher/blobs/<前2位>/<次2位>/<后60位>`（按文件 SHA-256 分片），与 Android 的 ZIP 归档互不干扰。网关将 `/storage/launcher/blobs/...` 路由到对应对象前缀即可通过前端和 MCP 直接下载。
- **磁盘与对象存储注意**：下载过程会流式写入临时文件并校验，请确保 `TMPDIR` 所在分区能容纳 `concurrency × 最大单文件体积`；建议为存储桶配置生命周期规则，定期清理进程异常中断遗留的分片上传碎片。
- **失败重试与恢复**：单文件归档失败会按退避间隔重试最多 `max_retries` 次；遇到新版本再次包含该文件或重启 `worker` 时会重新排队尝试，也会自动改试同一内容的其他已知版本源路径。
- **补录国服和台服历史版本**：台服可传 `--region TW` 或在元数据中指定 `"region": "TW"`，两处均省略时默认为 CN。支持传入 `.meta.json`（含 `version`、`client_version`、`file_path`、`game_files_md5`，可选本地密文 `game_files_path`）批量补录，已导入的版本会自动跳过：

  ```bash
  ak-asset-storage import-launcher-manifest -c config.toml \
    76.0.0.meta.json 77.0.0.meta.json
  ```

- **界面与接口**：前端页面位于 `/launcher`（支持 `/launcher?diff=3...4` 分享版本对比链接，两侧相同 ID 即浏览单版本文件）。核心只读接口如下，完整参数和响应结构见 `/api/v1/scalar`：

| 接口                                          | 说明                                                                                                |
| --------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `GET /api/v1/launcher/releases`               | 分页列出 PC 版本及归档进度，可用 `region=JP`、`pending=true` 筛选，支持 `before` / `limit` 游标分页 |
| `GET /api/v1/launcher/releases/{id}`          | 查询单个版本元信息与归档进度                                                                        |
| `GET /api/v1/launcher/releases/{id}/files`    | 分页列出版本安装文件，支持路径关键词 `q` 与 `after` / `limit` 游标                                  |
| `GET /api/v1/launcher/diff?from=ID&to=ID`     | 分页对比两个版本的增删改文件，归档完成前无法确认的跨区服同名文件标为 `unknown`                      |
| `GET /api/v1/launcher/releases/{id}/manifest` | 下载原始清单，CN、TW 为加密 `game_files`，KR、JP、EN 为 `manifest.json`                             |

### MCP 只读接口（可选）

设置 `[mcp] enable = true` 后，服务会在 `/mcp` 暴露无状态的 Streamable HTTP MCP 端点（只读，多副本无需会话粘滞），支持 AI 客户端查询 Android 版本与数据表就绪状态、资源清单、资源包、剧情资源引用、解包文件以及 PC 归档版本与安装文件。

> MCP 工具不会直接返回动辄数 MB 的游戏数据表内容，而是返回基于 `server.host` 生成的下载 `url`，由客户端按需拉取并解析。

### Prometheus 指标（可选）

设置 `[metrics] enable = true` 后，可在现有服务端口通过 `GET /metrics` 抓取指标（默认关闭并返回 `404`）。该开关独立于 `[mcp]`；生产环境请在网关或网络层限制 `/metrics` 的访问来源，多副本部署时直接抓取各副本实例。

### 剧情资源检索接口

`GET /api/v1/story-resources/explore` 为前端及 PRTS 小工具提供分页、多关键词搜索、角色立绘按基础名分组、分类计数与分享定位（`focus`）能力，详细参数与响应字段见 `/api/v1/scalar`。索引数据存放在 `story_resource_catalog` 派生表中，会在每次导入剧情资源引用时在同一事务内自动重建。
