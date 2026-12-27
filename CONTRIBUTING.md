# 贡献指南

感谢参与 Arknights Asset Storage 开发！请先根据你打算改动的部分选择合适的环境准备方式。

## 环境要求

- **前端开发**：Node.js（版本见 `.node-version`）与 pnpm（版本见 `package.json` 的 `packageManager`）
- **后端开发**：Rust 工具链（版本固定在 `rust-toolchain.toml`）、`just`、本地单节点 k3s 与 `kubectl`（运行开发用 PostgreSQL 和 RustFS）

关于本地依赖、自动生成的配置及常用运维命令，请查阅 [DEVELOPMENT.md](DEVELOPMENT.md)。

## 快速搭建

### 仅改前端

无需配置数据库或 k3s，直接代理到线上实例开发即可：

```bash
pnpm install
just dev-frontend   # 前端运行在 http://localhost:25173
```

### 全栈 / 后端开发

```bash
cargo install cargo-binstall && cargo binstall just -y
just init           # 安装开发 Cargo 工具并初始化本地配置与目录
pnpm install
just k3s-apply      # 启动本地 PostgreSQL 与 RustFS
just up             # 执行数据库迁移（sqlx migrate run）
just dev            # 在 tmux 左右窗格同时启动 server (:5150) 与前端 (:25173)
```

需要 `worker` 时可单独启动：

```bash
cargo run --bin ak-asset-storage -- worker -c tmp/config.toml
```

## 提交前检查

Git pre-commit 钩子会通过 `lint-staged` 检查暂存文件；提交 PR 前建议运行与 CI 一致的完整检查：

```bash
# 前端检查（Rust 编译会通过 rust-embed 内嵌 dist/，请先构建前端）
pnpm lint
pnpm typecheck
pnpm build

# 后端检查
cargo fmt --all -- --check
cargo clippy --locked --all-features -- -D warnings
cargo test --locked --all-features -- --nocapture
```

## 数据库迁移与 SQLx 规范

数据库迁移文件位于 `migrations/`：

```bash
sqlx migrate add <name>   # 新建迁移
sqlx migrate run          # 应用迁移（等价于 just up）
```

开发数据库查询时请遵守以下约定：

- **始终使用编译期校验宏**：使用 `sqlx::query!`、`query_as!`、`query_scalar!`，不要使用无宏的 `sqlx::query` / `query_as`。
- **本地保持在线校验**：本地执行 `cargo check` / `cargo build` 前先运行 `sqlx migrate run`，不要手动开启 `SQLX_OFFLINE=true` 绕过数据库连接错误。
- **通过工具更新 `.sqlx/` 缓存**：CI 和 Docker 镜像依赖仓库内的 `.sqlx/` 离线缓存构建。切勿手改 `.sqlx/` 文件；凡是修改了表结构或 SQL 查询，都必须在已迁移的数据库上重新生成并提交：

  ```bash
  sqlx migrate run
  cargo sqlx prepare -- --locked --all-targets --all-features
  ```

## 运行专项测试

PC 启动器归档相关测试：

```bash
# 协议解码、清单事务、差异与去重逻辑
cargo test --locked --test launcher

# 使用本地开发 S3 存储桶与隔离的 SQLx 测试库验证原始字节归档
cargo test --locked --test launcher archives_raw_bytes -- --ignored --nocapture

# 可选：访问各区服线上接口验证清单和小文件（TW 与 Yostar 测试需要 PostgreSQL）
cargo test --locked --test launcher validates_live -- --ignored --nocapture
```

端到端（E2E）测试运行方式见 [e2e/README.md](e2e/README.md)。

## 代码规范

- Rust 遵循 `rustfmt` 与仓库配置的 `clippy`（pedantic + nursery，警告视为错误）
- 前端遵循仓库 ESLint 规则与 [PRTS Design](https://mooncellwiki.github.io/prts-design/) 设计令牌
- 新增功能请补充对应测试，并同步更新相关文档
