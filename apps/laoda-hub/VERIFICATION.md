# 迁移验证记录

2026-12-17，macOS / Apple Silicon，Rust 1.99.1。

## 自动验证

- `cargo test --workspace --locked`：113 项 Rust 测试通过。
- `cargo clippy --workspace --all-targets --locked -- -D warnings`：通过。
- `cargo fmt --all -- --check`：通过。
- `node --test apps/laoda-hub/bin/tests/configuration.test.mjs`：4 项配置导出测试通过。
- `node --check`：Hub 与 Harness 浏览器脚本语法检查通过。

测试在允许本机监听的环境执行；普通沙箱会阻止 HTTP/TLS 测试绑定随机端口。

覆盖范围包括 Gateway 的 20 项既有测试；家庭任务审批、读回、配对与接口；新版 Harness 的模型/工具循环、压缩、会话分页、重启恢复、取消与后台进程；Rust Proxy 的客户端认证、请求头隔离、profile、凭据重读、压缩转发、gzip 事件流、流中断和通过模拟 Codex app-server 续期；Hub 设置应用失败恢复及本机管理入口保护。

## 实际页面

使用独立临时数据目录、模拟家庭和本机假模型服务，未读取真实模型密钥或操作真实米家设备：

- 四个模块入口、设置保存、Proxy 与 Harness 启用成功。
- 对话经过 Hub → Rust Proxy → 模拟模型完整返回，显示模型与 token 用量。
- 停止并重启 Hub 后，模块配置和已完成对话恢复。
- 修改代理监听端口后，生成的 API 地址及客户端配置同步更新。
- 模拟灯完成“提交 → 等待确认 → 确认 → 读回已开启”流程。
- 1366px 桌面、390px 窄屏，浅色与深色主题可用；窄屏未出现页面横向溢出。
- Tab 可到达工作目录等输入，键盘焦点环可见；主题与视口测试后已恢复。

## 尚未实测

真实 ChatGPT 登录续期及真实模型请求、真实米家登录与设备写入、Linux/Windows 构建运行、公网 Gateway 部署、屏幕阅读器和 200% 文字缩放。新版 Harness 的 Windows 进程实现沿用迁入源码。

原 Python/Node 程序和 Git 元数据保存在本机 `.data/migration/`。该目录用于保留迁移前资料，不参与构建或运行。


## 用户级存储调整

- 已移除 Hub 的工作目录设置、工作区提示及对话索引中的目录/provider 绑定。
- 统一目录为 `~/.laoda`；主题偏好也写入服务端 `config.json`。
- 添加跨启动目录恢复、跨 provider 共用会话、迁移锁冲突与 SQLite WAL 备份测试。
- 实际迁入原中枢 1 个对话，旧配置、米家与家庭数据、模型配置及原代码资料已保存在用户目录；旧资料归档在 `legacy/`。
- 原目标目录里的初始化数据另外保留在 `legacy/laoda-before-import-…/`，没有覆盖或丢弃。
- 中枢恢复到原来的 8787 / 8790 端口，Proxy 保持原来的 8789 端口。

本轮补验：主题设置写入服务端文件并跨启动目录重启恢复；实际设置页显示统一存储路径且没有工作区字段，390px 窄屏无页面横向溢出。此次未重新实测深色和 200% 字号。

### 工作区 Agent 的隔离端到端验证

```sh
cargo build --locked -p laoda-hub-harness --bin workspace-agent
LAODA_TEST_WORKSPACE_AGENT="$PWD/target/debug/workspace-agent" cargo test --locked -p laoda-hub --test harness workspace_agents_execute -- --ignored
```

使用真实 Hub 和两个真实 Agent 二进制、临时证书与只在本机监听的模拟上游。验证设备凭据不可混用，设备不能脱离任务调用模型，同名工作区只使用选中的终端执行，全局 Chat 不使用终端工具，以及重启后可读历史、离线工作区不回退到中枢。Windows 使用 `.exe`，并用所用 shell 的方式设置上述环境变量。
