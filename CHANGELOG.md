# Changelog

All notable changes to this project will be documented in this file.

## [0.32.0] - 2026-12-19

[510dba0](510dba0528e58e5ff908ec60c980a4187cb0d6b8)...[71770a9](71770a9614ba2b0bbc5bedce6f81114db943d648)

### 🚀 Features

- 优化前端视觉层次、信息密度与中文文案 (#222) ([7c8021e](https://github.com/MooncellWiki/ak-asset-storage/commit/7c8021e86dcd0f4a2f1f07cf09b0424d285d1a7e))

### 🐛 Bug Fixes

- 防止 extractor 写入的符号链接越出公开资产目录 (#220) ([0f87666](https://github.com/MooncellWiki/ak-asset-storage/commit/0f87666d40cdd1666aefc2cdf2f96597e15a001b))
- 重复解包返回 409，避免将 4xx 上报到 Sentry (#223) ([13e1479](https://github.com/MooncellWiki/ak-asset-storage/commit/13e147937a613a94315e190791c04982749233cc))

### 📚 Documentation

- 重写并精简项目文档，统一中文表述与结构 (#221) ([72cb5c9](https://github.com/MooncellWiki/ak-asset-storage/commit/72cb5c930c030d540f4b0d8732785402c1317837))

### ⚡ Performance

- 按完整路径查变更历史，优化搜索框的单版本路径查询 (#225) ([af677d0](https://github.com/MooncellWiki/ak-asset-storage/commit/af677d0b35687629e4fce094f515a4b62c6e9d77))

## [0.31.0] - 2026-12-03

[05b689c](05b689ce1a6010d4849da15bcbd52eb3a3a6cb17)...[510dba0](510dba0528e58e5ff908ec60c980a4187cb0d6b8)

### 🚀 Features

- 参照变更页重做 PC 归档界面 (#214) ([177f583](https://github.com/MooncellWiki/ak-asset-storage/commit/177f583932e402c60e74400bd1b3991cf5210447))
- 按资源版本名排序并支持补录 Android 历史资源 (#217) ([06d45e9](https://github.com/MooncellWiki/ak-asset-storage/commit/06d45e904d74312206ccce99e5afd5b9b5f53873))
- 列出 PC 归档版本和安装文件 (#218) ([9937396](https://github.com/MooncellWiki/ak-asset-storage/commit/9937396e5589cacfbdab3650a0c8a7df90c74ec3))
- 支持不选上一版本重新解包 (#215) ([4b7fc10](https://github.com/MooncellWiki/ak-asset-storage/commit/4b7fc100cc06201e96712215d6cd2a07d84a3fed))

### 🐛 Bug Fixes

- 按节点类型请求清单详情 (#216) ([44afa66](https://github.com/MooncellWiki/ak-asset-storage/commit/44afa666d5bcd7cab54ae55d749d55adda7d188a))
- 识别资源包移动 (#219) ([f4a4793](https://github.com/MooncellWiki/ak-asset-storage/commit/f4a47935fdcec3dfa2b3988c6ff3f5d1764f2f61))

### ⚙️ Miscellaneous Tasks

- Remove Claude Code Review workflow ([d6e1914](https://github.com/MooncellWiki/ak-asset-storage/commit/d6e191419483c7b0bc7188b2797f3b41aff5a9e0))
- Release 0.31.0 ([510dba0](https://github.com/MooncellWiki/ak-asset-storage/commit/510dba0528e58e5ff908ec60c980a4187cb0d6b8))

## [0.30.0] - 2026-11-14

[d3f8232](d3f8232cf87a67919ad141272a4fad638151759a)...[05b689c](05b689ce1a6010d4849da15bcbd52eb3a3a6cb17)

### 🚀 Features

- 发版时把前端资源上传到 OSS，切版本后旧 chunk 仍可加载 (#203) ([a622914](https://github.com/MooncellWiki/ak-asset-storage/commit/a6229140486fcfdeb09a3fd42db85985b238e823))
- 追踪并增量归档 PC 官服启动器文件 (#204) ([fd5bf51](https://github.com/MooncellWiki/ak-asset-storage/commit/fd5bf5199fec26a00836ab8859bb0511a465f24d)), Co-authored-by:Brenda Wood <flyimbed@gmail.com>, Co-authored-by:StarHeartHunt <starheart233@gmail.com>
- Android 热更 AB 跨版本增量下载 (#207) ([135c2fa](https://github.com/MooncellWiki/ak-asset-storage/commit/135c2fa28a5ba73fb160b652c2c48667df1fda15))
- 添加 Prometheus 调用指标 (#209) ([33d7ff5](https://github.com/MooncellWiki/ak-asset-storage/commit/33d7ff5fb7cdb4e4e68d715771ad706d1f955ede))

### 🐛 Bug Fixes

- Reserve scrollbar space to prevent layout shifts (#200) ([33b7d94](https://github.com/MooncellWiki/ak-asset-storage/commit/33b7d948a1e6bee53519a8e7677d93de6bcdbd45))
- 通过 CDN 直下归档文件 (#206) ([e47a4d9](https://github.com/MooncellWiki/ak-asset-storage/commit/e47a4d9f6185487ada558858baf9f7901b4da799))
- 按客户端规则校验下载的 AB，非整数 meta 只影响单条 (#210) ([f66f66b](https://github.com/MooncellWiki/ak-asset-storage/commit/f66f66bf5263e7184260b5c10c001f6a2ea0deef))
- 新来源重置退避，发布列表只聚合当页，仅 /manifest 跳过压缩 (#212) ([674570e](https://github.com/MooncellWiki/ak-asset-storage/commit/674570e7f279ea2798861d01df21fa6537996202))
- 重启 worker 后重试已停止归档的文件 (#213) ([1d0335c](https://github.com/MooncellWiki/ak-asset-storage/commit/1d0335c738a4bef1c6c0491bbc1c14515950d726))

### ⚙️ Miscellaneous Tasks

- Run e2e tests in GitHub Actions (#201) ([b68a770](https://github.com/MooncellWiki/ak-asset-storage/commit/b68a770a7dcf03a3151d946b0516956f352af994))
- E2e 跟进 #201 review：去重日志、固定本地 RustFS、缩短 watcher 等待 (#202) ([9f25861](https://github.com/MooncellWiki/ak-asset-storage/commit/9f258610ba20a0dfc9baf111572190575d51b07c))
- Enable full output for Claude Code Review action ([841f1e7](https://github.com/MooncellWiki/ak-asset-storage/commit/841f1e7dd56b12f0cb0a528845516f5cea134552))
- 默认调用 Claude Code 内置审查 (#208) ([1d6ce48](https://github.com/MooncellWiki/ak-asset-storage/commit/1d6ce48dbe1e0c708ac0e04e8f290365ec36c4d1))
- 改用 auto 权限模式和 xhigh，报告改动里所有可能的问题 (#211) ([88f7f55](https://github.com/MooncellWiki/ak-asset-storage/commit/88f7f55d35bbfa470a653eb5fb7b9a6d807a6f67))
- Restrict cargo release to main ([f0d23e4](https://github.com/MooncellWiki/ak-asset-storage/commit/f0d23e487f61d02ad77b671ea0246b7dddfa9562))
- Release 0.30.0 ([05b689c](https://github.com/MooncellWiki/ak-asset-storage/commit/05b689ce1a6010d4849da15bcbd52eb3a3a6cb17))

## [0.29.0] - 2026-11-07

[cc937d6](cc937d63c46037603aec5b28f4b93dcc41566cf2)...[d3f8232](d3f8232cf87a67919ad141272a4fad638151759a)

### 🚀 Features

- Add dev script (#197) ([47f1427](https://github.com/MooncellWiki/ak-asset-storage/commit/47f1427510e173053229bc1903b48b127486f4f4))
- 前端按 PRTS Design 设计稿重做，去掉 Naive UI (#194) ([b5c1b8a](https://github.com/MooncellWiki/ak-asset-storage/commit/b5c1b8ae33027e510a1a05547d7c5bd8c6896a99))
- 预计算剧情资源汇总并提供分页浏览接口 (#199) ([49b49a6](https://github.com/MooncellWiki/ak-asset-storage/commit/49b49a650e15726053129f65430a0ad4740ae165)), Co-authored-by:StarHeartHunt <starheart233@gmail.com>

### ⚙️ Miscellaneous Tasks

- Upload Rust debug symbols and link Sentry releases (#196) ([0908272](https://github.com/MooncellWiki/ak-asset-storage/commit/0908272ed372feef4484d89f8e39980a12fbe2ab)), Co-authored-by:StarHeartHunt <starheart233@gmail.com>
- Release 0.29.0 ([d3f8232](https://github.com/MooncellWiki/ak-asset-storage/commit/d3f8232cf87a67919ad141272a4fad638151759a))

## [0.28.0] - 2026-10-25

[0024911](0024911708b43a2534fc67be848fcded7bb707f0)...[cc937d6](cc937d63c46037603aec5b28f4b93dcc41566cf2)

### 🚀 Features

- Link MCP file results for download and expose gamedata status (#193) ([ea927a7](https://github.com/MooncellWiki/ak-asset-storage/commit/ea927a70982c6e0399a36699256b67869d560af0))

### ⚙️ Miscellaneous Tasks

- Release 0.28.0 ([cc937d6](https://github.com/MooncellWiki/ak-asset-storage/commit/cc937d63c46037603aec5b28f4b93dcc41566cf2))

## [0.27.3] - 2026-10-22

[381c296](381c2965a0e43f758df038497ce993e7b8fbd146)...[0024911](0024911708b43a2534fc67be848fcded7bb707f0)

### ⚙️ Miscellaneous Tasks

- Release 0.27.3 ([0024911](https://github.com/MooncellWiki/ak-asset-storage/commit/0024911708b43a2534fc67be848fcded7bb707f0))

## [0.27.2] - 2026-10-19

[9abdd6b](9abdd6bb14e92001e8f8ad51ddcc1fcc2cf01b4a)...[381c296](381c2965a0e43f758df038497ce993e7b8fbd146)

### 🐛 Bug Fixes

- 引用会让 native SetImage 抛异常时不记使用 (#191) ([74d5e0c](https://github.com/MooncellWiki/ak-asset-storage/commit/74d5e0c0ee77f99a0b7339316172339815a64298))

### ⚙️ Miscellaneous Tasks

- Release 0.27.2 ([381c296](https://github.com/MooncellWiki/ak-asset-storage/commit/381c2965a0e43f758df038497ce993e7b8fbd146))

## [0.27.1] - 2026-10-19

[fecb374](fecb3748bfe6029301e3f2b7b28ddebc622ea113)...[9abdd6b](9abdd6bb14e92001e8f8ad51ddcc1fcc2cf01b4a)

### 🐛 Bug Fixes

- 按 prefab body/index 槽位解析角色引用 (#190) ([dd37cc4](https://github.com/MooncellWiki/ak-asset-storage/commit/dd37cc45108d9f5f43e82a439459675c1e7a3610)), Co-authored-by:StarHeartHunt <starheart233@gmail.com>

### ⚙️ Miscellaneous Tasks

- Release 0.27.1 ([9abdd6b](https://github.com/MooncellWiki/ak-asset-storage/commit/9abdd6bb14e92001e8f8ad51ddcc1fcc2cf01b4a))

## [0.27.0] - 2026-10-18

[7d84512](7d8451237c0633cb768b1907f07973b7c0279006)...[fecb374](fecb3748bfe6029301e3f2b7b28ddebc622ea113)

### 🚀 Features

- Support environment overrides for config secrets (#185) ([9b8ce21](https://github.com/MooncellWiki/ak-asset-storage/commit/9b8ce217480afc977b27d3bb1e9f13d8ef4690ac))

### ⚙️ Miscellaneous Tasks

- Add manually triggered Claude Code Review (#187) ([6537956](https://github.com/MooncellWiki/ak-asset-storage/commit/6537956e9d3ce213d3045d646df147f739d6daba))
- Optimize Docker dependency caching and workflow setup (#186) ([b64360c](https://github.com/MooncellWiki/ak-asset-storage/commit/b64360c9b72240ae08dd02e9c2b94863a5c42860))
- Run Claude Code Review on Opus 5.5 (#188) ([fed592e](https://github.com/MooncellWiki/ak-asset-storage/commit/fed592e92a481689762f3fc1b605a396efc73a16))
- Release 0.27.0 ([fecb374](https://github.com/MooncellWiki/ak-asset-storage/commit/fecb3748bfe6029301e3f2b7b28ddebc622ea113))

## [0.26.2] - 2026-10-17

[2ff235c](2ff235c31a135c710386e2e62902b1d90443849c)...[7d84512](7d8451237c0633cb768b1907f07973b7c0279006)

### 🐛 Bug Fixes

- Serve stateless MCP across backend replicas (#184) ([756976f](https://github.com/MooncellWiki/ak-asset-storage/commit/756976f1f71dadd059d246b5f55c745395ebc1fd))

### ⚙️ Miscellaneous Tasks

- Release 0.26.2 ([7d84512](https://github.com/MooncellWiki/ak-asset-storage/commit/7d8451237c0633cb768b1907f07973b7c0279006))

## [0.26.1] - 2026-10-17

[78b5f1c](78b5f1cb8a0b2c053cd74506cb7f967ad7b1f496)...[2ff235c](2ff235c31a135c710386e2e62902b1d90443849c)

### 🐛 Bug Fixes

- Harden non-root Kubernetes extraction jobs (#183) ([f28bb7d](https://github.com/MooncellWiki/ak-asset-storage/commit/f28bb7df3983ab6c44837502fb225e1b7d13aaff))

### ⚙️ Miscellaneous Tasks

- Release 0.26.1 ([2ff235c](https://github.com/MooncellWiki/ak-asset-storage/commit/2ff235c31a135c710386e2e62902b1d90443849c))

## [0.26.0] - 2026-10-09

[574152e](574152e935141e5b4bf3a660894d3dca37bfb63b)...[78b5f1c](78b5f1cb8a0b2c053cd74506cb7f967ad7b1f496)

### 🚀 Features

- 资源提取任务与开发依赖统一迁移到 k3s (#182) ([6f0e9d6](https://github.com/MooncellWiki/ak-asset-storage/commit/6f0e9d65814785210140dd9c39b1407a01c299d4)), Co-authored-by:StarHeartHunt <starheart233@gmail.com>

### ⚙️ Miscellaneous Tasks

- Release 0.26.0 ([78b5f1c](https://github.com/MooncellWiki/ak-asset-storage/commit/78b5f1cb8a0b2c053cd74506cb7f967ad7b1f496))

## [0.25.0] - 2026-10-06

[b2a2a65](b2a2a65610efdb280eb8d438f1193eaa28796b8e)...[574152e](574152e935141e5b4bf3a660894d3dca37bfb63b)

### 🚀 Features

- Expose read-only queries as an MCP server at /mcp (#176) ([dba31f8](https://github.com/MooncellWiki/ak-asset-storage/commit/dba31f8b826013dca6921c22601b02da06c78a6d))
- Back asset search with a plocate index and a shared concurrency cap (#178) ([95534ab](https://github.com/MooncellWiki/ak-asset-storage/commit/95534ab8d656e60803b5a486b9e53998cff5b295)), Co-authored-by:StarHeartHunt <starheart233@gmail.com>
- Paginate the bundle filter query with a version+path keyset (#177) (#179) ([5549c2c](https://github.com/MooncellWiki/ak-asset-storage/commit/5549c2cdee4f5ea044b8e0f5b77fbacd68cf44db))

### ⚙️ Miscellaneous Tasks

- Commit a local dev environment and give e2e servers a writable plocate db path (#180) ([b09c21c](https://github.com/MooncellWiki/ak-asset-storage/commit/b09c21ce0c422ce7cb2df250214117b4f928334f))
- Release 0.25.0 ([574152e](https://github.com/MooncellWiki/ak-asset-storage/commit/574152e935141e5b4bf3a660894d3dca37bfb63b))

## [0.24.1] - 2026-09-27

[58acfc5](58acfc579ab13187125b32f417a4e18f76b1c624)...[b2a2a65](b2a2a65610efdb280eb8d438f1193eaa28796b8e)

### 🐛 Bug Fixes

- Harden asset listing, docker launch auth and error responses (#175) ([e2fd0ca](https://github.com/MooncellWiki/ak-asset-storage/commit/e2fd0ca5279280a79dfab8473fb7a4b31a0e1bc1))

### ⚙️ Miscellaneous Tasks

- Release 0.24.1 ([b2a2a65](https://github.com/MooncellWiki/ak-asset-storage/commit/b2a2a65610efdb280eb8d438f1193eaa28796b8e))

## [0.24.0] - 2026-09-13

[8106fb3](8106fb36426ff4ac72fb317e902b573117365e33)...[58acfc5](58acfc579ab13187125b32f417a4e18f76b1c624)

### 🚀 Features

- Add story resource usage import and API (#173) ([d9f9d54](https://github.com/MooncellWiki/ak-asset-storage/commit/d9f9d548502138200bfbcb818c82bd575a17d4ac)), Co-authored-by:StarHeartHunt <starheart233@gmail.com>
- Dispatch GitHub workflow on gamedata ready instead of new version (#174) ([20f7f94](https://github.com/MooncellWiki/ak-asset-storage/commit/20f7f943824eff28db327e78cc8109a366f7deba))

### ⚙️ Miscellaneous Tasks

- Release 0.24.0 ([58acfc5](https://github.com/MooncellWiki/ak-asset-storage/commit/58acfc579ab13187125b32f417a4e18f76b1c624))

## [0.23.1] - 2026-08-08

[2b259c1](2b259c1188be65125d0c3f4ebc049ef60ddd8b7e)...[8106fb3](8106fb36426ff4ac72fb317e902b573117365e33)

### 🐛 Bug Fixes

- Strip dot prefix from embedded asset lookup paths ([256a665](https://github.com/MooncellWiki/ak-asset-storage/commit/256a6652a4e3fe592403de98643791e856996800))

### ⚙️ Miscellaneous Tasks

- Release 0.23.1 ([8106fb3](https://github.com/MooncellWiki/ak-asset-storage/commit/8106fb36426ff4ac72fb317e902b573117365e33))

## [0.23.0] - 2026-08-06

[4859b39](4859b39884f036964761b1e1137cc6deb3a8d48f)...[2b259c1](2b259c1188be65125d0c3f4ebc049ef60ddd8b7e)

### 🧪 Testing

- Add more e2e test ([015aa4d](https://github.com/MooncellWiki/ak-asset-storage/commit/015aa4d71a16f78fcd9530577bc8919320770d73))

### ⚙️ Miscellaneous Tasks

- Update dependencies ([35c1a16](https://github.com/MooncellWiki/ak-asset-storage/commit/35c1a16682b6c5ca7539ab0f21c349b3236e7ab0))
- Release 0.23.0 ([2b259c1](https://github.com/MooncellWiki/ak-asset-storage/commit/2b259c1188be65125d0c3f4ebc049ef60ddd8b7e))

## [0.22.0] - 2026-06-17

[99e54a0](99e54a04cec127e888829812fdf7dd8dd45387d3)...[4859b39](4859b39884f036964761b1e1137cc6deb3a8d48f)

### 🚀 Features

- Add include/exclude filters to launch_container Docker launch API (#171) ([e30e655](https://github.com/MooncellWiki/ak-asset-storage/commit/e30e655d6726851cbeb39161e04d9d9355b964dc)), Co-authored-by:copilot-swe-agent[bot] <198982749+Copilot@users.noreply.github.com>

### ⚙️ Miscellaneous Tasks

- Release 0.22.0 ([4859b39](https://github.com/MooncellWiki/ak-asset-storage/commit/4859b39884f036964761b1e1137cc6deb3a8d48f))

## [0.21.0] - 2026-06-14

[d6092bf](d6092bf02cf5ef392b2bb93eef469358cc79b827)...[99e54a0](99e54a04cec127e888829812fdf7dd8dd45387d3)

### 🐛 Bug Fixes

- 第一次发现的时候不应该重新导入 (#169) ([cf51cb8](https://github.com/MooncellWiki/ak-asset-storage/commit/cf51cb84b086076a90047b109965c31a25fca789))

### 🚜 Refactor

- Replace item demand update api with a file change watcher (#170) ([87c749b](https://github.com/MooncellWiki/ak-asset-storage/commit/87c749bc9381272fdb6d98ae826f96173b787b0a))

### ⚙️ Miscellaneous Tasks

- Release 0.21.0 ([99e54a0](https://github.com/MooncellWiki/ak-asset-storage/commit/99e54a04cec127e888829812fdf7dd8dd45387d3))

## [0.20.0] - 2026-06-06

[7d9cc37](7d9cc37265b1ae7aa1bdef5e1e7863361515410e)...[d6092bf](d6092bf02cf5ef392b2bb93eef469358cc79b827)

### 🐛 Bug Fixes

- Make vue typecheck happy ([2c1cca6](https://github.com/MooncellWiki/ak-asset-storage/commit/2c1cca62f890efa676fb645d5867f7b3b46e3cc6))

### 🚜 Refactor

- Remove ddd (#163) ([8dd919b](https://github.com/MooncellWiki/ak-asset-storage/commit/8dd919b5df61ee8175d9662a3aab4f1af40c6e64))

### ⚙️ Miscellaneous Tasks

- Update dependencies ([8292939](https://github.com/MooncellWiki/ak-asset-storage/commit/829293966cc38445c439c16da02f4cb1530d79b8))
- Release 0.20.0 ([d6092bf](https://github.com/MooncellWiki/ak-asset-storage/commit/d6092bf02cf5ef392b2bb93eef469358cc79b827))

## [0.19.1] - 2026-06-02

[b009566](b009566b46a12e90a218a2f0781f256b2cd51237)...[7d9cc37](7d9cc37265b1ae7aa1bdef5e1e7863361515410e)

### 🐛 Bug Fixes

- Rustls CryptoProvider feature panic ([ad4163d](https://github.com/MooncellWiki/ak-asset-storage/commit/ad4163d6de22042ddfa4cc197ae7a7b9109b45e7))

### ⚙️ Miscellaneous Tasks

- Release 0.19.1 ([7d9cc37](https://github.com/MooncellWiki/ak-asset-storage/commit/7d9cc37265b1ae7aa1bdef5e1e7863361515410e))

## [0.19.0] - 2026-06-02

[7a76cef](7a76cef4921e0fd4dd2eaddf10052b0da0e8d956)...[b009566](b009566b46a12e90a218a2f0781f256b2cd51237)

### 🚀 Features

- Init (#158) ([31d8ca9](https://github.com/MooncellWiki/ak-asset-storage/commit/31d8ca9b3bf9d9130ec71fddbdb3d6bdb127fcb1)), Co-authored-by:Copilot Autofix powered by AI <175728472+Copilot@users.noreply.github.com>

---------, Co-authored-by:copilot-swe-agent[bot] <198982749+Copilot@users.noreply.github.com>, Co-authored-by:Copilot Autofix powered by AI <175728472+Copilot@users.noreply.github.com>

### 🐛 Bug Fixes

- Make clippy happy ([25f8565](https://github.com/MooncellWiki/ak-asset-storage/commit/25f856515d17546993401feded1f1cd573321431))

### ⚙️ Miscellaneous Tasks

- Revert: enable blacksmith docker cache ([492c372](https://github.com/MooncellWiki/ak-asset-storage/commit/492c37213ba8191fd789ea44133a36afcc8d360b))
- Revert: Migrate workflows to Blacksmith (#157) ([6352edf](https://github.com/MooncellWiki/ak-asset-storage/commit/6352edf7876357ca4a12dd009eaa9ace02167bd9))
- Change renovate ([564c48b](https://github.com/MooncellWiki/ak-asset-storage/commit/564c48b37eda8a69aee283eff2975ad1d5da4c9b))
- Update dependences ([301d59c](https://github.com/MooncellWiki/ak-asset-storage/commit/301d59cebb634f4c122aecf7d8a10a76b482781b))
- Release 0.19.0 ([b009566](https://github.com/MooncellWiki/ak-asset-storage/commit/b009566b46a12e90a218a2f0781f256b2cd51237))

## [0.18.1] - 2026-03-11

[810d2ab](810d2ab9b915019347e1eea1e9e4d58a1164f937)...[7a76cef](7a76cef4921e0fd4dd2eaddf10052b0da0e8d956)

### 🚀 Features

- Add retry logic to Docker image pull with exponential backoff (#156) ([3b7c0a4](https://github.com/MooncellWiki/ak-asset-storage/commit/3b7c0a41e536d2508988b5b70d1c3fd364e120ec)), Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* Improve retry logic with named constants and better error handling, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* Fix inconsistent attempt numbering in retry logs, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

---------, Co-authored-by:copilot-swe-agent[bot] <198982749+Copilot@users.noreply.github.com>, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

### 🐛 Bug Fixes

- Fmt and clippy ([d825106](https://github.com/MooncellWiki/ak-asset-storage/commit/d8251061901c06a68521fad1a3ef0406647bb479))

### ⚙️ Miscellaneous Tasks

- Migrate workflows to Blacksmith (#157) ([0c33320](https://github.com/MooncellWiki/ak-asset-storage/commit/0c3332032c646e82f9ee339cbe54c3f02707bdab)), Co-authored-by:blacksmith-sh[bot] <157653362+blacksmith-sh[bot]@users.noreply.github.com>
- Enable blacksmith docker cache ([a717e0e](https://github.com/MooncellWiki/ak-asset-storage/commit/a717e0e86938e75fcf3ffd2e434b1dcb1f5be195))
- Release 0.18.1 ([7a76cef](https://github.com/MooncellWiki/ak-asset-storage/commit/7a76cef4921e0fd4dd2eaddf10052b0da0e8d956))

## [0.18.0] - 2026-01-06

[37957cc](37957ccfa8a4afdaac2a0d38d625543cd86ea917)...[810d2ab](810d2ab9b915019347e1eea1e9e4d58a1164f937)

### 🐛 Bug Fixes

- Clippy ([2f58549](https://github.com/MooncellWiki/ak-asset-storage/commit/2f58549f967ac8225c77e89ad9c6f608f8f27c7a))

### ⚙️ Miscellaneous Tasks

- Update dependencies ([0cdcd4b](https://github.com/MooncellWiki/ak-asset-storage/commit/0cdcd4b0a2f035003143d3d19a4b57e1d368ff67))
- Update dependencies ([593195e](https://github.com/MooncellWiki/ak-asset-storage/commit/593195ef01a29641436267a87df32eef82735840))
- Release 0.18.0 ([810d2ab](https://github.com/MooncellWiki/ak-asset-storage/commit/810d2ab9b915019347e1eea1e9e4d58a1164f937))

## [0.17.0] - 2025-12-01

[9357c19](9357c19bbe65bef2a601ee679baafbea78c2d170)...[37957cc](37957ccfa8a4afdaac2a0d38d625543cd86ea917)

### ⚙️ Miscellaneous Tasks

- Update dependencies ([2cc9044](https://github.com/MooncellWiki/ak-asset-storage/commit/2cc9044ad98ab6044b434fd9d11e1cc28e82d989))
- Update dependencies ([5c44012](https://github.com/MooncellWiki/ak-asset-storage/commit/5c440123ee237845bf76139b5eca6650138d5c17))
- Update dependencies ([bc23854](https://github.com/MooncellWiki/ak-asset-storage/commit/bc238545255fed9f619700c2cf10d494ab31efeb))
- Release 0.17.0 ([37957cc](https://github.com/MooncellWiki/ak-asset-storage/commit/37957ccfa8a4afdaac2a0d38d625543cd86ea917))

## [0.16.0] - 2025-11-01

[9f87851](9f87851944389529aab08c4852e347d1fc521024)...[9357c19](9357c19bbe65bef2a601ee679baafbea78c2d170)

### 🚀 Features

- 搜索接口按字母序排序 ([934907a](https://github.com/MooncellWiki/ak-asset-storage/commit/934907a0dc856a8614d15e2f5a680798b4251514))

### ⚙️ Miscellaneous Tasks

- Update dependencies ([40eb15e](https://github.com/MooncellWiki/ak-asset-storage/commit/40eb15e2f3065f60de6e2a4a77a4f698e05b34b6))
- Release 0.16.0 ([9357c19](https://github.com/MooncellWiki/ak-asset-storage/commit/9357c19bbe65bef2a601ee679baafbea78c2d170))

## [0.15.2] - 2025-11-01

[f60d588](f60d588d89d525c4c6c8dec2a9ff833c3a7204b5)...[9f87851](9f87851944389529aab08c4852e347d1fc521024)

### ⚙️ Miscellaneous Tasks

- Release 0.15.2 ([9f87851](https://github.com/MooncellWiki/ak-asset-storage/commit/9f87851944389529aab08c4852e347d1fc521024))

### Build

- Fix permission ([88b87a0](https://github.com/MooncellWiki/ak-asset-storage/commit/88b87a00762e5ea79302b32da354bb0478e2a0ee))

## [0.15.1] - 2025-11-01

[3b6dbb3](3b6dbb31b7c754330941f96c48df30408bb1c7d6)...[f60d588](f60d588d89d525c4c6c8dec2a9ff833c3a7204b5)

### 🚀 Features

- Check file size before rendering: show warning for files >1MB (#136) ([7a68362](https://github.com/MooncellWiki/ak-asset-storage/commit/7a68362b289a07ce0d57f6730d6da9b8b187ffef)), Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* Add null check for props.node in isLargeTextFile, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

---------, Co-authored-by:copilot-swe-agent[bot] <198982749+Copilot@users.noreply.github.com>, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

### 🐛 Bug Fixes

- EncodeUri ([b33e906](https://github.com/MooncellWiki/ak-asset-storage/commit/b33e9067ae1d42ff6b030bfa045515f597eb985c))

### 🚜 Refactor

- Remove unused code ([53481af](https://github.com/MooncellWiki/ak-asset-storage/commit/53481af63701403c05b9e536c08a2ec83a6b360e))

### ⚙️ Miscellaneous Tasks

- Release 0.15.1 ([f60d588](https://github.com/MooncellWiki/ak-asset-storage/commit/f60d588d89d525c4c6c8dec2a9ff833c3a7204b5))

### Build

- Release to ghcr ([6b1b553](https://github.com/MooncellWiki/ak-asset-storage/commit/6b1b553ad74b7117cb8e3f83bd2bad6c30abd792))

## [0.15.0] - 2025-10-18

[38a4ff1](38a4ff1b06f396a501bee1990a008476560ae879)...[3b6dbb3](3b6dbb31b7c754330941f96c48df30408bb1c7d6)

### 🚀 Features

- Add copy button to diff page for command parameters (#132) ([63b2d26](https://github.com/MooncellWiki/ak-asset-storage/commit/63b2d26446799e9ba4d5581e0cab38677ff4bca8)), Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

---------, Co-authored-by:copilot-swe-agent[bot] <198982749+Copilot@users.noreply.github.com>, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>
- Implement GitHub-style dual-panel asset viewer (#134) ([466ab8a](https://github.com/MooncellWiki/ak-asset-storage/commit/466ab8a182c67225d0b67679552e29d810467dae)), Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* fix: add error handling for API failures in AssetTree, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* fix: rename catch parameter to follow linting rules, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* refactor: address code review feedback

- Fix children initialization to undefined for NTree lazy loading
- Move breadcrumb navigation to index.vue header
- Replace custom resizer with NSplit component
- Use useRouteQuery for URL synchronization
- Lift data management to index.vue to share between tree and content
- Fix icon centering in breadcrumb
- Move mobile menu button next to breadcrumb, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* refactor: improve data flow and type consistency

- Create shared TreeNode type in app/pages/asset/types/index.ts
- Change AssetTree to receive onLoad as prop instead of emitting
- Pass file size from treeData to AssetContent via props
- Remove unnecessary API call in AssetContent for file size
- Add size field to TreeNode interface for better data passing, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* fix: improve tree navigation and async handling

- Remove expand-on-click from NTree to prevent unwanted expansions
- Change onLoad prop to always return Promise<void> for consistency
- Add manual onLoad handling in watch for selectedPath
- Ensure tree expands and loads necessary nodes when path changes
- Await onLoad calls in handleSearchSelect for proper loading, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>

* refactor

* feat: apt path from env

---------, Co-authored-by:copilot-swe-agent[bot] <198982749+Copilot@users.noreply.github.com>, Co-authored-by:daflyinbed <21363956+daflyinbed@users.noreply.github.com>, Co-authored-by:xwbx <1677759063@qq.com>

### 📚 Documentation

- 兼容copilot ([e460918](https://github.com/MooncellWiki/ak-asset-storage/commit/e460918a24f973b361e0f86c327ff7bde4f5bae6))

### ⚙️ Miscellaneous Tasks

- Release 0.15.0 ([3b6dbb3](https://github.com/MooncellWiki/ak-asset-storage/commit/3b6dbb31b7c754330941f96c48df30408bb1c7d6))

## [0.14.0] - 2025-09-23

[715d7cf](715d7cfe2600fe26144cf7c7a281b7c53fe0df33)...[38a4ff1](38a4ff1b06f396a501bee1990a008476560ae879)

### 🐛 Bug Fixes

- Clippy ([e70d3f7](https://github.com/MooncellWiki/ak-asset-storage/commit/e70d3f7c0cc3da51e891348e8d270de503f5f79d))

### ⚙️ Miscellaneous Tasks

- Update dependencies ([90b2ae9](https://github.com/MooncellWiki/ak-asset-storage/commit/90b2ae97c18c760e58cb34ccb88b8ee7c1855983))
- Release 0.14.0 ([38a4ff1](https://github.com/MooncellWiki/ak-asset-storage/commit/38a4ff1b06f396a501bee1990a008476560ae879))

## [0.13.3] - 2025-08-15

[0bfddb6](0bfddb6a45de8b91b11e61837cc7d19c2a37f2ae)...[715d7cf](715d7cfe2600fe26144cf7c7a281b7c53fe0df33)

### 🐛 Bug Fixes

- Memory leak ([39c4d48](https://github.com/MooncellWiki/ak-asset-storage/commit/39c4d4807c75bd4dc1dfe6deb0205e3e43bc0db5))

### ⚙️ Miscellaneous Tasks

- Release 0.13.3 ([715d7cf](https://github.com/MooncellWiki/ak-asset-storage/commit/715d7cfe2600fe26144cf7c7a281b7c53fe0df33))

## [0.13.2] - 2025-08-15

[d73282e](d73282e44b9556594a3870659ab584fd5ee661ec)...[0bfddb6](0bfddb6a45de8b91b11e61837cc7d19c2a37f2ae)

### 🐛 Bug Fixes

- Memory leak ([c5f07cf](https://github.com/MooncellWiki/ak-asset-storage/commit/c5f07cf85d3037e2370e59bd88f595dd0b366821))

### ⚙️ Miscellaneous Tasks

- Fix lint-stage ([6c342dc](https://github.com/MooncellWiki/ak-asset-storage/commit/6c342dce682053302c2bd8170612f78bb4ae7c40))
- Release 0.13.2 ([0bfddb6](https://github.com/MooncellWiki/ak-asset-storage/commit/0bfddb6a45de8b91b11e61837cc7d19c2a37f2ae))

## [0.13.1] - 2025-08-15

[19b0e76](19b0e769df22eb5f6b557fdd05440f5b0493d262)...[d73282e](d73282e44b9556594a3870659ab584fd5ee661ec)

### 🚀 Features

- Docker support attach to network ([1adb98e](https://github.com/MooncellWiki/ak-asset-storage/commit/1adb98ee105086e38561f4f98468627ee07e4248))

### ⚙️ Miscellaneous Tasks

- Enable rust cache ([5c78fde](https://github.com/MooncellWiki/ak-asset-storage/commit/5c78fde008298f12db4de89754c0d2b22eeafe64))
- Run cargo fmt and cargo clippy when has rs file change ([1fc921a](https://github.com/MooncellWiki/ak-asset-storage/commit/1fc921ab316fe00da1194f4b0066513475b40d7c))
- Release 0.13.1 ([d73282e](https://github.com/MooncellWiki/ak-asset-storage/commit/d73282e44b9556594a3870659ab584fd5ee661ec))

## [0.13.0] - 2025-08-15

[7391e1b](7391e1b4b20db3656dc46d4a90fd333d9bcec294)...[19b0e76](19b0e769df22eb5f6b557fdd05440f5b0493d262)

### 🚀 Features

- Docker api ([7ba9be4](https://github.com/MooncellWiki/ak-asset-storage/commit/7ba9be4994e784daf67bb86316a027b163d90574))

### 🐛 Bug Fixes

- Layout (#128) ([9ffb981](https://github.com/MooncellWiki/ak-asset-storage/commit/9ffb9812b39e7d13560cd1c4d851eda0fe77b819)), Co-authored-by:StarHeartHunt <starheart233@gmail.com>

### ⚡ Performance

- Use mimalloc ([2c3c761](https://github.com/MooncellWiki/ak-asset-storage/commit/2c3c76115dda19ad01b6cfd5d9664a4bf0670ebc))

### ⚙️ Miscellaneous Tasks

- Release 0.13.0 ([19b0e76](https://github.com/MooncellWiki/ak-asset-storage/commit/19b0e769df22eb5f6b557fdd05440f5b0493d262))

## [0.12.2] - 2025-08-04

[a86eb3c](a86eb3cd8cbfbdf0896c4f60199e9a1954f994ff)...[7391e1b](7391e1b4b20db3656dc46d4a90fd333d9bcec294)

### 🐛 Bug Fixes

- Start download immedate ([4bb7d21](https://github.com/MooncellWiki/ak-asset-storage/commit/4bb7d21847d8e309157ce501e8e936e5880ca0bf))

### ⚙️ Miscellaneous Tasks

- Release 0.12.2 ([7391e1b](https://github.com/MooncellWiki/ak-asset-storage/commit/7391e1b4b20db3656dc46d4a90fd333d9bcec294))

## [0.12.1] - 2025-08-02

[13a007e](13a007eab57e6018d615df201462957f3228836a)...[a86eb3c](a86eb3cd8cbfbdf0896c4f60199e9a1954f994ff)

### 🐛 Bug Fixes

- Pull docker image with credentials ([dc1d79e](https://github.com/MooncellWiki/ak-asset-storage/commit/dc1d79e9d0d2a76e497c382bc208a490b4ef83d1))
- Sentry ([a7a3eb8](https://github.com/MooncellWiki/ak-asset-storage/commit/a7a3eb86e319424763515e9c21a67a2fb8d66cf8))
- Download ([472740e](https://github.com/MooncellWiki/ak-asset-storage/commit/472740ef80accd92433e18a1c497fcd5f39297c1))

### ⚙️ Miscellaneous Tasks

- Add claude-code ([e824720](https://github.com/MooncellWiki/ak-asset-storage/commit/e824720ead3adbb76d4fc23b4eb3035353ac1f8e))
- Fix claude-code ([ee76124](https://github.com/MooncellWiki/ak-asset-storage/commit/ee761241bb51744fad9e48d1fc39d7cccd0aa48f))
- Release 0.12.1 ([a86eb3c](https://github.com/MooncellWiki/ak-asset-storage/commit/a86eb3cd8cbfbdf0896c4f60199e9a1954f994ff))

## [0.12.0] - 2025-07-31

[eede223](eede2231e9098e6a1161cfb1fc79b92eb7e6ad18)...[13a007e](13a007eab57e6018d615df201462957f3228836a)

### 🚀 Features

- Support like search ([c4f7060](https://github.com/MooncellWiki/ak-asset-storage/commit/c4f70602b715b094ffc73867a39211e9589a32c0))
- 显示完整路径 ([8374a6f](https://github.com/MooncellWiki/ak-asset-storage/commit/8374a6fb356e5af2cf00ce8d8d23d025ae44b87f))

### 🐛 Bug Fixes

- File table ([c5397d6](https://github.com/MooncellWiki/ak-asset-storage/commit/c5397d647a45154896f4450f30c7d1273d053276))

### ⚙️ Miscellaneous Tasks

- Add contributing.md ([e2e7caf](https://github.com/MooncellWiki/ak-asset-storage/commit/e2e7caf1b3b78e2b10ef443f75ad3fc9c6fcbd37))
- Update dependencies ([112fb6b](https://github.com/MooncellWiki/ak-asset-storage/commit/112fb6b29335cf107a00c86385ee3e13a18c1639))
- Update rust ([aa24b98](https://github.com/MooncellWiki/ak-asset-storage/commit/aa24b9896bcf36f2102f2b9f07798a7df02bfc1d))
- Release 0.12.0 ([13a007e](https://github.com/MooncellWiki/ak-asset-storage/commit/13a007eab57e6018d615df201462957f3228836a))

## [0.11.0] - 2025-07-27

[03db722](03db722ca6a7ce7e8e1abea09fd3c97a1b1c7098)...[eede223](eede2231e9098e6a1161cfb1fc79b92eb7e6ad18)

### 🚀 Features

- Seed ([2169669](https://github.com/MooncellWiki/ak-asset-storage/commit/2169669146b9ee4174568aa53738f6bf8f861c1b))
- Openapi and scalar ([02f4417](https://github.com/MooncellWiki/ak-asset-storage/commit/02f4417a5f61fdfcb5b04e45c6a8475633fef480))
- Support minio ([2ad67cc](https://github.com/MooncellWiki/ak-asset-storage/commit/2ad67cc60b70942eeb9b28587a51ed626908c086)), feat:always download data from remote
- Serve frontend ([f66a881](https://github.com/MooncellWiki/ak-asset-storage/commit/f66a88125702ef185ef0eb1f6575013884194893))
- 显示版本状态 ([8ce2488](https://github.com/MooncellWiki/ak-asset-storage/commit/8ce24889ae12a0ed3f7207b56e31873eeb007de8))
- Support start server without start worker ([a9c2942](https://github.com/MooncellWiki/ak-asset-storage/commit/a9c294258f0a75e7c33965ee0a0ae97844e69d64))
- Version list接口不响应hot update list ([0730653](https://github.com/MooncellWiki/ak-asset-storage/commit/0730653f8cb41d0dc1f1115bb5052e22ac66d342))
- 支持版本没选全的情况 ([5dedd31](https://github.com/MooncellWiki/ak-asset-storage/commit/5dedd31ce03268cd598ba93adab409f1ec3ae053))
- 支持搜索 ([592cba7](https://github.com/MooncellWiki/ak-asset-storage/commit/592cba747d96789c7ac1260fd6d80053dba8bb1d))
- Better download file name ([4186210](https://github.com/MooncellWiki/ak-asset-storage/commit/4186210282f6c1e2f28e3580a5124cd5e5bdd29d))
- Add sentry for backend ([2ff948a](https://github.com/MooncellWiki/ak-asset-storage/commit/2ff948a37d9a5024ce7c176c7c82bee67b56d4f2))
- Concurrent download ([c63b73c](https://github.com/MooncellWiki/ak-asset-storage/commit/c63b73c17343143142a6b62153a349d9f9a8c000))
- Item_demand ([b9be383](https://github.com/MooncellWiki/ak-asset-storage/commit/b9be383104912e57b77bf6244b2e3b4318965057))
- Torappu assets ([f9264d6](https://github.com/MooncellWiki/ak-asset-storage/commit/f9264d6dfc2574beec58f6e961f4e0a4c9aaec50))
- Trigger Torappu and Ptilopsis Bot (#117) ([a670787](https://github.com/MooncellWiki/ak-asset-storage/commit/a67078774956af206ef37e09958e7be68ae67d68))

### 🐛 Bug Fixes

- Ci ([ef378a1](https://github.com/MooncellWiki/ak-asset-storage/commit/ef378a132c8fff86943212a302f958ed7ed4289c))
- Format ([a6d57b5](https://github.com/MooncellWiki/ak-asset-storage/commit/a6d57b529f1ad0efd15a9bd562be27b00c319e30))
- Features and lint ([58e71bf](https://github.com/MooncellWiki/ak-asset-storage/commit/58e71bf5e50da35208a433822fd1b782c90d13a6))
- Update title ([d54d4db](https://github.com/MooncellWiki/ak-asset-storage/commit/d54d4db33a2fcc58e2d17f0ab346265d97eeaf52))
- 优化seed逻辑 ([9e15d3c](https://github.com/MooncellWiki/ak-asset-storage/commit/9e15d3c74e9b33182cacfda41587d68d4d571a7d))
- Check resp code when download ([b57433c](https://github.com/MooncellWiki/ak-asset-storage/commit/b57433c0991891c692a33b24e6d6898ed2198c58))
- Fallback to index.html when asset not found ([5aabd20](https://github.com/MooncellWiki/ak-asset-storage/commit/5aabd20468d6c1063c600132eed04a274beeb871))
- Email url ([4214598](https://github.com/MooncellWiki/ak-asset-storage/commit/4214598955c67ff62985b96164180da94e377467))
- Update field ([b54e9bb](https://github.com/MooncellWiki/ak-asset-storage/commit/b54e9bbcdeba21feef1658ab7fb7f56247e4de41))
- Version list接口不响应hot update list ([dd9f08f](https://github.com/MooncellWiki/ak-asset-storage/commit/dd9f08ff5a1989f45eff266dcd8bd9bd881863dc))
- Content type ([09300c1](https://github.com/MooncellWiki/ak-asset-storage/commit/09300c18282dee7090e949ba4bdb64a590188533))
- 点到父节点上时不显示弹窗 ([9ffb3c5](https://github.com/MooncellWiki/ak-asset-storage/commit/9ffb3c5e3b2bfd00aa96f0a1c17156101f2862ae))
- Embed path ([8399e17](https://github.com/MooncellWiki/ak-asset-storage/commit/8399e170ed4af850e66281bbaebffcb1ee7743a2))
- Hash ([0bcc5dd](https://github.com/MooncellWiki/ak-asset-storage/commit/0bcc5dd1b515dbaa7b38f0ef30ca08fffddbad90))
- Tests ([7ca8938](https://github.com/MooncellWiki/ak-asset-storage/commit/7ca89388dc936f37061b696a5051b83dadefc8a6))
- Sqlx ([87e5063](https://github.com/MooncellWiki/ak-asset-storage/commit/87e5063e5ea3cc47c4e8ba8877514f97b8d2255d))
- Cargo release ([22b9e69](https://github.com/MooncellWiki/ak-asset-storage/commit/22b9e6938f83ae79f42ac20af6b8ab5a9433e78b))
- Dockerfile ([32e7166](https://github.com/MooncellWiki/ak-asset-storage/commit/32e7166f2aa8713fedb522e88d9724fde7bf4460))
- Dockerfile ([ddb23bd](https://github.com/MooncellWiki/ak-asset-storage/commit/ddb23bdc6aa6de3a7d9cb6bc1fa85edf3282a915))
- Align path with torappu backend ([3c4976f](https://github.com/MooncellWiki/ak-asset-storage/commit/3c4976faf1a2895611646afc1b56dbfd7189caba))
- Front end asset dir ([a51ce33](https://github.com/MooncellWiki/ak-asset-storage/commit/a51ce33abde09ff21a951c83ceec8c81b44b44ed))

### 🚜 Refactor

- Clippy ([270fdb6](https://github.com/MooncellWiki/ak-asset-storage/commit/270fdb6318889626f5d729a49b44c6e3ee513da9))
- Split download and check task ([d404f97](https://github.com/MooncellWiki/ak-asset-storage/commit/d404f975ee26ad3096c775131b04273f400a85db))
- Remove loco ([b474219](https://github.com/MooncellWiki/ak-asset-storage/commit/b4742195b3b77137810034dd587d348faeb04ea2))
- Redesign database layout ([e074a82](https://github.com/MooncellWiki/ak-asset-storage/commit/e074a821af1cbb2b51d479c7fb125795b753f9f7))
- Monorepo ([80e7ca7](https://github.com/MooncellWiki/ak-asset-storage/commit/80e7ca75554efe2deea963ea8c6b8ff67a2db751))
- Move position ([15bca67](https://github.com/MooncellWiki/ak-asset-storage/commit/15bca67683dc1b776824ca50745d5f19729280c1))
- 拉平目录结构，从sea-orm换成sqlx ([1bcf9d9](https://github.com/MooncellWiki/ak-asset-storage/commit/1bcf9d9e94b04d67c3a941690d72b8e3e50fc232))

### 📚 Documentation

- Update readme ([db0a5c9](https://github.com/MooncellWiki/ak-asset-storage/commit/db0a5c92c7ae588c3f364887cbf4c26b2f145823)), chore:format
- Update sql ([87cc180](https://github.com/MooncellWiki/ak-asset-storage/commit/87cc180cba44d19f9fbca0bbda7f9b81aa0efcfb))

### ⚙️ Miscellaneous Tasks

- Update git hook ([129f669](https://github.com/MooncellWiki/ak-asset-storage/commit/129f66998cce863ec01c7c40d607647e46cf8996))
- Update gitignore ([734d649](https://github.com/MooncellWiki/ak-asset-storage/commit/734d649873ce183498e775fdf634ebc892b42c0d))
- Release tools ([50dc5c2](https://github.com/MooncellWiki/ak-asset-storage/commit/50dc5c2c6011dfc6c90200d620d520c060f06b32))
- Fix ci ([ede4baf](https://github.com/MooncellWiki/ak-asset-storage/commit/ede4baf6839964a5e50583b84b37cafa6024a8af))
- Setup git-cliff and cargo release ([095113a](https://github.com/MooncellWiki/ak-asset-storage/commit/095113a95980a53c13720afe8d295f8ddd5ef7f7))
- Release 0.1.0 ([2c595c2](https://github.com/MooncellWiki/ak-asset-storage/commit/2c595c2a8fd0dd9e77a97ec196e04bf7c2ec9b3a))
- Run eslint in ci ([228d265](https://github.com/MooncellWiki/ak-asset-storage/commit/228d265dbcb876bcca401e098705ddfeeb88853a))
- Release docker image ([c5a6d4c](https://github.com/MooncellWiki/ak-asset-storage/commit/c5a6d4c54ef1595c4ccab98713ffb7066a013178))
- Fix eslint ([9042642](https://github.com/MooncellWiki/ak-asset-storage/commit/9042642909b310140fb175771c6475c6d45c62a3))
- Update changelog template ([799d1a0](https://github.com/MooncellWiki/ak-asset-storage/commit/799d1a0a2ff5638d0e4659c48d14d7b8dc148758))
- Release 0.2.0 ([8af205a](https://github.com/MooncellWiki/ak-asset-storage/commit/8af205a81d1c7a03ab32f85d10330832e83aaa27))
- Release 0.3.0 ([b979426](https://github.com/MooncellWiki/ak-asset-storage/commit/b979426e7d60c308fb149f385243f1bb0e99b6e9))
- Update dependencies ([48be2fc](https://github.com/MooncellWiki/ak-asset-storage/commit/48be2fcfbd38164746a16634e87df8cfe5123009))
- Release 0.4.0 ([364ef9c](https://github.com/MooncellWiki/ak-asset-storage/commit/364ef9c890a2a8536b25429921ad113d7cdcc39e))
- Update dependencies ([47fe5b7](https://github.com/MooncellWiki/ak-asset-storage/commit/47fe5b76e82e0f03e0116a25a6f499d08b5d70a1))
- Update dependencies ([6c099e5](https://github.com/MooncellWiki/ak-asset-storage/commit/6c099e58bfe0d9b54d3929a61812548b99c1f54e))
- Update pnpm to v9.15.0 (#27) ([453dee3](https://github.com/MooncellWiki/ak-asset-storage/commit/453dee3b42712559f45b0bc5ae2e1909aa6d7507)), Co-authored-by:renovate[bot] <29139614+renovate[bot]@users.noreply.github.com>
- Update tokio-tracing monorepo (#26) ([10a9c16](https://github.com/MooncellWiki/ak-asset-storage/commit/10a9c16cdcf3eb5296fc2dcfa7fb32487156b0ed)), Co-authored-by:renovate[bot] <29139614+renovate[bot]@users.noreply.github.com>
- Lock file maintenance (#28) ([6b9de3a](https://github.com/MooncellWiki/ak-asset-storage/commit/6b9de3a406179f71a99b47bf791afcd6e445a9e0)), Co-authored-by:renovate[bot] <29139614+renovate[bot]@users.noreply.github.com>
- Release 0.5.0 ([1a3d11f](https://github.com/MooncellWiki/ak-asset-storage/commit/1a3d11f7e01209757084f96fbb3d15c8beee5bdd))
- Release 0.5.1 ([0d32eb5](https://github.com/MooncellWiki/ak-asset-storage/commit/0d32eb583b6974448079f5e624071b067bc3e16a))
- Release 0.5.2 ([e816993](https://github.com/MooncellWiki/ak-asset-storage/commit/e816993999b50e6fb21904c0e1846bd8f67850c4))
- Release 0.6.0 ([0b1a038](https://github.com/MooncellWiki/ak-asset-storage/commit/0b1a038f74e7d037bac300875ec1cbe6c25a4d40))
- Release 0.7.0 ([88702fe](https://github.com/MooncellWiki/ak-asset-storage/commit/88702fef70939ace78bd2aafeb3101311824b4f8))
- Release 0.7.1 ([79324f6](https://github.com/MooncellWiki/ak-asset-storage/commit/79324f6747b7354abbb91cb17795147a65973845))
- Fix ([cd016c1](https://github.com/MooncellWiki/ak-asset-storage/commit/cd016c190f051b40a240529f9bc72cd3f227b22d))
- Update deps ([c8b23c2](https://github.com/MooncellWiki/ak-asset-storage/commit/c8b23c2ffb25ee40c349b697b5136a46ff863b65))
- Fix ([d2af6e3](https://github.com/MooncellWiki/ak-asset-storage/commit/d2af6e3e87a6e4f9c31cbd5466be12b861840f6b))
- Add desc ([7740ad0](https://github.com/MooncellWiki/ak-asset-storage/commit/7740ad07f35c3b73f1f5d6109c39df02f9a16879))
- Release 0.8.0 ([a4fc94f](https://github.com/MooncellWiki/ak-asset-storage/commit/a4fc94f850488becf53db5acfdc1e82bac27aee5))
- Disable debug sentry ([bcd81cd](https://github.com/MooncellWiki/ak-asset-storage/commit/bcd81cd4039bd7751686d26e0b0d2c706638ec6a))
- Release 0.8.1 ([ecf87e9](https://github.com/MooncellWiki/ak-asset-storage/commit/ecf87e9dcb37216a18036fb0388438464dcd6f42))
- Update ([a8bda4e](https://github.com/MooncellWiki/ak-asset-storage/commit/a8bda4e6aa86250a297f52191b8c9ba93d567b91))
- Update dependencies ([c8a2558](https://github.com/MooncellWiki/ak-asset-storage/commit/c8a2558481545f5c6c336e514d1acb3cac12f403))
- Update dependencies ([fbb79c8](https://github.com/MooncellWiki/ak-asset-storage/commit/fbb79c8327c89134f9d33eafcd52d265cdb19dc2))
- Update dependencies ([e0a1ea3](https://github.com/MooncellWiki/ak-asset-storage/commit/e0a1ea3870795c75710030f8d33845cdb84db85d))
- Update node ([366aaf4](https://github.com/MooncellWiki/ak-asset-storage/commit/366aaf4cdf61f45edc45ba556a7c59fc9f4fc721))
- Disable eslint ([5e76f49](https://github.com/MooncellWiki/ak-asset-storage/commit/5e76f490c316d43bd0d7f94fbf48d368deb84b8d))
- Release 0.9.0 ([dfbada0](https://github.com/MooncellWiki/ak-asset-storage/commit/dfbada0ab66b5f9b22247585541bf7eeaafe655c))
- Update dependencies ([316588b](https://github.com/MooncellWiki/ak-asset-storage/commit/316588b28aadc11c132e30ca9ad7c262bfed7d49))
- Release 0.10.0 ([f5ab6f7](https://github.com/MooncellWiki/ak-asset-storage/commit/f5ab6f701879d15f17060a01008dc880ef6e7e98))
- Release 0.10.1 ([674fb0f](https://github.com/MooncellWiki/ak-asset-storage/commit/674fb0f7b1ef1d2dcf0cc877cb0338553ac9d469))
- Release 0.10.2 ([25608e6](https://github.com/MooncellWiki/ak-asset-storage/commit/25608e65a0ade260c5a15c12f3fd0ddc5e6e6438))
- Release 0.10.3 ([9db419d](https://github.com/MooncellWiki/ak-asset-storage/commit/9db419dddd549965fd19375c6f117377b0f9b6a0))
- Release 0.10.4 ([87fd30b](https://github.com/MooncellWiki/ak-asset-storage/commit/87fd30bab1c3917876b29bf59f1e5b6c3f1d3d25))
- Fix changelog ([10f0d17](https://github.com/MooncellWiki/ak-asset-storage/commit/10f0d1739b428ff96f854a26367d2cc0d568b884))
- Release 0.11.0 ([eede223](https://github.com/MooncellWiki/ak-asset-storage/commit/eede2231e9098e6a1161cfb1fc79b92eb7e6ad18))

### Refactor

- Move to multi crates (#116) ([cdae1e3](https://github.com/MooncellWiki/ak-asset-storage/commit/cdae1e30c8ce14d1b34a22d44fa78c89b293a0c0))

<!-- generated by git-cliff -->
