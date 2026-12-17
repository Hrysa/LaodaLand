# Hub Harness

本目录迁自 `codex-proxy/harness`，以新版源码为准。作为 `laoda-hub-harness` 库提供多轮对话、Responses 工具循环、上下文压缩、文件与 Shell 工具、后台进程和 JSONL 会话持久化。

所有 Web UI 和 HTTP 入口统一由 `../bin` 承载，本库不提供页面或独立 HTTP 服务。入口为 `server::Service::open` 和 `Service::dispatch`；主程序负责模块生命周期、模型配置、本机访问控制和会话路径。数据默认统一保存到 `~/.laoda/`，不再有工作区绑定或按 provider 分库。相对文件路径及 Shell 初始目录为 `files/`；工具同时接受绝对路径。家庭任务审批仍由 `packages/laoda-harness` 提供。

在合集根目录运行：

```sh
cargo run --locked -p laoda-hub
# 单次命令，不启动 Web 服务：
cargo run --locked -p laoda-hub-harness --bin harness -- --config /path/to/models.json --no-tools "你好"
# 模块测试；Hub Web 行为测试位于 bin/tests/harness.rs：
cargo test --locked -p laoda-hub-harness -p laoda-hub
```

模型配置、工具权限、数据目录和 UI 使用方式见 [Hub 说明](../README.md)。单次 CLI 的参数可用 `--help` 查看。CLI 沿用新版默认启用文件/Shell 的行为，可用 `--no-tools` 关闭；Hub UI 默认关闭工具。
