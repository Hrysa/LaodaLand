# Universal Language v2 · iOS 优先

当前唯一设计语言，修订版 **2.2.0**。以中性底色、蓝色操作、轻量分组和原生交互为共同基础；Web 紧凑，手机舒适，TV 舒展。

先读 [完整规范](DESIGN_LANGUAGE.md)，精确值见 [tokens.json](tokens.json)，接入见 [IMPLEMENTATION.md](IMPLEMENTATION.md)。

## 本目录内容

| 范围 | 入口 |
| --- | --- |
| 基础规范 | [字体、色彩与间距](index.html#foundation)、[圆角与嵌套](index.html#shape)、[完整规范](DESIGN_LANGUAGE.md)、[共享参数](tokens.json) |
| 品牌识别 | [Logo 与各应用使用规范](BRAND.md)、[母图](brand/laoda.png)、[图标样本](index.html#brand) |
| 组件与状态 | [可交互手册](index.html)、[状态反馈](index.html#states) |
| 跨端适配 | [手机控件尺度](mobile.html)、[TV 控件、状态与焦点](tv.html) |
| 通用组件组合 | [Web 组合示例](index.html#patterns)、[手机组合参考](mobile.html#composition) |
| 验证资料 | [验证记录](VALIDATION.md)、[颜色对比](contrast-report.json) |

**通用组合示例不是统一布局要求。** 搜索、列表、详情、分组、侧栏或底部导航只是组合选择，不规定应用的业务结构、导航栏目或列数。手册中的示例内容也不代表某个实际应用。

具体应用的预览、业务原型及其验证记录归入对应应用目录。本目录不收录实际中枢页面或影音首页等应用预览。

## 平台密度

| 参数 | Web / 桌面 | 手机 App | TV |
| --- | --- | --- | --- |
| 正文 | 14px | 17pt / sp | 24sp |
| 页面标题 | 22px | 28pt；大标题可 34pt | 36sp |
| 主要按钮 | 32px | 48pt / dp | 64dp |
| 输入框内边距（上下 / 左右） | 6.5 / 14.3px | 14.3 / 19.5pt | 采用平台输入控件 |
| 页面边距 | 24px；窄屏 16px | 20pt / dp | 横向 80、纵向 56dp 起点 |
| 分组 / 分节 | 16 / 24px | 24 / 32pt | 40 / 64dp |
| 输入框、搜索框与选中行圆角 | 8px | 12pt | 16dp |
| 紧凑菜单圆角 | 16px | 20pt | 24dp |
| 面板与分组 / 对话框圆角 | 24 / 28px | 28 / 32pt | 32 / 40dp |
| 独立单行操作按钮 | 胶囊形 | 胶囊形 | 胶囊形 |

TV 以 1920×1080 画布讨论视觉比例，原生应用按实际逻辑尺寸、密度和观看距离映射，不把物理像素直接当作 dp。跨端示例只验证尺度、反馈和输入方式，不定义产品页面。

界面以交互手册为准，可在各页面切换浅深主题。仅保留品牌母图等原始资产，不另存界面截图。
