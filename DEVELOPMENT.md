# 本地 dev 环境

开发环境是机器本地、不进 git 的:`tmp/` 整个目录被 .gitignore 忽略,配置与
RustFS 清单由 justfile 生成(`just init-env` / `just k3s-apply`)。PostgreSQL
跑在本机单节点 k3s 的 `ak-dev` namespace;RustFS 的数据卷是 hostPath,直接
用仓库里的 `tmp/rustfs-data`,数据随 checkout 走、重建集群也不丢。

## 一次性准备

```bash
just init-env        # kubeconfig 导出、目录准备(rustfs-data 属主/SELinux)、
                     # 生成 tmp/config.toml、建 S3 桶(幂等,可重复跑)
just k3s-apply       # apply deploy/k3s/dev(PostgreSQL)+ 生成的 tmp/k3s/rustfs.yaml
just up              # sqlx migrate run;.env 的 DATABASE_URL 应使用 localhost:32432
pnpm build           # 前端产物(rust-embed 编译需要)
cargo build
```

需要安装 `kubectl`、`sqlx`、`just`、`plocate` 和 RustFS CLI(`rc`);`just init`
也会安装项目开发用的 Cargo 工具。RustFS API / 控制台分别在
`127.0.0.1:31000` / `127.0.0.1:31001`。k3s 需配置
`kube-proxy-arg: ["nodeport-addresses=127.0.0.1/32"]`,让这些 NodePort 只监听本机。

## 生成物

- `tmp/config.toml`:`just init-env` 在文件不存在时生成。torappu 的 `host_path`
  会用 `realpath tmp/asset` 的结果填好,不需要手动维护绝对路径;生成后随便改
  (整目录已 ignore,真实 token 不会被提交)。挪了 checkout 或改了 `tmp/asset`
  符号链接后,删掉它重跑 `just init-env` 即可。
- `tmp/k3s/rustfs.yaml`:`just k3s-apply` 每次 apply 前由 `just gen-rustfs`
  重新生成,e2e 也会先调它,不要手改。hostPath 指向本 checkout 的
  `tmp/rustfs-data`(`type: Directory`,目录不存在时 Pod 停在挂载失败,先跑
  `just init-env`)。

## 提取 Job 与共享目录

`tmp/config.toml` 已启用 `[torappu.kubernetes]`,在 `ak-dev` 创建
`ak-asset-job-dev`,使用公开镜像 `ghcr.io/mooncellwiki/torappu:main`。
本机运行的 server / worker 使用 `$KUBECONFIG` / `~/.kube/config`,当前凭据
需要有该 namespace 的 Job get/create/delete 权限。镜像拉取由节点的 kubelet
负责;需要认证的镜像仓库在节点配置凭据(k3s 使用
`/etc/rancher/k3s/registries.yaml`)。若将 server / worker 放进集群,再按
`deploy/k3s/rbac.yaml` 配置同 namespace 的 ServiceAccount。

解包 Job 使用独立的 `ak-asset-extractor` ServiceAccount,不挂载 API token,
并关闭提权、丢弃全部 capabilities、使用 RuntimeDefault seccomp。`just k3s-apply`
会通过 `deploy/k3s/dev/extractor.yaml` 在 `ak-dev` 准备这个无权限账号。
可通过 `service_account_name` 更换名称;对应账号须提前创建,且保持无 RoleBinding、
不挂载 token。生产准入策略里的账号白名单也要同步修改。

解包容器始终启用 `runAsNonRoot`。Torappu 镜像默认以 `10001:10001` 运行,
`just gen-config` 则将当前开发者的 UID/GID 写入 `run_as_user` / `run_as_group`,
让解包与宿主机 server/worker 使用相同的文件属主。已有 `tmp/config.toml` 不会自动更新,
需手动补上这两个字段,或删掉配置后重新生成。UID/GID 不能为 0。
镜像的 HOME 和缓存目录位于容器内 `/tmp`,自定义 UID 不需要写 `/root`。

生产升级前先从 `[torappu.kubernetes]` 配置中删除已移除的 `image_pull_secret`,
镜像仓库认证改由节点配置;保留旧字段会因 `unknown field` 导致启动失败。
然后等待旧解包任务结束,准备 ServiceAccount,再将现有输出目录及其文件的
属主迁移到镜像的 `10001:10001`(或配置的非零 UID/GID)。`hostPath` 不会因镜像
`USER` 改变而自动调整权限;只处理挂载的 asset / assetbundle / hot_update_list
数据目录,不要修改整个 `/root` 或代码目录。确认 backend/worker 对共享文件仍有
所需的读取权限,并保留其他实际写入者的权限。然后更新 Torappu 镜像和 launcher,
最后启用生产准入策略。旧的 root 镜像在未配置非零 `run_as_user` 时会被
`runAsNonRoot` 拒绝启动;完成升级后按下文手动触发一次真实解包。

`deploy/k3s/rbac.yaml` 是独立部署示例,不在 `just k3s-apply` 的依赖清单里。
RBAC 的 `create` 不能限制 Job 模板;集群部署还须配置针对镜像、卷及安全上下文的准入策略。

k3s 自带的 `kubectl` 能隐式读取 `/etc/rancher/k3s/k3s.yaml`,kube-rs 不会。
`just init-env` 在未设置 `KUBECONFIG` 且 `~/.kube/config` 不存在时,会将当前
kubectl 上下文导出到权限为 `0600` 的 `~/.kube/config`;已有配置保持不变。

Torappu 的 storage 根目录同时保存下载缓存和提取结果:

```text
tmp/asset/                  # Torappu storage 根目录,可以是符号链接
├── assetbundle/            # 下载缓存
├── hot_update_list/
└── asset/
    ├── gamedata/           # worker 监听的目录
    └── raw/                # server 提供的资源
```

Job 将同一个 storage 根目录挂到 `/app/storage`,并设置
`STORAGE_DIR=/app/storage`;后端的 `asset_base_path` 为 `tmp/asset/asset`。
本机 `tmp/asset` 若要指向别处的 Torappu checkout,建好符号链接后删掉
`tmp/config.toml` 重跑 `just init-env`,`host_path` 会按新链接重新解析。
不要把 storage 根目录直接当作 `asset_base_path`,否则 worker 会监听错目录。

server 启动后,可通过 `POST /api/v1/docker/launch` 手动触发 Job,请求头
`torappu-auth` 使用配置中的 `torappu.token`。请求需提供 `client_version`、
`res_version`、`prev_client_version` 和 `prev_res_version`,可用 `include`
限制提取任务。接口沿用原路径,实际创建的是 Kubernetes Job。worker 检测到新
版本且数据库已有前一版本时也会自动触发;首次入库不会启动提取。

```bash
kubectl -n ak-dev get jobs,pods
kubectl -n ak-dev logs -f job/ak-asset-job-dev
```

正在运行的同名 Job 会阻止重复启动;终态 Job 在下一次启动时自动替换(连同它的 Pod)。
超过 `active_deadline_seconds`(默认 6 小时)仍未结束的 Job,包括一直卡在拉镜像或
Pending 的,会被集群判为失败,不会永久占住启动槽位。
若配置的 ServiceAccount 不存在,Job 会留下 `FailedCreate` 事件而没有 Pod,
同名启动也会返回 `already running`,直到超时。用 `kubectl -n ak-dev describe job
ak-asset-job-dev` 查看事件,先补建账号;无需扩大 launcher 的 RBAC 权限。

## 常用命令

### 补录历史资源版本

先部署带 `versions.sort_id` 迁移的 backend 和 worker，并更新按接口顺序读取版本列表的 Ptilopsis Bot。`id` 是 API、外键和游标使用的固定编号，`sort_id` 从小到大表示发布顺序。用下面的查询找到紧接在待补版本之后的那一版，记下它的 **id**。补在最前面时，选第一行。

```sql
SELECT id, sort_id, res, client, is_ready FROM versions ORDER BY sort_id;
```

在运行 `psql` 的机器上，将该版本的原始清单保存为 `hot_update_list.json`。清单可以从 `<asset_url>/<res>/hot_update_list.json` 或历史归档取得。确认 worker 配置的 `[ak].asset_url` 能提供该版本的 bundle。历史清单缺少 `versionId` 时，用归档路径或下载记录核对资源版本。清单错配可能让 worker 沿用上一版的 bundle 并将补录版本标为就绪。

下面的例子插在固定 ID 32 之前。将前三个变量改为实际值，在清单所在目录执行，`DATABASE_URL` 指向目标 PostgreSQL 库。Python 3 先核对清单声明的版本和 worker 读取的每条 bundle 记录，校验通过后才启动 `psql`。

```bash
before_id=32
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
psql -X "$DATABASE_URL" -v ON_ERROR_STOP=1 \
  -v before_id="$before_id" -v res="$res" -v client="$client" <<'SQL'
\set manifest `cat hot_update_list.json`
BEGIN;
LOCK TABLE versions IN SHARE ROW EXCLUSIVE MODE;
SELECT sort_id AS anchor FROM versions WHERE id = :'before_id'::integer \gset

UPDATE versions SET sort_id = sort_id - 1 WHERE sort_id < :anchor;
INSERT INTO versions (res, client, hot_update_list, is_ready, sort_id)
VALUES (:'res', :'client', :'manifest'::json::text, false, :anchor - 1)
RETURNING id, sort_id, res;
COMMIT;
SQL
```

事务把插入点之前的序号下移一位，最早的版本可以使用零或负数。后续线上版本继续由数据库序列追加。指定的 ID 不存在或 `res` 已入库时，事务会回滚。空库首次登记时可按从旧到新的顺序直接 `INSERT`，省略 `id` 和 `sort_id`，由数据库分配。连续补多版时，从旧到新逐条插在同一个固定 ID 之前。如果库中已有 B、D，要补成 A、B、C、D，就将 A 插在 B 前、C 插在 D 前。

worker 启动时，从 `is_ready = false` 的版本中按 `sort_id` 领取最早的一版，处理完再领取下一版。空闲的 worker 在发现线上新版时才重新扫描，要立即处理可以在提交事务后重启 worker。生产集群使用 `kubectl -n ak-asset-storage rollout restart deployment/worker`。再次用上面的查询确认 `is_ready` 已变为 `true`。

历史版本与线上版本共用下载队列。历史归档缺包时，worker 每分钟重试，后面的版本会等待。补齐源文件后 worker 会继续归档。worker 会归档原始 bundle。需要历史 gamedata 时，请在单独的 Torappu 存储目录解包，以免改动线上 `gamedata/latest`。

### 本地开发

完成上面的一次性准备后，运行 `just dev` 即可在 tmux 两个窗格里启动
server 和前端，默认不启动 worker；需要时可使用下方命令单独启动 worker。
首次创建会话前会执行数据库迁移、前端构建和后端编译；
重复运行会连接已有会话。每个 checkout 使用独立的会话。

默认 `/api`、`/assets` 和 `/gamedata` 走本地后端，`/storage` 走生产 CDN
`https://torappu.prts.wiki`。导入生产元数据后，AB 和 Launcher 文件可从 CDN 下载。

`Ctrl-b d` 脱离会话并保留服务，`just dev` 重新连接，`just dev-stop`
停止整个会话及其中的服务。单个窗格里的 `Ctrl-c` 只停止该服务；代码修改后，
用 `just dev-stop` 再 `just dev` 重新构建并启动。前端仍由 Vite 自动热更新。

只改前端时，安装前端依赖后运行 `just dev-frontend` 即可。Vite 在前台运行，
将 API 和资源请求代理到 `https://torappu.prts.wiki`，无需启动本地后端、
数据库或 RustFS。用 `Ctrl-c` 停止，也可以通过 `AK_DEV_BACKEND` 指定其他部署地址。

```bash
just dev          # 启动 server 和前端（需要 tmux，不启动 worker）
just dev-frontend # 只启动 Vite，代理到生产后端
just dev-stop     # 停止当前 checkout 的 dev 会话
target/debug/ak-asset-storage server -c tmp/config.toml   # :5150,MCP 开启
target/debug/ak-asset-storage --worker-threads 2 worker -c tmp/config.toml --concurrent 5
pnpm dev          # 前端 :25173,代理 /api → 5150
just e2e          # e2e 全套(串行)
```

## 隔离关系

dev 与 e2e 共用同一套 k3s 依赖(PostgreSQL + RustFS,同一个
`tmp/rustfs-data`),但分别使用 `ak_asset_storage_next` / `ak_asset_storage_e2e`
两个库和 `arknights-assets` / `ak-asset-storage-e2e` 两个桶,互不影响。
本地默认模式下,e2e 启动时会先调用 `just gen-rustfs` 再 apply,确保 RustFS 清单与当前 checkout
一致;e2e 的 Job 启动测试使用进程内假 Kubernetes API,不会实际运行提取镜像。

CI 设置 `AK_E2E_DEPENDENCIES=external`,使用独立的 PostgreSQL/RustFS 容器,
跳过本地 k3s 初始化。依赖和运行方式见 [e2e/README.md](e2e/README.md)。
