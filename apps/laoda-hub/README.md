# 牢大中枢

一个 Rust 进程承载家庭服务、模型代理和新版 Harness。管理首页 `/` 使用 `frontend/` 的 Svelte 构建界面，原版 `bin/ui/` 保留在 `/legacy.html` 作为回退入口；均遵循 Universal Language v2.2（iOS 优先，Web 紧凑密度）。模块通过顶部下拉菜单切换，对话只保留一个可收起的会话侧栏。运行时不需要 Python 或 Node.js。模型代理使用文件形式的 Codex 登录；ChatGPT 凭据续期仍需要本机安装 Codex CLI。

## 目录与构建

```text
apps/laoda-hub/
├── bin/        # laoda-hub 主程序、模块装配、统一 UI 和家庭 HTTP API
├── proxy/      # laoda-hub-proxy：模型转发、主机认证、模型目录、流式处理
└── harness/    # laoda-hub-harness：新版对话、压缩、工具、进程、会话存储与单次 CLI
```

所有 crate 由合集根目录的 Cargo workspace 和 Cargo.lock 管理。已移除被手动删除的旧 `hub-harness` 依赖及其 Codex Rust Git 依赖。本次不兼容旧版 Codex 账号页面、手机账号授权接口和原 Python/Node 启动方式。`packages/laoda-harness` 继续用于家庭设备任务的审批与执行，与新版通用对话模块用途不同。

构建时需要 Node.js 22.16+ 和 npm。Cargo 自动安装锁定的前端依赖并将 Svelte 构建产物嵌入二进制；前端源码变动后会重新构建。首次构建需访问 npm 仓库或已有依赖缓存，失败时会明确报错，不会静默回退到原版。运行已构建的二进制仍只需要 Rust 程序本身。

在合集根目录运行：

```sh
cargo run --locked -p laoda-hub
# 同时启用米家配置和局域网家庭接口：
node make.mjs hub
# 模拟家庭任务，不连接真实设备：
LAODA_AGENT=demo cargo run --locked -p laoda-hub
```

打开 http://127.0.0.1:8790/。管理页始终启动，与家庭任务模式无关，默认监听 `0.0.0.0:8790`，局域网设备可通过 `http://<中枢局域网 IP>:8790/` 访问。`LAODA_ADMIN_BIND` 可指定完整监听地址；未指定时使用 `0.0.0.0` 和 `LAODA_ADMIN_PORT`（默认 8790）。家庭接口由 `LAODA_BIND` 控制，默认 `0.0.0.0:8787`；启用家庭执行时使用 HTTPS 和手机扫码配对。管理页不通过家庭配对端口提供。管理页尚无独立账号认证，启用的文件与 Shell 功能可由访问管理页的设备使用，适用于可信局域网。Host 允许 IP 地址和 localhost，写请求要求同源；不支持任意自定义域名访问。

## 模块设置

第一次启动 Proxy 和 Harness 均未启用。在“模块设置”配置并保存；已有活动回复或后台程序时，先停止再修改。应用配置失败会尝试恢复原配置，页面保留填写内容。启动时某个可选模块失败不会阻止管理页打开，可在页面修正配置。

所有应用数据默认统一保存在当前用户的 `~/.laoda/`，与启动目录无关。设置文件为 `settings.json`，模型配置为 `models.json`。代理客户端密钥首次启动随机生成，与主机登录凭据分开存储。Unix 下目录权限为 0700，设置文件为 0600。不要共享该文件。

目录结构：

```text
~/.laoda/
├── settings.json           # 模块配置、代理客户端密钥、主题偏好
├── models.json             # 自定义 Responses 提供商与模型
├── harness/                # 单一对话索引、JSONL 历史和执行记录
├── files/                  # 文件工具的相对路径基准与 Shell 初始目录
├── agent/                  # 家庭任务、配对凭据和证书
├── xiaomi/                 # 米家会话及身份文件
├── gateway/                # Gateway 默认账号数据库和 ACME 资料
└── legacy/                 # 迁移前数据与资料备份
```

主题偏好也保存到服务端设置文件，不再保存在浏览器。`LAODA_HUB_DIR`、`LAODA_AGENT_DIR` 和 `MIOT_SESSION_PATH` 不再控制存储位置。需要隔离自动化测试时，可以用绝对路径的 `LAODA_DATA_DIR` 统一覆盖全部应用数据；正常使用无需设置。原始 Codex 登录和配置仍从设置中的 Codex 目录读取，由 Codex 自己管理。

从旧版迁移时先停止中枢，再执行以下命令。目标目录已存在时会停止，避免覆盖数据；旧数据有活动会话锁时也会停止。导入先在临时目录完成，再原子发布；多个工作区/provider 的对话合并到同一个索引，旧数据随后归档到 `legacy`。

```sh
cargo run --locked -p laoda-hub -- --migrate-from /absolute/path/to/apps/laoda-hub/.data
```

### 模型代理

1. Codex 配置目录默认留空，运行时使用当前用户的 `~/.codex`（Windows 为 `%USERPROFILE%\.codex`）。使用其他目录时请填写完整路径。可按需设置 profile、Codex 程序和监听地址。默认监听 `127.0.0.1:8789`，避开家庭服务端口。
2. 在主机先登录 Codex。只有系统钥匙串登录时，执行 `codex -c 'cli_auth_credentials_store="file"' login`，将登录交给 Codex 完成。
3. 勾选“启用模型代理”，保存并应用。代理读取主机的 `config.toml`，支持文件 profile、profiles 表、自定义 Responses 提供商、env_key、静态 Bearer、凭据命令、自定义请求头及查询参数。认证文件每次请求重新读取；ChatGPT 登录过期或首次 401 时，由 Codex app-server 负责续期和持久化。不会自行实现第二套 OAuth 续期。
4. “模型代理”页读取模型目录，支持 Codex CLI、ChatGPT Desktop、Pi、OpenCode 和 cURL 的配置预览、复制与下载。跨设备时把配置中的 API 地址改为客户端可达的地址。修改这个地址仅影响生成的配置。

| 接口 | 用途 |
| --- | --- |
| GET /healthz | 代理进程状态 |
| GET /v1/models | 上游模型列表 |
| GET /v1/codex-models | 主机原生 Codex 模型目录，剥离账号外层字段 |
| POST /v1/responses | Responses 请求与流式回复 |
| POST /v1/responses/compact | 上游压缩请求 |

除健康检查外均需 `Authorization: Bearer <代理客户端密钥>`。客户端自己的认证、Cookie 和账号请求头不会传给主机上游，主机账号凭据不会发给客户端。禁止重定向携带认证，支持自定义 CA 和系统代理环境变量。SSE 中断会输出明确的 `response.failed`，不会把截断回复作为成功。支持 gzip/deflate；不支持 WebSocket。

代理只处理模型请求。文件、Shell、审批和 MCP 工具留在请求客户端执行。绑定局域网地址后，HTTP 本身不加密，请配合可信网络、SSH 或 HTTPS 隧道。laoda-gateway 在 `apps/laoda-gateway` 独立构建，本次不自动建立隧道。

### Harness 对话

模型来源可以选择已启用的 Hub Proxy，也可以选择已有 `models.json` 文件与 provider。模型配置格式沿用新版 Harness：

```json
{"providers":{"example":{"baseUrl":"https://api.openai.com/v1","api":"openai-responses","apiKey":"YOUR_KEY","models":[{"id":"YOUR_MODEL","input":["text"]}]}}}
```

对话侧栏选择范围后，新建对话沿用所选范围。Chat 和 Harness 只显示各自未绑定工作区的会话。工作区会话只在所属工作区显示。Chat 不注册本机工具。旧会话默认是未关联工作区的 Harness。在「Harness」中新建对话时不绑定工作区，相对文件路径和 Shell 初始目录为 `~/.laoda/files/`。

点击工作区旁的「＋」填写中枢所在电脑上的已有目录绝对路径，名称可留空。选中工作区后，新会话绑定该目录，历史和工具执行记录仍按会话分开。通过「···」改名、重新关联目录或移除；有运行任务时须先停止。目录失效时不回退到默认目录。移除不会删除项目文件和历史；可点击工作区「＋」，选择已移除的工作区并保存以恢复。工作区信息位于会话日志目录内的 `workspaces.json`，备份时请一并保留。

工具默认关闭；开启后仅 Harness 使用文件、Shell 和后台进程工具。工作区名称和路径会传给模型，开启文件工具时还会附带根目录下不超过 64 KiB 的 UTF-8 `AGENTS.md`。工作区不是沙箱：支持绝对路径，Shell 以当前用户权限执行，没有审批和自动撤销。后台进程与对话生成分别停止。

统一“对话”页保留新版 Harness 的多轮会话、模型切换、推理深度、Fast 选项、流式文本、手动/自动压缩、历史分页、执行记录、后台进程日志和停止能力。会话明文保存在 `~/.laoda/harness/`，所有 provider 共用同一个对话库，切换 provider 或启动目录不会切换历史；停止服务后备份索引及同级日志目录。服务重启后可能续跑未完成的对话，已执行的工具操作不会自动撤销。

单次 CLI 仍可用，复用同一后端，不提供另一套 Web UI：

```sh
cargo run --locked -p laoda-hub-harness --bin harness -- --config /path/to/models.json --no-tools "你好"
```

## 家庭模块

家庭页提供米家授权入口、同步和设备列表，以及家庭任务的查询、确认和停止。手机继续通过家庭服务端口连接；家庭模块不会获得通用 Harness 的 Shell 权限。

| LAODA_AGENT | 行为 |
| --- | --- |
| off / 未设置 | 家庭接口、指令回执；不执行任务 |
| demo | 内存模拟灯，可验证确认与取消 |
| local | 本地规则解析，接入米家设备；需启用 MIOT_PROFILE |
| responses | 使用 LAODA_MODEL、LAODA_MODEL_URL、LAODA_MODEL_KEY_FILE 配置的模型；可独立对话或配合米家 |

`codex` 模式随旧 Harness 移除；通用 Codex 对话使用 Proxy + 新版 Harness。家庭 Responses 模式也可显式连接已启用的 Hub Proxy。可选 `LAODA_MODEL_CATALOG` 提供家庭模型列表。

米家使用 `MIOT_PROFILE=disabled|xiaomi_home|custom`。`xiaomi_home` 沿用原集成公开应用元数据，具体许可见 [上游说明](../../packages/laoda-miot/UPSTREAM-LICENSE.md)。`MIOT_REGION` 默认 cn，可用 `MIOT_HOME_IDS` 限制家庭；米家会话保存在 `~/.laoda/xiaomi/session.json`。完整参数见 [.env.example](.env.example)，服务不自动读取此文件。

家庭执行使用独立 SQLite 保存任务和配对状态，统一位于 `~/.laoda/agent/<模式>/`。手机通过生成的 `pair.svg` 配对；任务写入仍需确认并读回核验。家庭接口契约见 [OpenAPI](../../packages/contracts/openapi.yaml)。

## 验证

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
node --test apps/laoda-hub/bin/tests/configuration.test.mjs
```

测试使用本机随机端口和模拟上游，不需要真实模型密钥、米家账号或公网网关部署。旧版项目内数据和原代码资料迁移后归档到 `~/.laoda/legacy/`，不作为现行源码或运行依赖。

## 应用设计资料

[中枢 Web 应用预览与页面验证资料](docs/design/README.md)按应用独立维护，通用设计语言不规定本应用的导航和业务布局。

## 中枢诊断日志

中枢启动时写入一条启动标记，之后将中枢、Proxy、Harness 的 `WARN` 和 `ERROR` 追加至数据目录下的 `logs/hub.jsonl`，不受控制台 `RUST_LOG` 过滤影响。每行记录 Unix 毫秒时间 `time_ms`、级别、模块和简要原因；视事件附带 HTTP 状态码或会话编号。不要在日志消息中插入用户输入、上游原文、URL、密钥或原始异常。文件达到 5 MiB 后轮换，仅保留上一份 `hub.previous.jsonl`。

Windows 实时查看：`Get-Content "$HOME\.laoda\logs\hub.jsonl" -Tail 30 -Wait`。如设置了 `LAODA_DATA_DIR`，以该目录为准。
