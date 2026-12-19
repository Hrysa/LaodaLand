# 中枢验证指南

以下命令从仓库根目录执行。按改动选择检查；本页说明验证方法，不代表当前提交已通过。

## 自动测试

```sh
cargo test --locked -p laoda-hub -p laoda-hub-harness -p laoda-hub-proxy
cargo test --locked -p laoda-gateway-server
node --test apps/laoda-hub/bin/tests/configuration.test.mjs apps/laoda-hub/supervisor/supervisor.test.mjs
```

浏览器模拟测试见[前端说明](frontend/README.md)。模拟响应不验证登录、真实模型、米家控制或公网证书。

## 本机隔离检查

在未设置其他业务环境变量的终端运行（macOS / Linux）：

```sh
export LAODA_DATA_DIR="$(mktemp -d)"
LAODA_HTTPS_BIND=127.0.0.1:8443 LAODA_BIND=127.0.0.1:8787 cargo run --locked -p laoda-hub
```

- 另开终端运行 `curl http://127.0.0.1:8787/health` 检查家庭 HTTP 接口。它不代表管理页、代理或 Supervisor 健康。
- 核对本机证书后打开 `https://localhost:8443/`，使用临时目录 `data/identity/initial-password` 登录，检查改密、四个模块切换、设置保存及重启后恢复。重启时沿用同一临时目录。
- 在 macOS 可运行 `LAODA_TEST_URL=http://127.0.0.1:8787 swift test --package-path apps/laoda-kuaipao-ios/Core` 验证手机协议。结束后停机，妥善清理临时数据，关闭测试终端。

## 工作区 Agent 的隔离端到端验证

```sh
cargo build --locked -p laoda-hub-harness --bin workspace-agent
LAODA_TEST_WORKSPACE_AGENT="$PWD/target/debug/workspace-agent" cargo test --locked -p laoda-hub --test harness workspace_agents_execute -- --ignored
```

使用真实 Hub 和两个真实 Agent 二进制、临时证书与只在本机监听的模拟上游。验证设备凭据不可混用，设备不能脱离任务调用模型，同名工作区只使用选中的终端执行，全局 Chat 不使用终端工具，以及重启后可读历史、离线工作区不回退到中枢。Windows 使用 `.exe`，并用所用 shell 的方式设置上述环境变量。
