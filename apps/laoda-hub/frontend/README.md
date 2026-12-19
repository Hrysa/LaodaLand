# 中枢 Svelte 前端

生产 `/` 使用四模块 Svelte 统一导航，`/app.html` 是相同内容的固定入口，`/legacy.html` 保留原版界面作为即时回退入口（旧版 `/hub.css`、`/hub.js` 等资源也仍内嵌）。开发服务器的 `/` 基础组件、`/chat.html` 对话、`/home.html` 家庭、`/proxy.html` 模型代理、`/settings.html` 模块设置可独立访问，不会被 Rust 发布。Cargo 自动按锁文件安装所需依赖、构建前端到当前构建的 `OUT_DIR` 下并嵌入资源：直接运行 `cargo run -p laoda-hub`、`node make.mjs hub` 或 `node make.mjs hub-update` 即可。构建失败会中止，不会静默回退旧界面。手动 `npm run build` 仍输出独立的本地预览 `dist/`（不进版本库），不影响 Rust 内嵌资源。真实 API 写入会改变本机模块/会话状态；模拟浏览器测试不会修改真实设置。开发服务器的反向代理不绕过中枢的同源写入限制。

```sh
cd apps/laoda-hub/frontend
npm ci
npm run dev      # http://127.0.0.1:5173
npm run build    # 可选：生成独立预览 dist/
cd ../../..
cargo build -p laoda-hub --locked
# 以下测试命令在 apps/laoda-hub/frontend 下运行
cd apps/laoda-hub/frontend
node tests/components.mjs
node tests/chat.mjs
node tests/chat-selection.mjs # 需先 npm run build 和安装 Firefox；可通过 FIREFOX_PATH 指定路径
node tests/proxy.mjs
node tests/settings.mjs
node tests/home.mjs      # 上述浏览器测试需要本机 Chrome 与运行中的 dev 服务；API 全部模拟
node tests/readonly-live.mjs # 浏览器中临时供应 dist 静态资源；真实管理 API，只读，默认 127.0.0.1:8790
node tests/isolated-live.mjs # 需先 cargo build -p laoda-hub --locked；真实 Hub 直接提供静态资源及临时目录写入验证
```

对话已支持工作区编辑、Markdown（不允许原始 HTML）、程序执行记录；模型代理、设置及家庭界面复用现有 API。统一导航在模块间保留已打开页面的草稿与运行状态；对话和设置的外观选择共享并写入服务端。家庭界面包含设备列表、米家登录/同步、任务轮询与操作审批；家庭任务模式和米家配置仍通过环境变量设置。本机真实管理 API 已进行同源只读浏览器检查（当时浏览器临时提供构建资源）；隔离的真实 Hub 已验证 `/` 内嵌静态资源、`/legacy.html` 回退入口以及临时数据目录上的家庭任务、外观和设置写入。未接触真实米家设备及生产设置。架构、尺度与验收顺序见 [前端迁移方案](../docs/design/FRONTEND_ARCHITECTURE.md)，设计以 `docs/design/universal-language-v2-ios/` 为准。

对话入口按 URL 中指定的对话、当前标签页的选择、当前浏览器最近打开的对话依次恢复。主动新建后，本标签页刷新仍保持新对话；临时断线重试时保留选择，服务确认对话不存在后才清理失效记录。浏览器只保存对话 ID 或新对话标记，不保存消息。
