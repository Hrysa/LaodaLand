# Laoda Gateway

在自己的服务器上运行反向隧道。客户端主动建立 QUIC 连接，本地机器无需开放入站端口。每个隧道对应一个固定的本地目标。网关在每次注册时分配公网地址。

| 类型 | 访问者连接 | 客户端连接的本地服务 |
| --- | --- | --- |
| HTTP | `https://<指定或随机子域名>.tunnel.example.com`，共享 TCP 443 | 明文 HTTP/1.1，支持流式请求和响应、SSE、WebSocket 升级 |
| TCP | `gateway.tunnel.example.com:<随机端口>` | 原始双向 TCP，支持服务端先发数据和半关闭 |

**访问范围**　`LAODA_GATEWAY_TOKEN` 用于创建隧道。HTTP 默认公开，增加 `--auth` 后访客必须使用网关账号登录。原始 TCP 保持公开，由应用自行处理认证和加密。网关只控制访问，不隔离同一个后端中的用户数据或权限。请勿公开带本机工具或敏感数据的服务。

## 构建

已迁入 `apps/laoda-gateway`，client/server/protocol 三个 crate 直接加入合集根 Rust workspace，共用根 Cargo.lock。仅迁移构建接入，业务功能、独立 Dashboard 和部署方式保持不变。以下构建命令在合集根目录运行，Linux 服务端应在 Linux 构建。

```sh
cargo build --release --locked -p laoda-gateway-server -p laoda-gateway-client
cargo test --locked -p laoda-gateway-server -p laoda-gateway-client -p laoda-gateway-protocol
```

产物位于合集根目录的 `target/release/`。Windows 下程序带 `.exe` 后缀。

## 服务器

以下示例使用 `tunnel.example.com` 作为域名后缀。Gateway 只申请一张 `*.tunnel.example.com` 通配符证书，覆盖 QUIC 客户端连接的 `gateway.tunnel.example.com` 和所有一级 HTTPS 子域名。签发与隧道数量无关。该证书不覆盖裸域 `tunnel.example.com` 或多级子域名。

1. 确认 `example.com` 已托管在 Cloudflare。正式环境启用下方自动签发模式后，Gateway 默认在每次启动时配置 `*.tunnel` 和 `gateway.tunnel` 的 **仅 DNS（灰云）** 解析，无需手动预建。手动证书、测试环境或禁用同步时，请自行配置这两条记录直连服务器公网 IP。
2. 放行 **TCP 443** 给 HTTPS 访客，**UDP 443** 给 QUIC 客户端，**TCP 20000–29999** 给原始 TCP 访客。可用 `--tcp-ports 25000-25100` 缩小范围，防火墙和 NAT 映射需同步调整。自动签发和地址同步需要能通过 HTTPS 出站访问 Let's Encrypt、Cloudflare 和 ip.sb，**无需开放入站 53 或 80**。
3. 用 `openssl rand -hex 32` 生成一次随机共享令牌，通过受信任的渠道将同一个值配置到两端的 `LAODA_GATEWAY_TOKEN` 环境变量。支持 32 至 256 个非空白可打印 ASCII 字符。

### 自动签发和续期（Cloudflare + Let's Encrypt）

仅在服务器设置以下环境变量。使用 Cloudflare 控制台中托管该域名的 **Zone ID** 和限制到该 Zone 的 **Zone → DNS → Edit** API Token。无需全局 API Key。Zone ID 与 Account ID 不同。请勿将 Cloudflare 凭据发给隧道客户端或提交到仓库。详见 [Cloudflare DNS 写入权限](https://developers.cloudflare.com/api/dns/records/methods/create/)。

```dotenv
LAODA_GATEWAY_TOKEN=替换为共享令牌
CF_ZONE_ID=替换为32位十六进制区域ID
CF_DNS_API_TOKEN=替换为该区域的DNS编辑令牌
```

在已设置环境变量、允许绑定 443 且状态目录可写的环境中运行。请先阅读 [Let's Encrypt 订户协议](https://letsencrypt.org/repository/)，接受后使用 `--agree-tos`。

```sh
./target/release/laoda-gateway-server \
  --domain tunnel.example.com \
  --acme-email admin@example.com --agree-tos \
  --acme-dir /var/lib/laoda-gateway
```

- 首次启动时创建 ACME 账户和通配符订单。需要验证时，Gateway 通过 [DNS-01](https://letsencrypt.org/zh-cn/docs/challenge-types/) 添加 `_acme-challenge.tunnel.example.com` TXT，等待 60 秒传播，再请求验证。验证结束后，Gateway 按返回的记录 ID 清理临时 TXT。请勿把验证名另行委派给其他 DNS 服务。
- 首次取得证书后开始监听。失败时查看日志，程序从 60 秒开始退避重试。可加 `--acme-staging` 先测试 DNS 验证流程，该模式也会写入临时 TXT。测试证书不受普通客户端信任，正式部署时去掉该参数。
- `--acme-dir` 默认是 `./acme`。目录下按 `production` / `staging` 和域名隔离账户、证书及私钥。请将它持久化并限制为仅服务用户可访问。每个环境和域名同时运行一个签发实例。有效证书在重启后直接复用。
- Gateway 每小时检查续期时间。常规证书在剩余有效期约三分之一时续期，有效期短于 10 天时在一半处续期。成功后 HTTPS 和 QUIC 的新握手使用新证书，已建立的隧道保持连接。续期失败会保留原证书并重试，持续失败须在证书过期前处理。

### 启动时同步公网 IP

**地址同步只适用于公网出口 IP 就是访客入口 IP 的部署。** 如果使用独立入站 NAT、负载均衡、多节点、策略路由或自行维护 DNS，请在启动参数中加入 `--no-dns-sync`。它不影响自动签发和续期需要的 TXT 验证。

- 正式 ACME 模式在证书就绪、成功绑定端口后异步同步一次，包括复用缓存证书的启动。手动证书和 `--acme-staging` 跳过地址同步。运行中 IP 变更时需重启以重新检查。
- 按 `--listen` 的地址族，通过 [ip.sb](https://ip.sb/api/) 的 HTTPS 接口直接查询公网出口地址，不使用系统 HTTP 代理。默认 IPv4 查询 `https://api-ipv4.ip.sb/ip` 并管理 A 记录，IPv6 查询 `https://api-ipv6.ip.sb/ip` 并管理 AAAA 记录。只向 Cloudflare 发送 DNS 令牌。
- 先[查询记录](https://developers.cloudflare.com/api/dns/records/methods/list/)，再按需[创建](https://developers.cloudflare.com/api/dns/records/methods/create/)或[更新](https://developers.cloudflare.com/api/dns/records/methods/edit/)。范围限于 `*.tunnel.example.com` 和 `gateway.tunnel.example.com`。缺失时创建，已有记录仅在地址不符或代理开启时修正。不会删除其他地址族的记录，也不会修改裸域或其他子域名。请自行确认其他地址族的解析仍可达。
- ip.sb 返回无效地址、发现同名 CNAME、NS 或多条同类型地址记录时停止本次写入。失败后分别等待 10 秒、60 秒再检查，最多尝试三次，错误写入日志。监听和证书续期仍会继续，需留意日志中的 `DNS updated`、`DNS unchanged` 或 `Startup DNS sync failed`。

### 手动证书

已有证书时也可用下面的方式启动。证书链和未加密私钥均为 PEM。此模式无需 Cloudflare 凭据，更新文件后重启服务。

```sh
./target/release/laoda-gateway-server \
  --domain tunnel.example.com \
  --cert /etc/laoda-gateway/fullchain.pem \
  --key /etc/laoda-gateway/privkey.pem
```

### 监听和 systemd

`--listen` 默认值为 `0.0.0.0:443`。改成 `0.0.0.0:8443` 时，HTTPS 和 QUIC 都使用 8443，客户端对应填写 `--server gateway.tunnel.example.com:8443`。原始 TCP 端口绑定在同一 IP 上，服务器随机尝试端口并保留成功绑定的监听器，范围耗尽时拒绝新注册。

Linux 下可使用 [systemd 示例](laoda-gateway.service)。将服务端二进制安装到 `/usr/local/bin/`，创建 `laoda-gateway` 系统用户。在 service 的 `[Service]` 段中直接填写上述三个环境变量，替换对应 `Environment="变量名=值"` 中的占位值。示例带有 `--agree-tos`，请确认接受协议并修改域名、邮箱和端口后再安装到 `/etc/systemd/system/`。执行 `systemctl daemon-reload` 和 `systemctl enable --now laoda-gateway`。systemd 自动创建并保留 `/var/lib/laoda-gateway`。

## Dashboard 和统一账号

Dashboard 与客户端共用 `gateway.<域名>`。例如服务端指定 `--domain vhaa.cc` 时，登录地址是 `https://gateway.vhaa.cc/`，端口跟随 `--listen`。页面随服务端编译，无需 Node.js 或额外域名。

### 首次启动

第一次启动前设置独立的管理员密码，长度至少 12 个字符、最多 256 字节。使用 Bash 的交互式输入可以避免将密码写入命令历史。保留原有的 `LAODA_GATEWAY_TOKEN`、Cloudflare 配置和启动参数。

```bash
read -rsp 'Gateway admin password: ' LAODA_GATEWAY_ADMIN_PASSWORD
echo
export LAODA_GATEWAY_ADMIN_PASSWORD
bash start.sh
```

可在服务端命令中添加 `--accounts /var/lib/laoda-gateway/accounts.db` 固定 SQLite 文件位置。父目录必须可写。默认使用服务账户 Home 下的 `~/.laoda/gateway/accounts.db`；ACME 默认目录为 `~/.laoda/gateway/acme`。默认数据位置与启动目录无关，可用统一的 `LAODA_DATA_DIR` 隔离测试。如果使用 systemd 示例，首次启动前取消 service 中管理员密码 `Environment` 行的注释并填写实际密码，初始化成功后移除该行。不要在启动脚本里打印密码或令牌。

- 用固定管理员账号 `admin` 登录。初始化成功后可以移除密码环境变量。后续启动读取同一数据库，重新设置环境变量不会覆盖管理员密码。账号密码以 Argon2id 哈希存储。数据库需要备份，限制为仅服务账号可读写。
- 兼容旧部署。没有数据库且没有初始化密码时，Dashboard 关闭，公开隧道仍可用，受保护隧道会被拒绝。客户端和服务端均应升级后使用 `--auth`。
- **隧道管理** 显示在线 HTTP 和 TCP 隧道、公网地址、登录要求、客户端 IP 和在线时长。可筛选、搜索、复制地址、开关公网入口或断开连接。管理页面每 10 秒刷新一次。管理员断开时，新版 CLI 即使带 `--reconnect` 也会退出，持有客户端令牌的用户仍可手动重新连接。
- **账号管理** 支持新增、重置密码、停用、启用和删除普通账号。管理员与普通用户均可修改自己的密码。普通用户仅能管理自己的登录状态和密码，不能查看管理数据。
- 所有启用的账号均可访问所有开启验证的 HTTP 隧道。登录会话保存在服务器内存中，有效期 24 小时，重启后需重新登录。退出登录会注销当前浏览器会话，改密、停用或删除账号会注销该账号的全部会话，关闭相应的代理长连接。

### 按需开启 SSH

升级服务端和客户端，并启用 Dashboard。在运行 SSH 的机器上启动客户端。

```sh
laoda-gateway-client --server gateway.vhaa.cc --reconnect tcp --disabled 127.0.0.1:22
```

1. 客户端会打印分配到的地址，例如 `gateway.vhaa.cc:24567`。此时网关没有监听该 TCP 端口。客户端保持在线，管理页面显示「已关闭」。
2. 用管理员账号登录 `https://gateway.vhaa.cc/`，在「隧道管理」中核对地址，点击「开启入口」并确认。按实际端口和用户名连接，例如 `ssh -p 24567 user@gateway.vhaa.cc`。开启后任何人都能连接该端口，SSH 仍由本地服务验证身份。
3. 用完后点击「关闭入口」并确认，网关停止监听并中断当前连接。入口会一直保持关闭，直到再次手动开启或客户端重新注册。没有自动关闭计时器。
4. 同一条在线隧道保留原地址。网关不会把关闭的端口分给其他隧道。如果其他程序占用原端口，开启失败，入口保持关闭。点击「断开」则结束客户端连接并释放地址。

**重连行为**　开关状态属于当前连接。带 `--disabled` 的客户端每次注册都从关闭状态开始，重连后 TCP 端口可能改变，请在 Dashboard 核对。省略此参数时每次注册都默认开放，即使上一次连接曾手动关闭。未启用 Dashboard 的网关会拒绝 `--disabled` 注册。

HTTP 隧道也可以使用 `--disabled`，可与 `--auth` 和 `--domain` 同时使用。关闭期间保留域名，网关返回 404 并终止正在转发的数据流。再次开启后仍按原来的登录要求访问。

### HTTP 访问方式

```sh
# 要求登录
laoda-gateway-client --server gateway.vhaa.cc http --auth 127.0.0.1:8080

# 公开访问
laoda-gateway-client --server gateway.vhaa.cc http 127.0.0.1:8080
```

受保护的网页跳转到网关登录，成功后回到原路径和查询参数。同一浏览器访问第二条受保护的隧道时会复用网关登录。各子域使用独立的主机 Cookie，通过一次性授权码获取访问权限。网关不会向后端传递网关账号、密码或会话 Cookie，后端自身的 Cookie 和 `Authorization` 仍可使用。保留路径为 `/.laoda-gateway/accept`，保留 Cookie 前缀为 `__Host-laoda-`。

未登录时，非网页请求（包括 API、SSE 和 WebSocket 握手）返回 401。受保护隧道会拒绝与目标不符的 `Origin`。请先用浏览器打开隧道网页完成登录。TCP 不支持网页登录。


## 客户端命令行

先配置同一个 `LAODA_GATEWAY_TOKEN`。每个进程建立一个隧道，标准输出每行一个分配到的公网地址，日志写入标准错误。以下命令分别在不同终端运行。

```sh
./target/release/laoda-gateway-client --server gateway.tunnel.example.com http 127.0.0.1:8080
./target/release/laoda-gateway-client --server gateway.tunnel.example.com --reconnect tcp 127.0.0.1:2222
```

### 指定 HTTP 子域名

服务端使用 `--domain vhaa.cc` 时，以下命令将本地服务发布到 `https://harness.vhaa.cc`，并要求访客登录。客户端和服务端都需要升级。

```sh
laoda-gateway-client --server gateway.vhaa.cc --reconnect http --domain harness --auth 127.0.0.1:8080
```

- `--domain harness.vhaa.cc` 和 `--domain harness` 等效。省略时随机分配。TCP 仍使用随机端口。
- 名称只允许一级子域，使用 1 至 63 个 ASCII 字母、数字或中划线，首尾不能是中划线。大小写统一转为小写。`gateway` 保留给管理页面。不要填写协议、端口或路径。
- 指定名称同样使用现有通配符 DNS 和证书。若已有同名 DNS 记录，请确认它指向网关。注册隧道不会改写该记录。
- 域名只在隧道在线期间独占。名称已占用时注册失败，原隧道继续运行。断开并释放后，任何持有注册令牌的客户端都可以使用该名称。请只向互相信任的客户端分发令牌。

### 连接行为

- 客户端校验服务器证书和域名。私有 CA 可用 `--ca ./ca.pem` 追加信任。HTTPS 访客也需信任该 CA。
- 按 Ctrl+C 关闭隧道。首次连接失败时命令退出。已连接后若断线，`--reconnect` 以 1 至 30 秒的退避间隔重试，每次注册成功都会输出地址。指定域名时始终重试原名称，遇到冲突也不会切换到随机地址。
- 客户端必须能向网关发送 UDP。当前没有 TCP 回退。每个隧道最多同时处理 128 条 QUIC 数据流。每 10 秒保活，网络中断后约 30 秒超时并回收资源。
- HTTPS 按 SNI 和 Host 路由，向源站保留公网 Host，设置 `X-Forwarded-For`、`X-Forwarded-Host` 和 `X-Forwarded-Proto`。未知域名返回 404，域名不一致返回 421，本地连接失败返回 502，等待源站响应头超过 120 秒返回 504。响应体可持续传输。

## 在 Rust 项目中使用

若需在 Hub 中嵌入客户端，可在 `apps/laoda-hub/bin/Cargo.toml` 的 `[dependencies]` 下添加以下依赖。本次迁移未自动接入隧道功能。关闭默认功能即可省去客户端命令行及其依赖。保留 `laoda-gateway/` 整个目录，`client` 依赖同工作区的 `protocol`。

```toml
laoda-gateway-client = { path = "../../laoda-gateway/client", default-features = false }
```

使用 `client.clone().with_start_disabled(true)` 创建默认关闭的客户端，随后通过该实例注册的 HTTP 和 TCP 隧道都需要在 Dashboard 开启。

在有网络和定时器支持的 Tokio 运行时中调用，示例使用 `anyhow` 返回错误。应让应用持有 `Tunnel`，直到用户停止共享。对同一个 `Client` 多次调用 `open` 可以创建独立隧道。

```rust
use laoda_gateway_client::{Client, Tunnel};

async fn share_http() -> anyhow::Result<Tunnel> {
    let client = Client::new(
        "gateway.tunnel.example.com",
        std::env::var("LAODA_GATEWAY_TOKEN")?,
    )?;
    let tunnel = client.open_http_with_domain("127.0.0.1:8080", "harness", true).await?;
    println!("{}", tunnel.public_addr());
    Ok(tunnel)
}
```

`open_http_with_domain(target, domain, auth)` 指定子域名，`open_http(target, auth)` 分配随机子域名。两者的 `auth` 传 `true` 开启统一认证，传 `false` 公开访问。也可使用 `client.open(Kind::AuthenticatedHttp, target)`、`Kind::Http` 或 `Kind::Tcp`。`tunnel.closed().await` 返回断线原因。库由调用方决定是否重新注册，重新注册后须更新展示的公网地址。`tunnel.close().await` 主动关闭并等待连接清理，直接丢弃句柄也会触发关闭。目标地址在注册时解析，实际的本地连接在访问时建立，目标地址不会传给网关。
