# Laoda Gateway

网关按 HTTPS 子域名反向代理到中枢可直接访问的 HTTP 服务。每个映射要求网关账号登录；后端收到经过验证的 `X-Laoda-Username`、`X-Laoda-Roles` 和转发来源信息。后端如依赖这些头做鉴权，应只允许受信任的网关访问。支持 WebSocket 和流式响应。

通常使用[中枢内置网关](../laoda-hub/README.md)，在设置中配置规则，例如 `nas=192.168.1.20:8080`。Gateway Client、QUIC 注册和动态 TCP 端口已移除。旧映射不会自动迁移，SSH 等非 HTTP 服务不再支持。

## 独立运行

以下命令在仓库根目录执行。运行前准备通配证书和管理员初始密码；不要与中枢共用监听端口、账号库或证书工作目录。

```sh
cargo build --release --locked -p laoda-gateway-server
cargo test --locked -p laoda-gateway-server
./target/release/laoda-gateway-server --domain apps.example.com \
  --cert fullchain.pem --key key.pem \
  --proxy nas=192.168.1.20:8080 --proxy media=127.0.0.1:8096
```

首次启动前设置 `LAODA_GATEWAY_ADMIN_PASSWORD`（至少 12 个字符），初始化完账号库后可从启动环境移除。默认 HTTPS TCP 443；独立模式的账号管理入口是 `https://gateway.apps.example.com/`，内置模式使用中枢管理界面。证书须覆盖业务后缀的一级通配域名。可用 `--acme-email`、`--agree-tos` 和 `CF_ZONE_ID`、`CF_DNS_API_TOKEN` 使用 Cloudflare DNS-01 自动签发和续期。

## 可选公网入口 Expose

在能接收公网连接的机器上用 Node.js 运行 `gateway-expose.mjs`。默认接收 TCP 443 的业务流量，在 TCP 7443 等待来自中枢的单条 HTTP/2 TLS 连接。Expose 不解析业务 HTTP，不持有业务证书私钥，也不再动态监听其他端口。

```sh
node apps/laoda-gateway/gateway-expose.mjs
```

默认使用系统 OpenSSL 自动生成传输证书。`~/.laoda/expose/pairing` 是唯一的配对凭据文件，包含公钥指纹和共享密钥；请通过可信渠道将整行配置到中枢，不要公开。独立运行 Gateway Server 时，使用 `--expose 地址:7443 --expose-pairing /path/to/pairing`，文件仅应允许当前用户读取。旧手动密钥配置不再受理；请启动 Expose 后用生成的 `pairing` 重新配置连接。

公网业务通配域名指向 Expose，家庭 DNS 可把同一个后缀指向中枢内网地址。公网和中枢的 HTTPS 端口保持一致。Expose 使用独立的连接地址，避免被家庭通配解析覆盖。不使用 Expose 时无须公网服务器。升级 Expose 后删除旧启动命令里的 `--tcp-ports`。
