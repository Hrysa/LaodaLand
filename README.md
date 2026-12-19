# 牢大应用合集 · LaodaLand

| 入口 | 用途 |
| --- | --- |
| [牢大中枢](apps/laoda-hub/README.md) | HTTPS 管理、模型代理、对话与工作区、家庭设备 |
| [网关与 Expose](apps/laoda-gateway/README.md) | 内嵌或独立的 HTTPS 反向代理、可选公网入口 |
| [牢大快跑 · iPhone](apps/laoda-kuaipao-ios/README.md) | 家庭、语音与文字指令、电视点播和小米遥控 |
| [牢大电视](apps/laoda-tv/README.md) | Android TV 桌面、影音播放、手机配对与安装 |
| [共享设计语言](docs/design/README.md) | 品牌、参数、组件和各端适配 |

## 启动中枢

在仓库根目录执行。安装 [项目指定的 Rust 工具链](rust-toolchain.toml)、Node.js 22.16+ 和 npm。Cargo 会构建并内嵌前端，首次构建需要能下载依赖或已有缓存。

```sh
cargo run --locked -p laoda-hub
```

打开 [HTTPS 管理页](https://localhost/)，核对本机证书。首次安装用 `admin` 和 `~/.laoda/data/identity/initial-password` 中的随机密码登录并改密。监听范围、隔离数据目录与模块设置见[中枢运行说明](apps/laoda-hub/README.md)。需要自动重启、更新或回滚时改用 [Supervisor](apps/laoda-hub/supervisor/README.md)，不要同时启动两个实例。

- 网页使用米家：改用 `node make.mjs hub`。它默认选择米家配置，不会自动开放手机接口。
- 手机接入：按[家庭模块](apps/laoda-hub/README.md#家庭模块)选择连接方式。小米遥控和牢大电视点播不依赖中枢。
- 开发接口：[家庭与模型代理 OpenAPI](packages/contracts/openapi.yaml)、[米家客户端](packages/laoda-miot/README.md)、[对话 Harness](apps/laoda-hub/harness/README.md)。`packages/laoda-harness` 处理家庭任务审批与执行，不是对话模块。

## 构建与验证

`make.mjs` 支持多个任务顺序执行，任一失败即停止。用 `--dry-run` 查看命令。以下命令按平台和改动范围选用：

```sh
node make.mjs --help
node make.mjs hub-release gateway-release
node --test make.test.mjs apps/laoda-hub/supervisor/supervisor.test.mjs
node make.mjs rust-test
cargo clippy --workspace --all-targets --locked -- -D warnings
node make.mjs ios-core-test ios-state-test  # macOS，Swift 工具链
node make.mjs tv-test                      # Android SDK、JDK 和本地签名；不安装
```

`node make.mjs test` 在 Windows 只运行 Rust 测试，其他平台还会尝试 Swift 测试。中枢专项与隔离联调见[验证指南](apps/laoda-hub/VERIFICATION.md)。
