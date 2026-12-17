# 牢大 Logo 与应用图标

<img src="brand/laoda.png" width="112" height="112" alt="牢大品牌母图：奶油色背景上的蓝眼猫头像">

**猫头代表牢大这一组产品，产品图标帮助用户识别当前应用，功能图标说明下一步能做什么。** 三者不互相代替。跨产品介绍、应用合集和统一品牌署名使用[猫头母图](brand/laoda.png)和文字「牢大」。进入具体产品后优先显示该产品标识，不并排放两枚 Logo。

[查看浅深主题下的图标样本](index.html#brand) · [共享参数](tokens.json)

## 母图与派生

`brand/laoda.png` 是原始 1254 × 1254 PNG，保留蓝眼睛、毛色、表情和奶油色背景。以此图为源等比缩小，按平台遮罩调整留白，不从截图或已缩小的图标反推母图。不加文字、角标、描边、阴影或预制系统圆角。浅深主题使用同一彩色原图，名称使用语义文字色。

母图归全局设计目录维护；端内图标是可独立打包的交付物。下列相对路径用于查阅，不是应用运行时的文件路径。

## 各应用

### 牢大快跑 · iOS

<img src="../../../apps/laoda-kuaipao-ios/Resources/Assets.xcassets/AppIcon.appiconset/AppIcon.png" width="80" height="80" alt="iPhone 宽留白版猫头图标">

- **桌面**：[AppIcon.png](../../../apps/laoda-kuaipao-ios/Resources/Assets.xcassets/AppIcon.appiconset/AppIcon.png) 为 1024 × 1024 不透明正方形。沿用宽留白版本，圆角由 iOS 生成。
- **应用内**：设置 → 关于可使用 64pt 猫头，配「牢大快跑」与版本号。若需要展示，使用普通 Image Set，不依赖运行时读取 AppIcon。家庭、电视、遥控器、Agent 和设置使用各自的功能符号；猫头不作用户头像或录音键。

### 牢大电视 · Android TV

<img src="../../../apps/laoda-tv/app/src/main/res/drawable-nodpi/launcher_art.png" width="72" height="72" alt="电视启动器方形原图"> <img src="../../../apps/laoda-tv/app/src/main/res/drawable-nodpi/tv_banner.png" width="128" height="72" alt="电视启动器横幅">

- **启动器**：[方图](../../../apps/laoda-tv/app/src/main/res/drawable-nodpi/launcher_art.png) 400 × 400，由[前景图层](../../../apps/laoda-tv/app/src/main/res/drawable/launcher_foreground.xml)处理遮罩留白，不二次缩小。系统横幅槽用[独立横幅](../../../apps/laoda-tv/app/src/main/res/drawable-nodpi/tv_banner.png) 432 × 243，不把方图拉宽。
- **应用内**：关于页或手机配对页可用 80dp 方图与「牢大电视」标识接收端。二维码保持独立净空。视频、海报和播放控件不加水印；静态标识不进遥控焦点顺序。

### 牢大中枢 · Web

沿用[顶栏四格标识](../../../apps/laoda-hub/bin/ui/index.html)，表示模块集合。使用 24 × 24 视图框、1.5 描边，随文字色变化。顶栏按 Web 功能图标尺寸显示，紧邻模块切换按钮，但本身不是按钮。窄屏优先保留模块名和切换操作。对话、工具记录和用户消息不逐条加 Logo。若提供 favicon，使用同一四格轮廓，不截取整段页头。

### Laoda Gateway · Web / CLI

沿用[双拱隧道标识](../../../apps/laoda-gateway/server/ui/index.html)：深绿底、薄荷色双拱。登录页、管理页顶栏配完整名称 `Laoda Gateway`；小屏避免桌面与移动版标识同时出现。品牌绿不代表连接成功，隧道状态另用文字与状态符号表达。命令行、服务日志与配置示例只用产品名。

## 排版与交互

| 场景 | 图形边长 | 与名称间距 |
| --- | ---: | ---: |
| Web 紧凑顶栏 / 品牌展示 | 18 / 40px | 8px |
| iOS 关于页 | 64pt | 12pt |
| TV 关于或配对页 | 80dp | 16dp |

图文居中对齐，名称以真实文本排版。空间不足时优先换行或去掉装饰图，不压扁图形。品牌参数见 `platform.*.brand`，紧凑顶栏复用 `platform.web.control.icon`。以上是使用场景，不要求每页新增品牌区。

图旁有同名文字时隐藏重复朗读（Web 用 `alt=""` 或 `aria-hidden="true"`）；单独传达身份时读产品名。若能点击返回首页，使用真实链接并命名为「返回牢大中枢首页」等，焦点环与触达范围由外层控件承担。不要以 Logo 的颜色、闪烁或旋转表示忙碌、离线或失败。
