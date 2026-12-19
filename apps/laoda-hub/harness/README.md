# Hub Harness

`laoda-hub-harness` 提供多轮对话、Responses 工具循环、上下文压缩、后台进程和会话持久化。Hub 的 HTTP 入口和管理界面由 `../bin` 承载。家庭设备任务审批由独立的 `packages/laoda-harness` 处理。

- Chat 不注册本机工具。未绑定工作区的 Harness 以数据目录内的 `files/` 为工具起点；工作区会话使用绑定目录，远程任务由绑定的终端执行。工作目录不是安全沙箱。
- 会话索引、日志和工作区信息保存在数据目录的 `data/harness/`。权限、备份与终端配对见[中枢说明](../README.md#harness-对话)。
- 单次 CLI 默认注册文件与 Shell 工具，使用 `--no-tools` 可关闭；配置默认读取数据目录下的 `models.json`，可通过 `--config` 指定。

在合集根目录运行：

```sh
cargo run --locked -p laoda-hub
# 单次命令，不启动 Web 服务：
cargo run --locked -p laoda-hub-harness --bin harness -- --config /path/to/models.json --no-tools "你好"
# 模块测试；Hub Web 行为测试位于 bin/tests/harness.rs：
cargo test --locked -p laoda-hub-harness -p laoda-hub
```
