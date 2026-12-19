# 中枢 Svelte 前端

生产环境由 Cargo 构建并内嵌资源，运行时无需 Vite。`/` 与 `/app.html` 为统一入口。构建或更新命令见[中枢说明](../README.md)。手动 `npm run build` 输出的 `dist/` 仅用于本地预览和测试。

## 开发与模拟测试

在 `apps/laoda-hub/frontend/` 中运行：

```sh
npm ci
npm run dev
```

开发服务 `http://127.0.0.1:5173/` 展示基础组件，`/app.html` 展示整站，`/chat.html`、`/home.html`、`/proxy.html`、`/settings.html` 可独立预览。在同目录另开终端运行 Chrome 模拟测试，按需用 `CHROME_PATH` 指定浏览器：

```sh
node tests/components.mjs
node tests/chat.mjs
node tests/home.mjs
node tests/proxy.mjs
node tests/settings.mjs
```

对话选择测试独立启动静态服务，需要 Firefox（`FIREFOX_PATH`）：

```sh
npm run build
node tests/chat-selection.mjs
```

## 真实服务检查

Vite 仅用于组件和模拟数据预览，不代理管理接口。真实服务测试在仓库根目录运行：

```sh
cargo build --locked -p laoda-hub
node apps/laoda-hub/frontend/tests/isolated-live.mjs
```

脚本在回环地址随机端口启动临时 HTTPS 中枢和演示家庭，使用独立 Firefox 配置（可指定 `FIREFOX_PATH`）接受临时证书。检查未登录访问限制、管理员登录、模拟灯查询、外观保存和不同宽度下的导航，结束后删除测试数据。手动检查见[验证指南](../VERIFICATION.md#本机隔离检查)。

## 导航与状态

模块切换保留已打开页面的草稿和运行状态。结构与布局约束见[前端架构](../docs/design/FRONTEND_ARCHITECTURE.md)。

对话入口按 URL 中指定的对话、当前标签页的选择、当前浏览器最近打开的对话依次恢复。主动新建后，本标签页刷新仍保持新对话；临时断线重试时保留选择，服务确认对话不存在后才清理失效记录。浏览器只保存对话 ID 或新对话标记，不保存消息。
