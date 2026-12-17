# Hub 顶部模块导航 · 验证记录

2026-12-18。修改限 Hub 应用：将原模块侧栏收进顶部菜单，复用单条 header 放置对话控件；会话侧栏可收起，窄屏采用抽屉。共享设计语言与业务接口未改动。

## 浏览器验证

macOS / 独立临时配置的 Microsoft Edge headless，本机隔离 Hub 使用临时数据目录，家庭监听随机本机端口，不连接真实模型或设备。63 项检查通过，无未处理 JavaScript 异常，详见 [browser-report.json](browser-report.json)。

53 项实际页面检查覆盖：

- 桌面只有一个 208px 会话侧栏，模块入口、会话标题与模型控件位于同一 header，元素 ID 无重复。
- 会话侧栏收起 / 展开、焦点与 aria-expanded / inert 同步。
- 菜单打开、选中标记、方向键、Home / End、Enter、Escape、Tab 和焦点离开关闭。
- 四个模块切换、URL 参数、设置快捷入口、会话草稿保留和模块深链接。
- 四个模块在浅深主题、320 / 768 / 1440px 下的布局；320px、200% 根字号下的 header。
- 窄屏抽屉的初始焦点、Escape、遮罩关闭、背景内容 inert、先关闭抽屉再打开模块菜单。
- 760 / 761 / 767px 断点与跨断点状态同步，修正原 JS 760px 与 CSS 767px 不一致。

10 项浏览器模拟状态检查覆盖：

- 模型与标题更新到全局 header、历史会话选择和 URL hash。
- 模型切换仍提交同一 set_model 动作。
- 进程入口打开原对话框，关闭后返回 header 触发点。
- 输入区仍向当前会话发送请求并呈现结果。
- 有进程入口和模型名称时，320 / 768 / 1440px 下 200% 根字号布局，以及粗指针的 44px 触达。

模拟仅替换浏览器内 `/api/harness` 响应，用于验证 DOM 迁移后的绑定，没有发起真实模型或 Shell 操作。

## 代码与集成检查

- `node --check`：`hub.js`、`harness.js` 通过。
- `node --test apps/laoda-hub/bin/tests/configuration.test.mjs`：4 项通过。
- `cargo test --locked -p laoda-hub --test harness`：5 项通过，覆盖对话、取消、历史、压缩、后台任务及主题持久化。
- `cargo run --locked -p laoda-hub` 成功构建并启动隔离实例，实际页面加载成功。

## 边界

已查看桌面、菜单、窄屏及大字号截图。未在 Safari / Firefox、真实触屏、VoiceOver 或真实模型长任务中逐项验证；200% 检查使用根字号缩放，未覆盖所有浏览器整页缩放组合。已有运行中的 Hub 需重新构建并重启才能加载新的嵌入资源。
