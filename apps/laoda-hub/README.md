# 牢大中枢

一个 Rust 进程承载 HTTPS 管理与网关、家庭服务、模型代理和 Harness。管理首页 `/` 与 `/app.html` 使用同一套[内嵌 Svelte 界面](frontend/README.md)，遵循 Universal Language v2.2（iOS 优先，Web 紧凑密度）。模块通过顶部导航栏切换，对话只保留一个可收起的会话侧栏。运行时不需要 Python 或 Node.js。模型代理使用文件形式的 Codex 登录；ChatGPT 凭据续期仍需要本机安装 Codex CLI。

## 目录与构建

```text
apps/laoda-hub/
├── bin/        # laoda-hub 主程序、模块装配、统一 UI 和家庭 HTTP API
├── frontend/   # Svelte 管理界面与浏览器测试
├── supervisor/ # 构建、部署与进程管理
├── proxy/      # laoda-hub-proxy：模型转发、主机认证、模型目录、流式处理
└── harness/    # laoda-hub-harness：对话、压缩、工具、进程、会话存储与单次 CLI
```

各 crate 由根目录 Cargo workspace 管理。[对话 Harness](harness/README.md) 负责模型对话和工具调用；`packages/laoda-harness` 负责家庭设备任务审批与执行。

构建时需要 Node.js 22.16+ 和 npm。Cargo 自动安装锁定的前端依赖并将 Svelte 构建产物嵌入二进制；前端源码变动后会重新构建。首次构建需访问 npm 仓库或已有依赖缓存，失败时会明确报错，不会静默回退到原版。运行已构建的二进制仍只需要 Rust 程序本身。

在仓库根目录任选一种启动方式。环境变量示例使用 POSIX shell；PowerShell 先执行如 `$env:LAODA_AGENT = 'demo'` 再运行命令。更新与回滚见 [Supervisor](supervisor/README.md)。

```sh
cargo run --locked -p laoda-hub
# 默认设置 MIOT_PROFILE=xiaomi_home，已指定非空值时沿用；不设置 LAODA_BIND：
node make.mjs hub
# 模拟家庭任务，不连接真实设备：
LAODA_AGENT=demo cargo run --locked -p laoda-hub
```

默认打开 `https://localhost/` 或 `https://<局域网 IP>/`，监听 `0.0.0.0:443`，可用 `LAODA_HTTPS_BIND` 覆盖。首次启动在 `data/tls/self-signed/localhost/` 生成自签名证书，浏览器不会自动信任；请先在本机核对证书。只有 admin 能管理中枢，本机同样需要登录。全新安装从 `~/.laoda/data/identity/initial-password` 读取随机密码，首次改密成功后中枢会删除此文件。不要共享该目录。

管理页与[家庭接口](#家庭模块)、[模型代理](#模型代理)分别监听。只在本机管理时可设置 `LAODA_HTTPS_BIND=127.0.0.1:8443`，改用 `https://localhost:8443/`。

## 模块设置

第一次启动 Proxy 和 Harness 均未启用。在“模块设置”配置并保存；已有活动回复或后台程序时，先停止再修改。应用配置失败会尝试恢复原配置，页面保留填写内容。启动时某个可选模块失败不会阻止管理页打开，可在页面修正配置。

所有中枢数据默认位于 `~/.laoda/`，可用绝对路径 `LAODA_DATA_DIR` 指定隔离目录。`config.json` 是中枢设置的唯一来源：外观、模型代理、Harness、网关（含 HTTPS、DNS-01 和 Expose）及各模式家庭默认模型。`LAODA_HTTPS_BIND` 等进程启动参数不回写配置。Codex 自己的登录文件仍由 Codex 管理。

```text
~/.laoda/
├── config.json                 # 中枢设置及密钥（私有）
├── agents.json                 # 可选：终端身份与工作区登记（私有）
├── data/
│   ├── identity/               # accounts.db、首次登录密码
│   ├── home/<模式>/             # runs.sqlite、手机配对二维码
│   ├── home/xiaomi/             # 米家登录会话
│   ├── tls/                     # 本机 HTTPS、ACME、家庭接口 TLS 身份
│   └── harness/                 # 对话索引、历史与执行记录
├── files/                       # 用户文件和默认工具工作目录
├── logs/                        # 诊断日志
└── supervisor/                  # 更新程序和运行状态
```

新版只读新格式和新路径，不自动迁移。如果接管旧部署，先停机备份，在中枢外一次性整理数据，再启动新版；不要把新旧二进制轮换用于不同的存储布局。

### 备份与恢复

- 备份 `config.json`、`agents.json`（如有）、`data/` 和 `files/`，不备份运行日志和 Supervisor 产物。配置、账号库、证书私钥和备份都属于敏感数据；备份目录应仅自己可访问。
- 停机后可复制完整目录。需单独备份运行中的 SQLite 库时，用本机 `sqlite3` 的 `.backup`，不要只复制主文件。账号库和每个家庭模式的库分别创建快照，并用 `PRAGMA integrity_check;` 验证每份快照返回 `ok` 后才纳入备份轮换。
- 恢复时先停中枢及 Supervisor，把故障库和对应 `-wal`、`-shm` 或 `-journal` 一起另存。对选定的快照再次运行 `sqlite3 <快照> 'PRAGMA integrity_check;'`，将副本放回对应新路径，权限设为 `0600`。账号库恢复后用 `sqlite3 <账号库> 'DELETE FROM logins;'` 注销历史会话，重新核对停用账号和密码变更。家庭库恢复后，未确认完成的设备操作不会自动重发。
- 配置损坏时不会自动覆盖；账号库打不开时不开放 HTTPS 入口，家庭任务库打不开时仅停用家庭任务入口。按日志定位，选择快照显式恢复，不自动重建或回滚数据。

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

中枢对话统一使用 Hub 模型代理。启用对话服务前需启用模型代理；默认模型和每条消息的请求上限仍可在设置中调整。

对话侧栏选择范围后，新建对话沿用所选范围。Chat 和 Harness 只显示各自未绑定工作区的会话。工作区会话只在所属工作区显示。Chat 不注册本机工具。旧会话默认是未关联工作区的 Harness。在「Harness」中新建对话时不绑定工作区，相对文件路径和 Shell 初始目录为 `~/.laoda/files/`。

点击工作区旁的「＋」打开「浏览目录」，在中枢所在电脑上从服务账号的主目录开始选择，也可直接填写服务器上的绝对路径。选用目录后点「保存」，名称可留空。选中工作区后，新会话绑定该目录，历史和工具执行记录仍按会话分开。通过「···」改名、重新关联目录或移除；有运行任务时须先停止。目录失效时不回退到默认目录。移除不会删除项目文件和历史；可点击工作区「＋」，选择已移除的工作区并保存以恢复。工作区信息位于会话日志目录内的 `workspaces.json`，备份时请一并保留。

目录选择器调用管理接口 `POST /api/explorer`，请求体为 `{"path":null}`（主目录）或 `{"path":"服务器绝对路径"}`。返回当前规范路径 `path`、上一级 `parent`（到根目录时为 `null`）及按名称排序的直接子目录 `directories`（每项含 `name`、`path`）。浏览仅限已登录管理员的同源请求，不创建目录，也不返回文件或文件内容。符号链接不作为列表项展示；可以输入有效的目录路径直接打开。

Harness 始终提供文件、Shell 和后台进程工具；普通 Chat 不提供。工作区名称和路径会传给模型，还会附带根目录下不超过 64 KiB 的 UTF-8 `AGENTS.md`。工作区不是沙箱：支持绝对路径，Shell 以当前用户权限执行，没有审批和自动撤销。后台进程与对话生成分别停止。

开启工具的 Harness（含工作区和 CLI）向 Responses 服务声明 `web_search`，由模型按需搜索。回答补充未列出的 HTTP(S) 引用。若服务明确拒绝此工具，本轮会尝试移除搜索后重试。`view_image` 可将本地 PNG、JPEG、WebP 图片发送给支持视觉的模型（单张至多 8 MiB，每批最多 4 张），发送前在内存中尝试无损 WebP 压缩，仅当逐像素比对一致且体积更小时采用；动画、带 ICC 或 Exif 的图片、超过 1200 万像素等情况保留原图，不修改磁盘文件。图片仅用于紧接的模型请求，不写入会话历史。请仅使用可信模型服务和设备访问管理页。普通 Chat 和 `--no-tools` 不启用以上功能。

统一“对话”页保留 Harness 的多轮会话、模型切换、推理深度、Fast 选项、流式文本、手动/自动压缩、历史分页、执行记录、后台进程日志和停止能力。会话明文保存在 `~/.laoda/data/harness/`，所有 provider 共用同一个对话库，切换 provider 或启动目录不会切换历史；停止服务后备份索引及同级日志目录。服务重启后可能续跑未完成的对话，已执行的工具操作不会自动撤销。

单次 CLI 仍可用，复用同一后端，不提供另一套 Web UI：

```sh
cargo run --locked -p laoda-hub-harness --bin harness -- --config /path/to/models.json --no-tools "你好"
```

### 终端工作区 Agent

当前 Web 对话页顶部的「工作区设备」下拉框只筛选侧栏工作区；全局 Chat 和全局 Harness 始终连接中枢。远程工作区会话固定绑定到创建时的设备与工作区 ID，切换视图不迁移任务。Agent 主动通过 HTTPS 连接 Hub，不监听本地端口、不持有上游模型密钥，也不保存全局历史。中枢派发整轮任务，Agent 在本机循环调用中枢模型端点、运行本地工具并回传进度；中枢负责保存会话。

1. 在中枢启用模型代理与 Harness。为目标平台构建终端二进制（Windows 文件名为 `workspace-agent.exe`）：

   ```sh
   cargo build --locked --release -p laoda-hub-harness --bin workspace-agent
   ```

2. 在终端运行（无需进入项目目录）：

   ```sh
   workspace-agent init https://hub.example.com
   ```

   地址必须是终端可达、证书名称匹配的 HTTPS 源。若是私有 CA 或自签证书，从可信渠道取得**公开证书** PEM，追加 `--ca /path/to/hub-cert.pem`，不要复制证书私钥。

3. 在 5 分钟内，由管理员打开中枢「模块设置 → 工作区设备」，输入终端显示的配对码。中枢批准后，终端自动领取独立设备凭证、写入私有 `~/.laoda/workspace-agent.json`（如果设置 `LAODA_DATA_DIR`，以该目录为准）。配置不得位于授权工作区内，且 `init` 不覆盖已有配置。
4. 运行 `workspace-agent` 接入中枢。配对不会创建工作区，也不会共享运行 `init` 时的目录。在中枢对话页顶部选择在线终端，点击侧栏工作区旁的「＋」→「浏览目录」，选定终端目录后保存。中枢保存工作区记录，Agent 只读取目录并验证路径，不在本机建立目录或保存工作区。离线终端不能浏览或新建，不会回退到中枢目录。

设备下拉框和设置列表显示 Agent 上报的系统主机名；同名设备会附上设备 ID 的末尾几位以便区分。已配对的终端升级 Agent 并重连后会更新显示名称，无需重新配对，现有工作区和会话的绑定不变。

Agent 默认从运行账号的主目录浏览。可以在终端配置中填写 `"browse_root": "/path/to/projects"` 缩小或指定浏览范围，然后重启 Agent。浏览只列子目录，不列文件、隐藏目录或符号链接；目录必须处于浏览范围内，不能包含 Agent 凭证或数据目录。列表最多返回 128 个子目录，知道路径时也可以在工作区表单直接输入。

升级旧版时，中枢与终端都要更新：备份旧配置，删除终端配置的 `workspaces`、`pending_workspace` 和中枢 `agents.json` 各设备条目的 `workspaces`、`workspace_keys`，保留现有凭证。旧入口登记的工作区不自动迁移；在中枢重新添加目录。旧会话记录仍保留，不会改派到中枢。

中枢将设备登记保存在数据目录的私有 `agents.json`。管理员可在「模块设置 → 工作区设备」查看在线/离线设备，选择「删除」并确认后立即撤销设备凭证，无须重启中枢。撤销不删除终端文件或已有会话，也不能保证停止终端上已经开始的本地操作。设备如需重新接入，先移除终端旧配置，再运行 `workspace-agent init` 重新配对。

首版每个设备同时运行一轮任务。默认仅提供工作区内 UTF-8 文本读取；在终端配置的 `writable_roots` 数组显式列出允许写入和执行 Shell 的工作区绝对路径后，对应目录才开启现有文件工具和前台 Shell。**这不是沙箱**：开启后模型调用的工具拥有 Agent 服务账号的权限，请只在可信终端和目录使用，并用专用低权限账号运行；工作区只是起始目录，不是权限隔离。远程后台进程管理和手动压缩暂不开放。关闭浏览器不停止任务；终端断联或 Hub 重启时不会把未确认任务重发或改在本机执行，历史保留，已经执行的操作不会撤销。

## 家庭模块

家庭页可管理米家授权、同步设备、查询和确认任务。手机使用独立接口，与管理页登录和通用 Harness 工具权限无关。未设置 `LAODA_BIND` 且未开启执行模式时，**不启动手机接口**。

以下命令任选其一，不要与已运行的中枢共用端口或数据目录：

```sh
# 本机联调：另一个终端可用 curl http://127.0.0.1:8787/health
LAODA_BIND=127.0.0.1:8787 cargo run --locked -p laoda-hub
# 真机演示：HTTPS 配对，使用模拟灯
LAODA_AGENT=demo node make.mjs hub
# 接入米家：HTTPS 配对，使用本地规则
LAODA_AGENT=local node make.mjs hub
```

开启执行模式时 `LAODA_BIND` 默认 `0.0.0.0:8787`，可改为指定网卡地址。只使用可信网络，不要直接暴露家庭接口。`run.sh` 与 `node make.mjs hub` 不同：前者默认设置 `LAODA_BIND=0.0.0.0:8787`，未启用执行模式时会开放无认证 HTTP。

| LAODA_AGENT | 行为 |
| --- | --- |
| off / 未设置 | 仅显式设置 `LAODA_BIND` 时提供无认证 HTTP 家庭接口和指令回执；不执行 Agent 任务 |
| demo | 内存模拟灯，可验证确认与取消 |
| local | 本地规则解析，接入米家设备；需启用 MIOT_PROFILE |
| responses | 使用 LAODA_MODEL、LAODA_MODEL_URL、LAODA_MODEL_KEY_FILE 配置的模型；可独立对话或配合米家 |

家庭 Responses 可连接已启用的 Hub Proxy。可选 `LAODA_MODEL_CATALOG` 提供家庭模型列表。

米家使用 `MIOT_PROFILE=disabled|xiaomi_home|custom`。`xiaomi_home` 沿用原集成公开应用元数据，具体许可见 [上游说明](../../packages/laoda-miot/UPSTREAM-LICENSE.md)。`MIOT_REGION` 默认 cn，可用 `MIOT_HOME_IDS` 限制家庭；米家会话保存在 `~/.laoda/data/home/xiaomi/session.json`。完整参数见 [.env.example](.env.example)，服务不自动读取此文件。

家庭执行使用独立 SQLite 保存任务和配对状态，统一位于 `~/.laoda/data/home/<模式>/`。手机通过生成的 `pair.svg` 配对；任务写入仍需确认并读回核验。家庭接口契约见 [OpenAPI](../../packages/contracts/openapi.yaml)。

## 验证

见[自动测试、浏览器检查与隔离联调](VERIFICATION.md)。

## 应用设计资料

[中枢 Web 应用预览与页面验证资料](docs/design/README.md)按应用独立维护，通用设计语言不规定本应用的导航和业务布局。

## 中枢诊断日志

中枢启动时写入一条启动标记，之后将中枢、Proxy、Harness 的 `WARN` 和 `ERROR` 追加至数据目录下的 `logs/hub.jsonl`，不受控制台 `RUST_LOG` 过滤影响。网关的 Expose 与证书生命周期也记录 `INFO` 进度、成功和 `WARN` 失败事件。每行记录 Unix 毫秒时间 `time_ms`、级别、模块和简要原因；视事件附带 HTTP 状态码或会话编号。不要在日志消息中插入用户输入、上游原文、URL、密钥或原始异常。文件达到 5 MiB 后轮换，仅保留上一份 `hub.previous.jsonl`。

Windows 实时查看：`Get-Content "$HOME\.laoda\logs\hub.jsonl" -Tail 30 -Wait`。如设置了 `LAODA_DATA_DIR`，以该目录为准。

## HTTPS 入口与可选应用映射

Gateway Client 已移除。旧隧道不会自动迁移；请把仍需访问的 HTTP 服务添加到反向代理规则。不要与独立 Server 共用运行中的账号库、ACME 目录或监听端口。

1. 用 admin 登录中枢，进入「模块设置 → 网关」。更改映射、证书和监听设置后重启中枢生效。
2. 可勾选 Cloudflare DNS-01，填写邮箱、Zone ID 与 DNS 编辑 Token 并确认服务条款。未勾选则使用 `data/tls/cert.pem` 和 `data/tls/key.pem`，二者都不存在时自动生成自签名证书。内置模式不自动改公网 A/AAAA 记录。DNS-01 签发和续期在后台执行，不阻塞中枢启动。等待签发时可通过 `localhost`、本机 `.local` 名称或局域网 IP 使用自签名证书登录；业务域名只使用有效的已缓存证书或新签发证书。
3. 填业务后缀、HTTPS 监听地址和反向代理规则，每行一条，如 `nas=192.168.1.20:8080`。网关登录后的用户可通过 `https://nas.<后缀>/` 访问该 HTTP 服务。选填 [Expose](../laoda-gateway/README.md) 地址和 `~/.laoda/expose/pairing` 文件中的配对密钥（已包含指纹）。密钥与 DNS Token 明文存放在私有 `config.json`，仅登录管理员可通过网关设置接口读取，表单会明文回填。这些响应禁止缓存。公网通配解析指向 Expose，家庭 DNS 指向 Hub，HTTPS 端口保持一致。无需为应用安装客户端或开放 UDP 端口。
4. 使用 `https://<中枢子域名>.<后缀>[:端口]/`，默认前缀 `hub`。停用应用映射后重启恢复默认本地 HTTPS 登录入口，不开放 HTTP。

「设置 → 网关」实时显示当前 Expose 连接状态与 DNS-01 证书进度，保存待重启的配置不会覆盖当前运行状态。连接、签发和续期的进度及失败原因记录在 `<数据目录>/logs/hub.jsonl`，不会记录配对密钥或 DNS Token。
