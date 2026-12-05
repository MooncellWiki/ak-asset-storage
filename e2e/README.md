# 端到端测试（E2E）

本目录存放 `tests/e2e/` 端到端测试所需的样例数据与运行时目录。测试会拉起真实的 `server`、`worker` 和 CLI 进程，连接 PostgreSQL 与 RustFS 验证完整链路；上游游戏接口与 Kubernetes Job 创建使用进程内模拟服务，不需要真实的线上凭据或解包镜像。

- `fixtures/` — 纳入版本控制的上游接口响应、清单与数据样例
- `runtime/` — 运行测试时在本地生成的临时工作目录（已 gitignore）

## 本地运行

运行前请先准备好：

1. 构建前端产物：`pnpm build`（Rust 编译时需要通过 `rust-embed` 内嵌 `dist/`）
2. 安装依赖工具：`rustfs-cli`（提供 `rc` 命令）与 `plocate`（提供 `plocate` 与 `updatedb`）
3. 至少执行过一次 `just init-env`（准备 RustFS 挂载目录与 kubeconfig）

默认模式下测试会调用 `kubectl` 与 `just` 确保本地 k3s 中的 PostgreSQL 和 RustFS 就绪（仅允许连接本机 Kubernetes API）：

```bash
sqlx migrate run
cargo test --locked --all-features --test e2e -- --ignored --nocapture --test-threads=1
```

> **必须保留 `--test-threads=1`**：各测试用例共享相同的本地端口与 `runtime/` 目录，每次执行都会重置专用的 `ak_asset_storage_e2e` 数据库和 `ak-asset-storage-e2e` 存储桶（与开发库/桶完全隔离，不会影响日常开发数据）。

## 使用外部服务（CI 模式）

设置 `AK_E2E_DEPENDENCIES=external` 可跳过所有 `kubectl` / `just` 操作，直接使用已在本机固定端口就绪的 PostgreSQL 与 RustFS（测试仍会自动等待服务连通、重建测试库/桶并执行迁移）：

| 依赖       | 监听地址                 | 凭据与权限要求                                      |
| ---------- | ------------------------ | --------------------------------------------------- |
| PostgreSQL | `localhost:32432`        | `ak` / `ak`（需具备建库、删库及断开测试连接的权限） |
| RustFS     | `http://127.0.0.1:31000` | `torappu` / `torappu123`（path-style S3）           |

```bash
AK_E2E_DEPENDENCIES=external cargo test --locked --all-features --test e2e -- \
  --ignored --nocapture --test-threads=1
```

## CI 与实现说明

- `.github/workflows/ci.yaml` 中的 `e2e` 任务会启动独立的 PostgreSQL 和 RustFS 容器，先对 `ak_asset_storage_next` 执行迁移以完成在线 SQLx 编译校验，再以 `external` 模式串行执行全套 E2E 测试（测试只重置 `ak_asset_storage_e2e`，不影响编译期校验库）。
- Renovate 会同时维护 CI 与 `just gen-rustfs` 中的 RustFS 镜像版本；`rustfs-cli` 的版本号与 SHA-256 校验值固定在 CI 配置中，按需手动升级。
- 测试进程在切换用例前会完整回收 `server` / `worker` 进程，并在 panic 时通过 `kill_on_drop` 自动清理；测试中的 `worker` 会将目录扫描间隔与防抖时间缩短为 1 秒 / 2 秒（生产默认 10 秒 / 30 秒），以控制整体耗时。
