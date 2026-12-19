# 牢大快跑应用合集

多个牢大应用的统一项目根目录。现有 Android TV 项目已完整移入「牢大电视」子目录；iPhone 前端「牢大快跑」已提供小米电视直连遥控，家庭中枢「牢大中枢」已接入米家云端协议和可选的 Agent 执行器。

```text
牢大快跑应用合集/                  # 项目根目录 BLBL_MOJO
├── apps/
│   ├── laoda-tv/            # 牢大电视：原 Android TV 项目
│   │   ├── app/                 # 既有应用源码
│   │   ├── old/                 # 既有 Android 项目历史归档
│   │   ├── .signing/            # 原签名材料，仅本地保留
│   │   └── …                    # 原脚本、Gradle、文档和 APK 均保留
│   ├── laoda-kuaipao-ios/        # 牢大快跑：iPhone App
│   │   ├── LaodaKuaipao.xcodeproj/
│   │   ├── Sources/             # SwiftUI 页面与状态
│   │   ├── Resources/
│   │   └── Core/                # 可单独测试的 Swift 网络模块
│   ├── laoda-hub/                # 牢大中枢：bin 统一 UI，proxy / harness 功能模块
│   └── laoda-gateway/            # 独立反向隧道：client / server / protocol
├── packages/laoda-harness/      # 家庭设备任务审批与执行核心
├── packages/contracts/          # HTTP API 契约
├── packages/laoda-miot/         # 独立 Rust 米家云端客户端
├── Cargo.toml                   # Rust workspace
├── Cargo.lock                   # 固定服务依赖解析结果
├── make.mjs                     # 跨平台开发命令
└── Makefile                     # 兼容旧的 make 命令
```

## 技术选择

| 项目 | 技术 | 用途 |
| --- | --- | --- |
| 牢大电视 | 保留既有 Kotlin / Android Views / Media3 | Android TV 桌面与影音 |
| 牢大快跑 | Swift 6、SwiftUI、Observation、URLSession、async/await | iOS 18+ 原生 iPhone 客户端 |
| 牢大中枢 | Rust 2024、Axum 0.8、Tokio 1、Reqwest 0.13、Rustls、Serde、Tracing | 异步 HTTP 服务、米家云端协议与家庭设备适配 |

iPhone 端使用 Apple 原生框架，不引入额外 UI 或网络封装依赖。中枢采用异步网络栈，按需启用库功能，Release 开启 thin LTO；具体性能需在接入真实设备后测量。依赖版本由 `Cargo.lock` 固定。

技术依据：[Apple URLSession](https://developer.apple.com/documentation/foundation/urlsession)、[Swift 并发](https://developer.apple.com/videos/play/wwdc2025/268/)、[Axum](https://docs.rs/axum/0.8.9/axum/)、[Tokio](https://docs.rs/tokio/latest/tokio/)。

## 跨平台开发命令

在项目根目录用 Node.js 22.16+ 运行，任务脚本无需额外 npm 依赖、GNU Make、Bash 或 Python。构建 Hub（包括 Rust 测试）时会自动使用 npm 安装前端依赖并构建界面。原有 `make <任务>` 命令保留为兼容入口。可以按顺序指定多个任务，任一失败即停止。

```powershell
node make.mjs --help
node make.mjs hub                      # 默认任务，启用米家兼容配置
node make.mjs hub-release gateway-release
node make.mjs test                     # Windows 运行 Rust 测试，其他平台还会运行两组 Swift 测试
node make.mjs --dry-run tv-test        # 只打印命令
```

Rust 任务需要 Cargo。`rust-test` 单独运行工作区测试。两组 iOS 测试可在 macOS 使用 `node make.mjs ios-core-test ios-state-test` 运行。`tv-test` 需要 JDK、Android SDK 和[原有签名文件](apps/laoda-tv/README.md)，会打包、运行单元测试和 Lint，不安装到电视。中枢的更新与回滚见 [Supervisor 说明](apps/laoda-hub/supervisor/README.md)。

PowerShell 中可先设置 `$env:LAODA_AGENT = 'demo'` 再运行 `node make.mjs hub`。下文行首的 `NAME=value` 是 macOS / Linux 写法。

## 启动家庭中枢

在合集根目录执行。项目使用 `rust-toolchain.toml` 固定 Rust 1.99.1。

```sh
cargo run --locked -p laoda-hub
```

打开 [统一管理页](http://127.0.0.1:8790/)，在“模块设置”启用 Rust 模型代理与新版 Harness，再使用“对话”“模型代理”和“家庭”页面。新版 UI 位于 `apps/laoda-hub/frontend/`，由 Cargo 自动构建并内嵌到二进制；原版位于 `apps/laoda-hub/bin/ui/`，可通过 `/legacy.html` 访问，所有配置、对话和运行数据统一保存在 `~/.laoda/`，运行不依赖 Python 或 Node.js；Codex 文件登录续期需要本机 Codex CLI。详见[中枢运行说明](apps/laoda-hub/README.md)。Gateway 已迁入 `apps/laoda-gateway` 并接入根 workspace，保持独立部署。

若只需兼容旧版送达回执，可运行以下命令。

```sh
cargo run -p laoda-hub
curl http://127.0.0.1:8787/health
```

默认监听 `0.0.0.0:8787`，管理页默认监听 `0.0.0.0:8790`。iPhone 真机联调时，在可信局域网内显式监听所有网卡：

```sh
LAODA_BIND=0.0.0.0:8787 cargo run -p laoda-hub
```

旧版兼容模式使用无认证 HTTP，仅供可信网络使用。启用 Agent 执行模式后使用 HTTPS 和扫码配对。中枢不应直接公开到互联网。米家会话可保存在本机文件中。配置模板见 [apps/laoda-hub/.env.example](apps/laoda-hub/.env.example)，环境变量需要由 shell 注入。

## 打开 iPhone App

用 Xcode 16+（含 iOS 18+ SDK）打开 [LaodaKuaipao.xcodeproj](apps/laoda-kuaipao-ios/LaodaKuaipao.xcodeproj)，选择 `LaodaKuaipao` Scheme 和 iPhone 模拟器运行。真机运行需在 Signing & Capabilities 选择自己的开发团队。

- **家庭**：米家登录、家庭选择、房间与设备列表，按设备类型整合状态、常用控制和快捷动作；其余属性保留在“更多设置”。
- **遥控器**：小米电视方向、确定、返回、主页、菜单、音量滑动条及电源键，同一 Wi-Fi 下直接连接电视，无需启动家庭中枢。
- **Agent**：按住语音按钮录音，松开后在手机识别并自动提交文字，移出按钮取消；支持手动输入、查询设备、确认灯光操作和查看结果。
- **设置**：通过 Bonjour 发现或手动保存中枢的局域网 IP / `.local` 地址，并允许本地网络访问。

直接运行中枢默认不启用米家配置；`node make.mjs hub` 启用米家兼容配置及局域网监听。App 登录后可同步家庭/设备、查询 MIoT 能力、读写属性和调用动作；保留原集成公开的 OAuth 配置，无需普通用户申请另一套 Client ID。2026-12-08 已确认真实登录、2 个家庭和 10 台设备同步及实机属性显示，真实写入和动作执行尚未核验。MQTT 推送、本地网关和多账号尚未实现。登录回调与上游许可说明见 [中枢 README](apps/laoda-hub/README.md)。默认只回执，使用 `LAODA_AGENT=demo node make.mjs hub` 体验模拟灯，或 `LAODA_AGENT=local node make.mjs hub` 启用米家执行。在「设置 → 扫码配对中枢」扫描启动日志所示的二维码。小米电视遥控继续使用独立直连接口。API 见 [OpenAPI 契约](packages/contracts/openapi.yaml)。

小米电视现在使用 9093 TCP 助手协议直接设置音量，普通按键使用 6091 MiLink 长连接。竖向弹出滑条只保留最新目标，不再逐级排队按键。待机网络唤醒尚未实现。协议限制见 [iPhone 项目说明](apps/laoda-kuaipao-ios/README.md)。

## 继续开发牢大电视

```sh
node make.mjs tv-test
```

签名、应用包名、源码、APK、历史归档与原有设备脚本均保留；详细说明见 [牢大电视 README](apps/laoda-tv/README.md)。米家客户端开发不涉及电视应用安装或自动遥控交互。

## 验证

```sh
node --test make.test.mjs apps/laoda-hub/supervisor/supervisor.test.mjs
node make.mjs rust-test
cargo clippy --workspace --all-targets --locked -- -D warnings
swift test --package-path apps/laoda-kuaipao-ios/Core
swift test --package-path apps/laoda-kuaipao-ios
# 启动中枢后，让 Swift 客户端直接验证真实服务：
LAODA_TEST_URL=http://127.0.0.1:8787 swift test --package-path apps/laoda-kuaipao-ios/Core
```

完整 iPhone UI 构建需要 Xcode；Swift 网络模块可使用 macOS Command Line Tools 单独测试。

Rust 米家阶段验证：18 项协议测试、9 项中枢接口测试、构建、格式检查和 Clippy 均通过；默认配置和原集成兼容配置均完成实际进程启动验证，未登录真实米家账号或控制真实设备。此前的桌面 Release 构建及 62 项单元测试通过，Lint 为 0 错误 / 35 项警告；Swift 网络模块已完成真实 HTTP 联调，完整 iPhone arm64 构建和安装记录见 [iPhone 项目说明](apps/laoda-kuaipao-ios/README.md#usb-真机安装)。

