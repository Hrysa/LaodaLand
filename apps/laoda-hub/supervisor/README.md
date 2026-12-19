# 中枢 Supervisor（可选，Windows / macOS，Node.js 22.16+）

先停止单独运行的中枢。在工作区根目录启动 Supervisor，它会直接继承环境变量，不会设置 `MIOT_PROFILE`。以下示例将管理页限制在本机 `https://localhost:8443/`。手机接口见[家庭模块](../README.md#家庭模块)。

PowerShell

```powershell
$env:LAODA_HTTPS_BIND = '127.0.0.1:8443'
node make.mjs hub-supervisor
```

macOS

```sh
LAODA_HTTPS_BIND=127.0.0.1:8443 node make.mjs hub-supervisor
```

前台运行，Ctrl+C 退出。每次启动 Supervisor 都会执行 Cargo 增量构建并部署中枢。手动 restart 和崩溃恢复只重启已部署的版本，不重新构建。在同一工作区的另一个终端执行以下命令。

```sh
node make.mjs hub-status   # 只显示 Supervisor PID，不代表中枢健康
node make.mjs hub-update   # 构建并切换版本
node make.mjs hub-restart  # 重启当前版本
node make.mjs hub-rollback # 与上一版本交换
```

Windows 使用本机命名管道，不新增 TCP 监听端口。启动时会在数据目录下生成 `supervisor/control.key`，正常退出时删除。请保护好该文件，两个终端应使用相同的 `LAODA_DATA_DIR`（默认 `~/.laoda`）。macOS 通过 `ps` 匹配当前用户、本工作区绝对脚本路径及 `serve-signals` 参数，更新、重启和回滚分别发送 SIGUSR2、SIGHUP 和 SIGURG。

中枢会继承 `LAODA_SUPERVISOR_PID`。每个工作区及数据目录只运行一份。控制命令发送成功不代表已部署。查看 Supervisor 前台输出的 `ready` 和子进程 PID，再检查管理页与目标版本。未完成时先查构建或启动错误，不要反复发送更新命令。忙时忽略新请求，不排队。旧版需先手动停止，再用 `node make.mjs hub-supervisor` 启动，旧版本目录和任务记录不会自动删除或导入。

共用工作区 `target/debug` 缓存，只复制中枢可执行文件到数据目录的 `supervisor/bin`。Windows 文件名为 `laoda-hub.exe`，macOS 为 `laoda-hub`。上一版本使用 `.prev` 后缀，切换期间暂用 `.next` 和 `.old`。构建会自动安装所需的前端依赖并内嵌新版界面，构建失败会保留当前版本。构建成功后才停止旧中枢。Windows 直接终止旧进程，macOS 发送 SIGTERM 后等待 8 秒再强制退出。新进程未按时写入本次启动对应的 `supervisor/ready` 标记时尝试恢复旧版。回滚只换二进制，不撤销数据迁移。Supervisor 异常退出后如有 `.old`，请确认进程已停止，人工检查并恢复所需版本后再启动。仅在可信工作区使用。

隔离测试使用模拟 Cargo 和模拟服务，执行 `node --test apps/laoda-hub/supervisor/supervisor.test.mjs`。
