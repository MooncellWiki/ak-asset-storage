# 本地开发环境指南

本地开发所需的配置文件、临时资源和对象存储数据全部放在仓库根目录下被 git 忽略的 `tmp/` 目录中，不会污染代码仓库。PostgreSQL 与 RustFS（S3 兼容存储）运行在本机单节点 k3s 的 `ak-dev` 命名空间下；RustFS 通过 `hostPath` 直接挂载本仓库的 `tmp/rustfs-data`，数据跟随工作目录保存，重建集群也不会丢失。

## 前置依赖

- **基础工具**：`just`、`kubectl`、`sqlx-cli`、`plocate`、RustFS CLI（`rc`）与 `tmux`（`just dev` 需要）
- **本地 k3s**：建议配置 `kube-proxy-arg: ["nodeport-addresses=127.0.0.1/32"]`，确保开发环境 NodePort 仅监听本机回环地址

> 只修改前端代码时**不需要**安装以上依赖，直接跳到「[仅开发前端](#仅开发前端)」即可。

## 首次初始化

```bash
just init          # 安装开发用 Cargo 工具，并执行 init-env（导出 kubeconfig、准备目录、生成 tmp/config.toml）
pnpm install       # 安装前端依赖
just k3s-apply     # 启动本地 PostgreSQL 与 RustFS
just init-env      # 再次执行以自动创建 S3 存储桶（幂等）
just up            # 执行 sqlx migrate run（确保 .env 中 DATABASE_URL 指向 localhost:32432）
pnpm build         # 构建前端产物（Rust 编译时通过 rust-embed 内嵌）
cargo build
```

本地服务默认端口一览：

| 服务                | 地址                         | 凭据 / 说明                                         |
| ------------------- | ---------------------------- | --------------------------------------------------- |
| Vite 前端开发服务   | `http://localhost:25173`     | 代理 `/api`、`/assets`、`/gamedata` 至本地后端      |
| Rust 后端 API       | `http://localhost:5150`      | 同时开启 `/mcp` 与 `/api/v1/scalar`                 |
| PostgreSQL          | `localhost:32432`            | `ak` / `ak`，开发库 `ak_asset_storage_next`         |
| RustFS API / 控制台 | `127.0.0.1:31000` / `:31001` | `torappu` / `torappu123`，开发桶 `arknights-assets` |

### 自动生成的本地文件

- `tmp/config.toml`：仅在文件不存在时由 `just init-env` 生成，可自由修改（不会被提交）。其中 Torappu 的 `host_path` 会自动解析为 `realpath tmp/asset`；如果移动了仓库目录或修改了 `tmp/asset` 符号链接，删掉该文件后重跑 `just init-env` 即可重新生成。
- `tmp/k3s/rustfs.yaml`：每次执行 `just k3s-apply` 或 E2E 测试前都会由 `just gen-rustfs` 重新生成，请勿手动编辑。它依赖已存在的 `tmp/rustfs-data` 目录，未初始化时 Pod 会因挂载失败停在 Pending。
- `~/.kube/config`：k3s 自带的 `kubectl` 会隐式读取 `/etc/rancher/k3s/k3s.yaml`，但 Rust 后端使用的 `kube-rs` 不会。如果未设置 `KUBECONFIG` 且 `~/.kube/config` 不存在，`just init-env` 会自动将当前 kubectl 上下文导出为 `0600` 权限的标准 kubeconfig。

## 日常开发

### 仅开发前端

只需要安装 Node.js（版本见 `.node-version`）和 pnpm，无需启动数据库、RustFS 或本地后端：

```bash
pnpm install
just dev-frontend
```

Vite 会在前台运行于 `http://localhost:25173`，将所有 API 与资源请求代理到线上 `https://torappu.prts.wiki`（可通过环境变量 `AK_DEV_BACKEND` 改为其他部署地址）。按 `Ctrl-c` 停止。

### 全栈开发（后端 + 前端）

使用 `just dev` 可在一个 tmux 会话的左右窗格中同时启动 `server` 和 Vite（首次启动前会自动执行数据库迁移、前端构建和后端编译，默认不启动 `worker`）：

```bash
just dev          # 启动或重新连接当前仓库的 dev 会话
just dev-stop     # 停止当前仓库的 dev 会话及其中所有服务
```

使用提示：

- 按 `Ctrl-b d` 可脱离 tmux 并在后台保留服务，再次执行 `just dev` 即可回到会话；不同工作目录拥有独立的 tmux 会话名。
- 修改 Rust 代码后，运行 `just dev-stop && just dev` 重新编译启动；前端改动由 Vite 自动热更新。
- 本地开发时 `/api`、`/assets`、`/gamedata` 走本地后端，`/storage` 默认代理到生产 CDN（`https://torappu.prts.wiki`），这样导入线上元数据后即可直接从 CDN 下载资源包与 PC 归档文件。
- 如果想通过本地 Vite 端口打开 MCP 生成的下载链接，请将 `tmp/config.toml` 中的 `server.host` 设为 `http://localhost:25173`（新生成的配置已默认如此；MCP 请求本身仍发往 `http://localhost:5150/mcp`）。

也可以不使用 tmux，分别手动启动各进程：

```bash
target/debug/ak-asset-storage server -c tmp/config.toml
target/debug/ak-asset-storage --worker-threads 2 worker -c tmp/config.toml --concurrent 5
pnpm dev
just e2e          # 运行全套 E2E 测试（串行）
```

## Torappu 解包 Job 与共享目录

### 目录结构

Torappu 的存储根目录同时存放下载缓存和解包结果：

```text
tmp/asset/                  # Torappu 存储根目录（可软链到其他位置）
├── assetbundle/            # 下载缓存
├── hot_update_list/        # 热更新清单缓存
└── asset/                  # 对应配置中的 torappu.asset_base_path
    ├── gamedata/           # worker 监听的解包数据表目录
    └── raw/                # server 对外提供的解包素材目录
```

Job 会把 `tmp/asset` 挂载到容器内的 `/app/storage`（`STORAGE_DIR=/app/storage`），而后端的 `asset_base_path` 必须指向其子目录 `tmp/asset/asset`——切勿把根目录直接填成 `asset_base_path`，否则 `worker` 会监听错目录。

### 安全模型与权限

- `tmp/config.toml` 默认启用 `[torappu.kubernetes]`，在 `ak-dev` 命名空间创建名为 `ak-asset-job-dev` 的 Job，使用公开镜像 `ghcr.io/mooncellwiki/torappu:main`。本机运行的 `server` / `worker` 需要当前 kubeconfig 对该命名空间拥有 Job 的 `get`/`create`/`delete` 权限。
- 解包容器始终强制非 root 运行（`runAsNonRoot`），禁用提权、丢弃全部 Linux Capabilities 并启用 `RuntimeDefault` seccomp。它使用独立的 `ak-asset-extractor` ServiceAccount（无 RoleBinding、不挂载 API Token），本地由 `just k3s-apply` 自动创建。
- Torappu 镜像默认以 `10001:10001` 运行；本地 `just gen-config` 会将当前开发者的 UID/GID 写入 `run_as_user` / `run_as_group`，使解包产物与宿主机进程文件属主一致（UID/GID 不可为 0）。
- 集群生产部署时请参考 [deploy/k3s/rbac.yaml](deploy/k3s/rbac.yaml) 配置 ServiceAccount 与 RBAC，并**务必在集群侧配合准入策略**约束允许的镜像、卷路径与安全上下文（仅靠 RBAC 的 `jobs.create` 无法限制 Job 模板内容）；私有镜像仓库凭据由节点 kubelet 配置（k3s 为 `/etc/rancher/k3s/registries.yaml`）。

### 自动调度

按 `ak.regions` 分别轮询 Android 的 `version` 接口，默认仅 CN。台服使用 GRYPHLINE 配置服务和独立的资源 CDN，韩、日、英服使用各自的 Yostar 地址。可通过 `[ak.endpoints.JP]` 等配置覆盖单服的 `conf_url` 和 `asset_url`。PC 启动器配置、清单变更和补录均不影响 Android 调度。

1. 每服首次发现资源版本时，worker 保存热更清单并归档全部 AB。重复的 `resVersion` 直接跳过，单独变动客户端版本不会触发解包。
2. 从该服第二个资源版本开始，若配置了 `[torappu.kubernetes]`，新版本和引用同服上一版的 `torappu_jobs` 记录在一个事务中提交。下载和解包各自推进。移除某一区服会暂停该服轮询、下载和待提交的解包请求，重新启用后恢复。各服的 `seed` 和手动补录都不会创建解包任务。
3. worker 启动时立即查询各服最早的 `is_ready = false` 版本，每服串行归档，完成一版立即查下一版。查空后等 5 秒再查，独立于上游轮询间隔 `--poll-interval-seconds`。各服共用 `worker --concurrent` 个 AB 下载名额，默认 5，设为 0 时不限并发。
4. worker 每 5 秒检查解包队列，按版本入库顺序向同一个 `job_name` 提交任务。自动和手动任务共用该名称。遇到正在运行的 Job 时等待 15 秒，提交失败或 worker 中断后可在 2 分钟租约到期后重试。Kubernetes 接受任务后出队，已启动的 Job 执行失败不会自动重新入队。

所有区服共用一个 worker 进程。单个 AB 失败时，该服立即取消排队中的下载，其他区服可以使用空出的名额。正常停机时，worker 取消待归档版本查询、上一版归档记录的读取和排队中的下载。两种情况下，已开始的 AB 都会继续执行并保存进度。

不同区服可能各自下载同一份 AB。worker 校验解压内容后，按 SHA-256 加锁并检查 `files`。已归档的文件直接复用，新文件上传确认后才写入实际 ZIP 的大小。等待上传和回读时都不占用数据库连接。

- PUT 报错后，只有回读对象并核对解压内容的哈希成功才能补记。
- 数据库断连后，先前的插入仍可能提交。worker 在 PUT 前将哈希标记为待核对。若写库时发生哈希冲突，或写库超时后重试时查到了记录，worker 会在锁内回读对象，核对解压内容的哈希，按实际 ZIP 长度修正大小并保留文件 ID。若重试时仍无记录，则重新上传。只有插入成功或核对并修正成功后才清除标记。
- 待核对标记只保存在进程内，重启 worker 后会丢失。强制终止、请求超时或多个 worker 并行写入时，迟到的 PUT 仍可能覆盖同一键。

镜像入口保持 `torappu run`。国服沿用原参数，外服附加 `--region` 并传入已入库的版本对。例如日服任务等价于以下命令。

```bash
torappu run "$client" "$res" --region JP -c "$previous_client" -r "$previous_res"
```

外服默认执行 GameData、StoryArchive 和 LevelArchive，输出至 `asset/gamedata/<区服>/`。国服继续使用 `asset/gamedata/`，worker 只监听国服的清单、物品需求和剧情资源。可以单独运行 `cargo test --locked --all-features --lib live_regional_manifests -- --ignored --nocapture` 检查四个外服的线上版本和热更清单。

升级前运行 `sqlx migrate run`，先升级 server 与 worker 再启用外服。旧版程序无法按区服区分 Android 记录。迁移回滚会检查解包队列和外服版本，任一存在时会拒绝回滚以避免数据丢失。

### 手动触发解包与排查

`server` 启动后，可通过 `POST /api/v1/docker/launch` 手动触发一次解包 Job（沿用历史接口路径，底层创建的是 Kubernetes Job）：

- 请求头：`torappu-auth: <torappu.token>`
- 必填字段：`client_version`、`res_version`
- 可选字段：
  - `prev_client_version`、`prev_res_version`：同时提供时执行差分解包，省略时执行全量解包
  - `include`、`exclude`：逗号分隔的任务筛选名单

查看解包状态与日志：

```bash
kubectl -n ak-dev get jobs,pods
kubectl -n ak-dev logs -f job/ak-asset-job-dev
```

常见情况说明：

- 同名 Job 正在运行时会拒绝重复触发。手动或自动任务替换已结束（成功或失败）的 Job 前，会按旧 Job 的 `queue-id` 注解确认对应请求已出队，防止 worker 在提交后中断导致重复解包。若数据库确认失败，会保留旧 Job 并中止本次替换。没有该注解的手动 Job 可直接替换。
- 超过 `active_deadline_seconds`（默认 6 小时）仍未完成的 Job（包括卡在拉取镜像或 Pending）会被集群自动标记失败，避免永久占用启动槽位。
- 如果配置的 `service_account_name` 尚未在目标命名空间创建，Job 会留下 `FailedCreate` 事件而无 Pod，且后续触发会提示 `already running`。使用 `kubectl -n ak-dev describe job ak-asset-job-dev` 确认原因后补建对应账号即可。

## 运维操作

### 补录历史 Android 资源版本

各区服的 Android 资源版本按完整的 `res`（前缀格式 `YY-MM-DD-HH-MM-SS`）字节序从小到大排列，API、外键和游标则使用数字 `id` 引用版本，因此补录历史版本可以按任意顺序写入，`(region, res)` 唯一约束会自动防止重复。

如果上游仍可提供热更清单和 AB，可用 `seed` 补录。每个 CSV 只放一个区服的版本，每行依次为资源版本和客户端版本，无表头。例如补录日服。

```bash
printf '%s,%s\n' "$res" "$client" > jp.csv
ak-asset-storage seed -c config.toml --region JP --csv-path jp.csv
```

`seed` 先校验整个 CSV，再逐行获取并保存热更清单，跳过已入库的版本。外服清单中的 `versionId` 必须与 CSV 的资源版本一致。读取、校验或入库失败时命令返回非零退出码，已提交的行保留，可重新执行。

**退出码 0 仅表示版本和清单已入库或已存在。** 下载由 worker 负责。旧脚本请移除 `seed --concurrent`，需要等待归档完成时，查询 `GET /api/v1/version?region=JP` 并检查 CSV 中每个 `resVersion` 对应的 `isReady`。缺包时检查 worker 日志。

可以先补录未启用的区服。确认现有 worker 的 `ak.regions` 或本次运行的 `--region` 包含该服后才会开始归档。`--region` 会替换配置列表，也会开启该服的线上轮询和解包队列处理。请只补录历史版本，抢先导入正在发布的版本会让线上轮询跳过该版的自动解包。

若已有解包生成的 `resource_manifest_idx.json`，可执行 `ak-asset-storage import-manifest --region JP --res-version "$res"` 导入映射。该命令按区服和资源版本查找记录。相对于 `torappu.asset_base_path`，日服清单位于 `gamedata/JP/<res>/`，国服沿用 `gamedata/<res>/`。两个命令省略区服时均默认 CN。

**从本地热更清单补录国服**

1. 准备好对应版本的原始清单文件，保存为当前目录下的 `hot_update_list.json`（可从 `<asset_url>/<res>/hot_update_list.json` 或历史归档获取），并确认 `worker` 配置的 `[ak].asset_url` 可访问该版本的资源包。
   > 若历史清单缺少 `versionId` 字段，请先通过归档路径或下载记录核对版本号——清单错配会导致 worker 误用旧版资源包并将错误记录标记为就绪。
2. 将下面脚本中的 `res`、`client` 替换为实际值，确保 `DATABASE_URL` 指向目标 PostgreSQL 数据库并执行。脚本会先用 Python 校验清单结构与字段类型，通过后再写入数据库：

```bash
res='待补资源版本'
client='对应客户端版本'

python3 - "$res" <<'PY' &&
import json
import sys

with open("hot_update_list.json", encoding="utf-8") as f:
    manifest = json.load(f)
if not isinstance(manifest, dict) or not isinstance(manifest.get("abInfos"), list):
    sys.exit("清单必须包含 abInfos 数组")
if "versionId" in manifest and manifest["versionId"] != sys.argv[1]:
    sys.exit(f"清单 versionId {manifest['versionId']!r} 与待补 res {sys.argv[1]!r} 不一致")
for i, entry in enumerate(manifest["abInfos"]):
    if not isinstance(entry, dict):
        sys.exit(f"abInfos[{i}] 必须是对象")
    for key in ("name", "hash", "md5"):
        if not isinstance(entry.get(key), str):
            sys.exit(f"abInfos[{i}].{key} 必须是字符串")
    for key in ("abSize", "totalSize"):
        size = entry.get(key)
        if type(size) is not int or not 0 <= size < 2**64:
            sys.exit(f"abInfos[{i}].{key} 必须是 64 位无符号整数")
PY
psql -X "$DATABASE_URL" -v ON_ERROR_STOP=1 -v res="$res" -v client="$client" <<'SQL'
\set manifest `cat hot_update_list.json`
INSERT INTO versions (res, client, hot_update_list, is_ready)
VALUES (:'res', :'client', :'manifest'::json::text, false)
RETURNING id, res;
SQL
```

3. 已启用国服的 worker 会在下次扫描时发现新记录，无需重启。
4. 可通过以下查询检查版本排序与归档状态：

```sql
SELECT region, id, res, client, is_ready FROM versions ORDER BY region, res COLLATE "C";
```

注意事项：

- 历史版本与线上版本共用下载队列；如果某个历史版本在源站缺包，`worker` 会每分钟重试并阻塞该区服后续版本的下载，补齐源文件后会自动恢复。
- `worker` 只负责归档原始资源包；如需解包历史版本的 gamedata，请在单独的 Torappu 存储目录中手动执行，避免覆盖线上的 `gamedata/latest`。

### 补录历史 PC 客户端清单

该命令支持 CN 和 TW 的 `game_files`。可用 `--region TW` 为整批台服文件指定区服。省略参数时，逐个读取元数据的 `region`，缺省为 CN。参数和文件声明的区服冲突时，该文件导入失败，之前已提交的版本保留。不同区服的同版本清单各自保存。

传入一个或多个包含版本元信息的 `.meta.json` 文件（含 `version`、`client_version`、`file_path`、`game_files_md5`，可选本地密文路径 `game_files_path`，相对路径以该 `.meta.json` 所在目录为基准）：

```bash
ak-asset-storage import-launcher-manifest -c config.toml \
  76.0.0.meta.json 77.0.0.meta.json 78.0.0.meta.json
```

每个版本独立校验并提交，已导入的版本会自动跳过；导入完成后，启用了 `[launcher]` 的 `worker` 会在后台自动归档缺失的文件内容。

## dev 与 e2e 的环境隔离

本地 dev 与 E2E 测试共享同一套 k3s 基础设施（同一个 PostgreSQL 实例与 `tmp/rustfs-data` 目录），但在逻辑上完全隔离：

- **开发库 / 桶**：`ak_asset_storage_next` / `arknights-assets`
- **E2E 库 / 桶**：`ak_asset_storage_e2e` / `ak-asset-storage-e2e`

运行 E2E 时只会重置测试库与测试桶，不会影响开发数据；其中的解包 Job 测试使用进程内假 Kubernetes API，不会实际拉起容器。更多细节见 [e2e/README.md](e2e/README.md)。
