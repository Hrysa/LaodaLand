# 中枢 Supervisor（可选，macOS / Node.js 22.16+）

从工作区根目录运行。先在原终端停止旧中枢，保留原来的环境变量。Supervisor 直接继承环境，不执行 run.sh，也不会自动设置 MIOT_PROFILE。仅本机使用示例：

```sh
LAODA_BIND=127.0.0.1:8787 LAODA_ADMIN_BIND=127.0.0.1:8790 node make.mjs hub-supervisor
```

前台运行，Ctrl-C 退出。没有当前版本时自动构建，否则直接启动已有版本。在同一工作区的另一个终端执行：

```sh
node make.mjs hub-status   # 只显示 Supervisor PID，不代表中枢健康
node make.mjs hub-update   # SIGUSR2：构建并切换版本
node make.mjs hub-restart  # SIGHUP：重启当前版本
node make.mjs hub-rollback # SIGURG：与上一版本交换
```

命令通过 ps 匹配当前用户、本工作区绝对脚本路径及 serve-signals 参数。中枢还会继承 LAODA_SUPERVISOR_PID。每个工作区及数据目录只运行一份。发送信号不代表执行成功，忙时忽略新请求，不排队；结果看前台日志。旧版需先手动停止，再用 node make.mjs hub-supervisor 启动，旧版本目录和任务记录不会自动删除或导入。

共用工作区 target/debug 缓存，只复制 laoda-hub 到 $LAODA_DATA_DIR/supervisor/bin（默认 ~/.laoda/supervisor/bin）。仅保留 laoda-hub、laoda-hub.prev，切换期间暂用 .next、.old 后缀。构建成功后才停止旧中枢，SIGTERM 后等待 8 秒再强制退出。新进程管理页 GET / 未通过检查时尝试恢复旧版。回滚只换二进制，不撤销数据迁移。Supervisor 异常退出后如有 .old，请确认进程已停止，人工检查并恢复所需版本后再启动。无需 Socket、Job 或状态文件，不恢复会话。仅在可信工作区使用。

隔离测试：`node --test apps/laoda-hub/supervisor/supervisor.test.mjs`，使用模拟 Cargo 和模拟服务。
