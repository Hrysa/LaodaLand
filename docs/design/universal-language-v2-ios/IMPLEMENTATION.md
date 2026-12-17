# 平台接入

## 参数来源

`tokens.json` 是本项目语义结构；`platform.web`、`platform.mobile`、`platform.tv` 定义各端密度。顶层 font / spacing / radius 的既有字段保留手机基准以兼容旧参考；新实现必须显式选择平台，不能把顶层圆角套给 Web。

## 品牌资源

按 [Logo 接入规范](BRAND.md)选择端内资源，展示尺寸与图文间距取 `platform.*.brand.size / gap`。原生端检查系统遮罩和横幅比例；Web 检查浅深背景、小尺寸轮廓与读屏名称。不要让应用依赖本地文档路径。

## Web / 桌面

加载 `universal.css`，组件前缀 `ul-`，颜色前缀 `--ul-`。在根节点设置 `data-theme="system|light|dark"`，默认跟随系统；`data-density="compact"` 为默认，comfortable 仅将列表行放宽。不要改变根字号来整体缩小 UI；使用 rem 字级、自然换行和最小高度。可交互手册 `index.html` 使用真实控件，演示状态保存在本机浏览器，示例不请求业务 API。

可见的单选下拉框组合 `ul-select` 与原有输入样式，统一文字和箭头的外侧留白；仅替换箭头外观，控件仍为原生 select。多选列表与覆盖在自定义模型选择器上的透明 select 不使用此类。业务样式设置填充时用 `background-color`，避免 `background` 简写清除共享箭头。强制颜色模式回退系统箭头。

应用可以将同一份 `universal.css` 作为构建资源嵌入。业务布局留在应用内，不复制另一套颜色到业务样式。共享手册的导航、栏数和示例数据不构成应用布局要求。

## SwiftUI / UIKit

将语义颜色映射为 Light / Dark 动态资源；优先系统动态色和系统控件行为。字号用系统 TextStyle 或 UIFontMetrics 缩放；主控件基准 48pt，至少 44pt 有效触达。使用原生导航返回、安全区、菜单、权限和键盘避让。组合共享 ButtonStyle / ViewModifier，页面不散落临时颜色与尺寸。

## Android / Compose

在共享 theme 中映射语义颜色，字号 sp、布局 dp，触达至少 48dp。保留原生 Back、IME、TalkBack 与焦点语义；手机按 mobile 参数，TV 按 tv 参数，不能复用 Web 的紧凑高度。

## TV

`tv.html` / `tv.css` 是中性的控件与焦点样本，复用同一浅深语义色，单独采用舒展密度，不包含应用业务页面。方向键遵循行列邻接，确认选择，Escape / Backspace 在示例内关闭详情并恢复焦点。原生端应使用系统焦点引擎和返回分发，不在系统层拦截遥控器。媒体容器保留焦点环净空；选中页与焦点独立；大字号时减少列数并允许垂直滚动。

## 示例的归属与使用

- `index.html`：基础组件、状态与通用 Web 组合。组合明确标注非统一布局。
- `mobile.html`：手机组件尺度与可选组合参考，保留原生实施边界。
- `tv.html`：TV 按钮、选中状态、列表与浮层的尺度、焦点示例。
- 具体应用预览与业务原型放在应用目录，应用自己的文档负责链接共享规范。

只共享参数、组件语义与反馈行为；是否使用侧栏、标签栏、分栏或封面布局由应用任务决定。应用截图、原型和历史生成提示词不覆盖本规范。
