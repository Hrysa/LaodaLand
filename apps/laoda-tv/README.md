# 牢大电视

本项目现位于「牢大快跑应用合集」的 `apps/laoda-tv/`。以下命令均在此子目录执行；原签名、历史归档、文档和产物完整保留。

独立 Android TV 桌面项目。当前小米兼容版包名 `com.ts.launcher`，源码 namespace 保持 `com.laoda.launcher`。此前的牢大快跑项目和产物完整存放于 `old/`，清单见 `old/ARCHIVE.json`。电视上的原电影 APP `com.laoda.kuaipao` 保留，账号及数据不受新应用安装影响。

当前 0.10.17 为电影优先的原生 TV 桌面：顶部为电影、电视剧、纪录片、综艺、樱花动漫、视频、网盘，移除片库入口，右侧为搜索、设置、账号与时钟。四个影视分区统一采用上方横向「热播榜」和下方带服务端筛选及分页的「全部内容」。右上角账号已迁入原生 B 站扫码登录，电影与网盘共用 Media3 播放器。全部应用与小米桌面入口收进设置。

Tab 保持首次电影 UI 的样式：所有 Tab 均为 18sp，当前分区以白色横杠标识，焦点显示原有背景；移动只改变焦点，按确认键切换分区并保留导航焦点，下键才进入内容；电影 Tab 向左保持原位，不再放大文字。七个入口、右侧账号及设置入口保留。

电影、电视剧、纪录片、综艺及对应分类搜索使用 B 站真实接口。点击内容选择剧集或正片版本后在新桌面内播放；未登录或无完整权限时，若服务端提供试看，会明确标注「试看」。新桌面的 B 站登录需重新扫码，旧应用的账号数据不变。视频 Tab 直接进入原生短视频模式，当前视频流为 B 站热门普通视频；B 站云端收藏/历史同步与弹幕尚未迁入新桌面。原生播放器已提供按来源/账号/影片区分的本地播放记录与续播。


## 手机同步与点播

电视和手机连在同一局域网。电视右上角打开「桌面设置 → 手机遥控与点播」，在牢大快跑的「电视」页扫描二维码即可配对。在同一菜单可解除手机配对。

电视启动牢大桌面后，在 TCP `8766` 提供 `POST /v1/desktop`，请求和响应均为 JSON。电视在 Android Keystore 中生成并保管 TLS 私钥。二维码包含证书的 SHA-256 指纹和配对凭据，iPhone 验证指纹并把凭据存到 Keychain。客户端使用 `Authorization: Bearer <配对凭据>`，未配对请求返回 401。接口只返回目录、片单、剧集和播放状态，账号 Cookie 和播放地址留在电视。

| 操作 `op` | 主要参数 |
| --- | --- |
| `catalog` | `tab`、`page`，按栏目使用 `query`、`filters` 或网盘 `folder` |
| `filters`、`hot` | `tab` |
| `details`、`play` | 片单返回的 `id` |
| `status` | 返回前台播放器状态 |
| `control` | `session`、`media`、`command`。跳转时传 `positionMs`。调整 `audio`、`subtitles`、`quality`、`speed` 时传 `status` 当前选项的 `option` ID |

栏目可用值为 `movies`、`series`、`documentaries`、`variety`、`sakura`、`videos`、`cloud`。网盘目录和播放项目的 ID 由电视签发，有效期最长一小时。手机浏览不会打断电视正在播放的视频，点播会切换电视播放器。

## 目录

```text
laoda-tv/
├── app/
│   ├── build.gradle.kts
│   └── src/main/
│       ├── AndroidManifest.xml
│       ├── kotlin/com/laoda/launcher/
│       │   ├── HomeActivity.kt       首页、应用列表、设置
│       │   ├── HomeNavigation.kt     Home 首次返回保留状态、前台再次归位
│       │   ├── DesktopFocus.kt       存活桌面的焦点与滚动位置书签
│       │   ├── DefaultHomeSetup.kt   系统默认桌面手动选择入口
│       │   ├── AppCatalog.kt         后台读取可启动应用
│       │   ├── ToolbarIconView.kt     搜索、设置、账号图标
│       │   ├── bili/                 B 站扫码、账号、榜单、筛选、搜索、PGC/DRM
│       │   ├── playback/             共用 Media3 播放器、播控、续播和画质
│       │   ├── cloud/                夸克扫码登录、加密账号、目录浏览
│       │   └── HomeGuardService.kt   备用方案，小米兼容版禁用
│       └── res/                     图标、样式及服务配置
├── gradle/wrapper/                  官方 Gradle Wrapper
├── scripts/                        设备验证和桌面恢复工具
├── docs/validation/                 本地构建及真机验证结果（下文引用的报告不入库）
├── dist/                           可安装 release APK
├── .signing/                       新应用的本地签名，须备份且不要公开
├── build.gradle.kts
├── settings.gradle.kts
├── build.sh
└── old/                            原项目完整归档，不参与新应用构建
```

## 技术选择

- Kotlin 2.5.0、AGP 9.4.1、Gradle 9.6.0、JDK 17。使用 AGP 内置 Kotlin 支持，并显式选择官方兼容范围内的编译器版本。
- compile/target API 37，min API 28，兼容当前 Android 9 小米电视。
- 首页使用原生 Android Views。电影页使用真实海报和原生控件，双后台线程加载/降采样图片，内存缓存上限 8 MiB；每页 24 部电影，热播带最多 20 部。其他入口页沿用共享静态 Canvas 背景；没有后台视频或持续动画。扫码轮询仅在对应登录弹窗可见时进行。
- 安装应用列表仅在用户从设置打开“全部应用”时后台读取，首页不扫描应用或因应用列表刷新重建。
- Release 使用 R8 和资源裁剪；设备可对自身包运行 ART `speed` 编译。Kotlin 语言本身不保证更高运行速度，当前优先减少 UI 工作量和主线程 IO。
- Media3 1.11.1 是电影与网盘共用播放核心，PGC 采用 DASH 分轨或服务端渐进式流；Widevine 使用设备 CDM，并迁移旧项目已用的证书、许可证和 JSON provisioning 请求。

## 构建

交付默认包含编译并安装到当前电视；只有用户明确要求不编译或不部署时才跳过对应步骤。交互验证由用户手动进行，除非用户明确要求，不运行自动遥控器测试。安装保留现有签名、账号数据和用户手动选择的默认桌面。

```sh
export ANDROID_HOME="$HOME/Library/Android/sdk"
export JAVA_HOME=/opt/homebrew/opt/openjdk@17
./build.sh :app:lintRelease
```

需要 Android SDK platform `android-37.0`、Build Tools 36.0.0，以及本地 `.signing/launcher.p12` 和 `.signing/launcher.password`。不要换签名，否则无法覆盖安装已有新桌面。本次验证使用缓存 `GRADLE_USER_HOME=/private/tmp/laoda-launcher-gradle`；正常构建默认使用项目下 `.gradle-user/`。

默认构建目标为 `launcherTarget=xiaomi`。当前版本 0.10.17，输出为 `dist/laoda-launcher-xiaomi-0.10.17.apk` 和 `dist/laoda-launcher.apk`，`apk-info.json` 记录包名、大小和 SHA256。小米版打包成功后会用 ADB 覆盖安装并核对电视上的版本号，默认目标为 `192.168.100.12:5555`，可通过 `ADB_SERIAL` 指定。电视离线或核对失败时，脚本返回错误，已经生成的 APK 仍可使用。

只打包时可运行 `LAODA_INSTALL_TV=0 ./build.sh`，在工作区根目录执行 `node make.mjs tv-test` 也采用此方式。`./build.sh -PlauncherTarget=standard` 只构建包名为 `com.laoda.launcher` 的通用版本。

0.1.2 将猫头图标内容缩放为之前的 90%，保留原始图片和图标外框；旧测试桌面 `com.laoda.launcher` 已从电视卸载，当前安装包仍为 `com.ts.launcher`。

## 小米 Home 键状态

当前 MiTV-ASTP0 / Android 9 已验证：普通包名 `com.laoda.launcher` 的 `set-home-activity` 返回 Success 但没有实际接管；改用小米兼容包名 `com.ts.launcher` 后，系统的 HOME 解析和首选项均指向 `com.ts.launcher/com.laoda.launcher.HomeActivity`。从电影 APP、系统设置、小米桌面三处注入 Home 按键，分别在 1 秒、4 秒后检查，均稳定停留在新桌面。详见 `docs/validation/xiaomi-native-home-stage1.json`。

后续待机测试发现，只有 shell 命令设置默认 Home 时，唤醒仍可能进入小米桌面；用户在系统原生弹窗中手动选择牢大桌面后，确认待机唤醒恢复正常。0.1.1 已增加「设置 → 设为默认桌面」按钮，保留手动确认流程。系统桌面均保持启用，没有 Root、改写系统白名单或启用无障碍权限。兼容版清单中的 HomeGuardService 显式 disabled，设置中不提供开启入口。

Android 9 小米固件将 `ACTION_HOME_SETTINGS` 指向空页面，因此按钮直接打开本机已验证可导出的系统 `ResolverActivity`，显示「将“牢大桌面”设为主屏幕应用」，由用户点「始终」。打开窗口不会清除或替换现有首选项，也不会改变其他应用的启用状态。Android 10 及以上优先使用公开的 Home 角色请求或默认桌面设置页面。

`com.ts.launcher` 是其他软件使用的包名，本项目只将它用于此电视上的本地兼容安装，不代表我们拥有该包名；不能与同包名的其他桌面共存。小米云控或固件升级可能改变接受规则，升级后需要重新检查 Home 行为。

安装及设为桌面：

```sh
adb install -r dist/laoda-launcher.apk
```

安装后在「牢大电视 → 设置 → 设为默认桌面」中打开系统弹窗，点击「始终」。日常安装和验证无需再运行 `set-home-activity`，避免覆盖用户的手动确认结果。

恢复系统桌面：`scripts/restore_xiaomi_home.sh`，将系统桌面包恢复到默认启用状态并设回默认 Home，无需重新安装系统应用或修改无障碍权限。

## 0.2.0 界面验证

当前设计规范为 [Universal Language v2.1](../../docs/design/universal-language-v2-ios/README.md)，TV 使用独立的舒展密度。`docs/design/` 保留既有实现记录；交互检查见 `docs/validation/cinema-ui-smoke.json`。检查四个分区、无“我的”主导航、无常用应用区、海报方向键焦点、影片详情、片库筛选、搜索、右侧账号以及设置中的应用入口，并核对手动确认的默认桌面记录。

0.2.1 的导航增量检查见 `docs/validation/tabs-focus-smoke.json`：不按确认键切换四个分区，导航焦点不被内容抢走，下键进入对应内容、上键返回当前分区；按确认键不会误开影片。

## 验证

`python3 scripts/verify_tv.py` 可执行当前构建的真机 UI 冒烟检查；它安装新应用但不授予无障碍权限、不重写默认 Home。`python3 scripts/test_native_home.py --installed` 可检查原生 HOME 解析和三处按键返回，默认也不重写首选项；其历史诊断参数 `--configure-home`、`--disable-stock` 不用于日常安装。

验证记录：普通包名 UI 检查见 `tv-smoke.json`；原生 Home 按键见 `xiaomi-native-home-stage1.json`；失败的整包停用实验见 `xiaomi-native-home-stage2.json` 和 `wake-observation.json`。该实验已回滚。0.1.1 按钮实测见 `default-home-button.json`：更新安装、打开原生窗口均保持原首选项，系统显示「始终」，用户随后确认点击并正常返回。唤醒恢复正常为用户手动选择后的反馈；断电重启尚未验证。

技术资料：[AGP 9.4](https://developer.android.com/build/releases/agp-9-4-0-release-notes)、[Kotlin 与 Gradle/AGP 兼容范围](https://kotlinlang.org/docs/gradle-configure-project.html)、[AGP 内置 Kotlin](https://developer.android.com/build/migrate-to-built-in-kotlin)。小米固件对第三方 Home 的类似限制见 [Aerial 的设备实测记录](https://github.com/pengchujin/aerial-tv/blob/main/docs/devices/xiaomi-mitv-mftr0.md)；其设备与本机不同，本项目以本机日志和实际 Home 测试为准。

0.2.2 将 Tab 字号放大调整为 1.2 倍，焦点背景四周留白从 6dp 增为 12dp，保持紧凑分区间距与同一字重。增量验证见 `docs/validation/tabs-padding-update.json`。

0.2.3 已恢复 0.2.0 的 Tab 样式与确认键切换方式，0.2.1/0.2.2 的字号、基线和背景留白实验不再启用。恢复验证见 `docs/validation/tabs-restored.json`。

0.2.4 修正导航焦点：电影 Tab 向左保持原位；点击或确认任何 Tab 只切换页面，焦点仍留在该 Tab，下键才进入页面内容。原字号、横杠和焦点背景不变。验证见 `docs/validation/tab-focus-retention.json`。


## 网盘（0.3.0）

视频右侧新增「网盘」，根目录列出网盘账号并提供添加和管理入口。目前仅支持夸克，可添加多个账号、重命名、重新登录或移除本机账号。选择账号后直接浏览夸克根目录，支持进入文件夹、返回上级、刷新和每页 100 项的分页加载。返回键逐级退出目录，Tab 确认仍保留导航焦点，下键进入内容。

在电视选择「添加网盘账号 → 夸克网盘」后，使用夸克 App 扫码并在手机确认。二维码在本机生成，票据交换和目录请求仅访问夸克 HTTPS 域名，没有第三方登录中转服务。二维码支持刷新/取消，关闭弹窗、切换页面或离开桌面即停止扫码轮询。登录后由夸克返回的会话 Cookie 使用 AndroidKeyStore AES-GCM 加密，保存在 `noBackupFilesDir`，不输出凭据日志；重新安装时须保留应用数据和签名，卸载会删除这些本机账号。

这里直接调用夸克目录接口，**没有启动 WebDAV 服务，也不需要填写 WebDAV 地址**。扫码接口属于网页版使用的接口，可能随服务变化失效。0.3.x 仅支持文件夹和文件信息浏览；0.4.0 起支持网盘视频播放，仍不提供文件下载、远程删除或 WebDAV 服务器。

所有网络、磁盘、加密和二维码计算均放在专用后台线程，列表复用行视图；过期请求不能覆盖用户刚切换到的页面。网络超时提供重试，登录失效提供重新扫码入口。不会启动后台常驻同步或播放。

验证：`scripts/verify_cloud_tv.py` 检查安装、默认桌面保持、第五个 Tab、空账号页、真实二维码生成/刷新/取消；结果见 `docs/validation/cloud-smoke.json`。`app/src/androidTest/.../CloudChecks.kt` 是无外部测试框架的原生测试 runner，使用独立临时文件及 Keystore 别名检查 Cookie 域和路径隔离、加密持久化、账号去重与管理、损坏数据拒绝解密、二维码编解码。测试不读取用户的账号文件。

接口参考：[Quark Drive 的扫码调用实现](https://github.com/imeiming/quark-drive/blob/main/scripts/quark_cli.py)、[OpenList 夸克驱动说明](https://doc.oplist.org/guide/drivers/quark)。凭据保护：[Android Keystore](https://developer.android.com/privacy-and-security/keystore)。二维码使用 [ZXing Core 3.5.4](https://github.com/zxing/zxing/tree/zxing-3.5.4)，Apache-2.0 许可。


原生自检运行方式（需要已连接的电视；不会注册另一个 Home）：

```sh
./build.sh :app:assembleDebug :app:assembleDebugAndroidTest
adb install -r app/build/outputs/apk/debug/app-debug.apk
adb install -r app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk
adb shell am instrument -w com.ts.launcher.checks.test/com.laoda.launcher.cloud.CloudChecks
adb uninstall com.ts.launcher.checks.test
adb uninstall com.ts.launcher.checks
```

本机已通过 20 项原生检查，见 `docs/validation/cloud-native-checks.txt`。debug 自检变体使用独立包名 `.checks`，移除桌面 Activity 和服务声明；正式版本仍经过 R8 裁剪，不携带测试 runner。


0.3.1 修复真实扫码成功后 `/account/info` 缺少 `uid` 导致无法添加账号的问题：先验证网盘访问，再从该会话的 `__uid` Cookie 获取账号标识；在本机保存其 SHA-256 标识用于去重，昵称不参与账号身份判断。补充无 uid 字段、资料 uid 回退、空身份拒绝、昵称变化不影响身份的回归检查。


0.3.1 已在本机实际扫码添加账号，验证账号根目录、进入子文件夹、逐级返回、重启应用后加密账号恢复、已保存会话继续读取目录，8 项真实账号检查均通过。结果见 `docs/validation/quark-account-smoke.json`，仅记录数量和通过状态，没有保存账号名、文件名或凭据。最终电视停留在网盘账号根目录；默认桌面记录保持原样。


## 网盘视频播放（0.4.0）

使用 Media3 1.11.1 稳定版，新增非导出的 `playback.PlaybackActivity`。在网盘目录点击视频即可播放，退出返回原目录和列表位置。普通文件只显示文件信息。识别常见视频扩展名及夸克视频分类字段。

公共播放页通过 `PlaybackRequest`（来源和文件 ID）调用独立 `PlaybackResolver`，首先实现夸克适配器。Intent 不携带 Cookie 或签名播放链接。原电影及普通视频入口仍启动旧影视应用，本次没有完成其业务迁移。

0.4.1 默认使用夸克在线播放接口，自动优先选择 1080p 以内、当前账号可用的档位；原画文件保留在播放菜单。原画链路在本机实测约 0.8 Mbps，在线播放流首段约 17.7 Mbps，用户确认转码播放和快进明显更快。在线播放不可用时可回退原文件，原画解码失败也可尝试在线播放，遵循当前账号和文件的真实权限。链接被服务器以 401/403/410 拒绝时，保留播放位置重新解析；短时间重复失败会停止自动重试并显示操作入口。

播放器使用 SurfaceView、设备解码器及解码器回退，不打包 FFmpeg。缓冲目标上限为 24 MiB（解码器和其他内存另计）。支持暂停、播放、快进/快退、进度条、内嵌音轨和字幕选择；实际编码、音轨和 HDR 能力受电视硬件及文件限制。Media3 不会让硬件不支持的格式自动变为可播放。

有续播进度的影片首次加载时显示「按返回键从头播放」，按一次即可把起播位置改为开头。开始播放后，控制栏或快进预览可见时，返回键先收起界面。界面收起后，两秒内连续按两次返回才退出播放。字幕会根据可用轨道的语言标签和名称自动选择，优先完整的简体中文字幕，其次是未标明简繁的中文或繁体中文。可在字幕菜单手动选轨、关闭字幕或恢复自动选择。

电影和短视频按片源原始音量播放，扬声器响度由电视音量控制。电影在首帧出现后才向音频输出提交首个缓冲。纯音频源无需等待视频首帧。同一播放页面的所有来源在首帧前使用同一个近黑加载底色，短视频隐藏转圈。

短视频隐藏完整播控时，左右键仍可在当前视频内快退或快进，短按跳 5 秒，持续长按每秒跳 30 秒。电影短按仍为 15 秒，持续长按仍为每秒 10 分钟。两者共享每 25 毫秒更新的进度预览，按住约 150 毫秒开始连续推进。同一遥控器密集发送的同方向键会合为一次预览，连发结束后只跳转一次。iPhone 遥控页的左右键按下即发送，按住约 170 毫秒开始连发。

播放位置每 30 秒及离开播放页时在后台保存，最多 200 条。0.6.x 及更早仅保存由来源/账号/文件 ID 生成的哈希、位置及时间；0.7.0 起已播放条目另存原始来源、标题、目录路径、进度与时长，仍不保存解析后的播放链接或 Cookie。播放接近结尾时重置续播位置。0.6.1 及以前，按 Home、熄屏或离开播放器时暂停并释放播放器。0.6.2 起临时离开会暂停并保留页面/播放实例，正式退出或销毁页面时再释放，不做后台播放。

媒体请求使用 OkHttp CookieJar，重定向和 HLS 分片各自重新按域名、路径和 HTTPS 条件匹配 Cookie，避免将夸克凭据发送给无关域名。播放链接只在内存中使用，禁用 Media3 默认日志，应用仅记录错误码、解码器名称和播放状态。

新增文件：`playback/PlaybackSource.kt`、`PlaybackNetwork.kt`、`PlaybackProgressStore.kt`、`PlaybackActivity.kt`。50 项原生自检覆盖既有加密账号与新增视频识别、媒体 Cookie 域隔离、播放进度、账号隔离、接近片尾重置等行为，结果见 `docs/validation/playback-native-checks.txt`。

参考：[Media3 稳定版及发行说明](https://developer.android.com/jetpack/androidx/releases/media3)、[播放器生命周期](https://developer.android.com/media/media3/exoplayer/hello-world)、[支持格式与设备解码限制](https://developer.android.com/media/media3/exoplayer/supported-formats)、[夸克下载/转码接口调用参考](https://github.com/OpenListTeam/OpenList/blob/main/drivers/quark_uc/util.go)。


### 画质与码率（0.4.1）

播放器控制栏右上角「画质 / 码率」，或遥控器菜单 →「画质 / 码率」进入。列出夸克返回的画质档位、真实像素尺寸和源标称码率，不提供任意输入码率。将接口的 kbps 正确换算为 Mbps，自动档优先超清（上限为 1080P 级别），手动可选当前账号实际可用的其他档位；不可用/会员限制的档位置灰。缺少会员类型信息时只显示「当前账号不可用或尚未转码」，不猜测具体会员等级。

切换保留播放位置及暂停状态。只有视频首帧、STATE_READY 和 Media3 实际输入规格与目标源规格相符，且已知的声明码率在允许误差内时，才显示「已生效」并保存该账号偏好。容器没有声明平均码率时明确标注使用夸克提供的「源标称」码率，不把它当成已经测得的实际码率；已知时核对视频与音频声明码率之和，允许封装与可变码率差异。实际规格不符不记为成功；权限拒绝或无法解码时按返回的可用档位逐级回退，已失败的档位本次不再循环尝试；显示实际回退档位，验证后再保存。

新增 `PlaybackQuality.kt` 管理画质元数据、允许档位选择、逐档回退和账号隔离偏好。网络连接取消与连接池清理由 `network/NetworkCleanup.kt` 后台处理，修复 Android 9 TLS 关闭触发 NetworkOnMainThreadException 的问题。日志只记录播放状态、分辨率、码率和有限吞吐统计，不记录文件名或签名链接。


HLS 流会通过轨道选择器约束到所选档位的真实尺寸，避免自动选轨造成“选了超清但实际是低档”的误报；无可选视频轨时按允许档位回退。未验证的档位不会在菜单中标记为「当前播放」。返回网盘时显式恢复视频条目焦点，避免遥控器重新打开其他文件或文件夹。


最终真机验证：50 项原生自检通过；网盘打开视频、H.264 硬件解码及 AAC 输出通过。MP4 转码流和 HLS 均已实际播放，切换流畅档后核对真实规格，退出再进入保留位置和账号画质偏好，最后恢复自动超清。最后一条测试视频提供超清 1920×1080 / 源标称 2.84 Mbps、流畅 480×270 / 0.40 Mbps；该 HLS 容器未声明平均码率，界面明确标注源标称而非已测实际码率。快进越过前向缓冲后的恢复耗时约 428 ms，连续 30 秒未发生额外缓冲，进程在切换、返回和续播中未退出。结果见 `docs/validation/quark-quality-smoke.json`、`quark-playback-smoke.json`、`playback-native-checks.txt`、`playback-release.json`。本次观测不代表所有网络和视频条件下的保证。


0.4.2 调整网盘目录工具栏：删除「返回上级」按钮及原横向按钮栏；刷新与账号管理改为目录标题右上角的两个原生绘制图标，提供焦点背景和无障碍说明。遥控器返回键仍逐级返回文件夹或账号列表。账号根页的添加账号入口保留。

0.4.2 真机已通过 7 项工具栏检查：两个图标右对齐且无返回按钮、遥控器焦点移动、账号菜单、目录刷新、返回父文件夹、返回账号列表及手动默认桌面记录保留。验证见 `docs/validation/cloud-toolbar-smoke.json`。


0.4.3 简化网盘目录页：移除目录内的刷新、账号管理图标及账号大标题；只显示 `夸克网盘  ·  账号名 / 子文件夹` 路径，根层直接显示 `夸克网盘  ·  账号名`，不显示内部的「根目录」标签。账号管理保留在网盘账号根页。每次重新进入账号或文件夹仍发起目录请求，并显式禁用 API HTTP 缓存。目录列表向上返回网盘 Tab，向下直接进入列表；目录加载期间及空文件夹也不会指向已移除的按钮。

0.4.3 真机通过 8 项检查：默认桌面保持、根页添加/管理入口、无标题/目录标签/按钮的路径格式、导航与列表焦点、子文件夹路径、重新进入加载、根页管理菜单及重新进入账号目录。验证见 `docs/validation/cloud-clean-smoke.json`。


## 播控 UI/UX 重做（0.5.0 起）

关闭 PlayerView 默认播控条，新增原生 `TvPlaybackControls.kt`，Media3 继续提供视频输出、字幕渲染和播放核心。画面/进度模式下左右短按预览前后 10 秒，长按由独立计时器连续调整并逐渐加速；按键重复事件不会重新交给默认焦点逻辑。松开才向播放器提交一次跳转，取消预览保留原位置和播放意图。只显示精简进度提示，不因第一次快进弹出完整按钮栏。

确认键播放/暂停；上键显示播控并回到进度操作，下键进入按钮栏，按钮栏左右移动焦点，上键返回进度操作。新增播放/暂停、音轨、字幕和右下角画质入口；0.5.1 将前三者改为 Media3 默认图标和按钮样式，原生点击/焦点导航，分辨率仍使用文字；画质按钮只显示实际输入的像素尺寸，如 `1920×1080`，权限、码率和回退说明仍放在设置及状态提示内。播放时空闲约 4 秒收起控件，通过确认键暂停时保留完整控件。

播放页返回键改为两次确认：首次收起播控/取消未提交的快进并提示，再在 2 秒内按返回退出；单次长按不作为两次返回。其他键或触摸操作、离开页面会取消退出确认。原生弹窗的返回仍先关闭弹窗。

音轨和字幕选择由自定义入口操作 Media3 选轨参数；不可解码的轨道禁选。生命周期退出会取消长按计时器、进度刷新及预览，并保留用户原有的播放/暂停意图。0.5.0 已编译部署，用户反馈当前运行没有问题；交互测试后续由用户手动进行。


0.5.1：底部播放/暂停、音轨及字幕复用 Media3 的图标资源与默认 selectable 按钮样式，使用原生点击和焦点移动；不再使用自绘实色按钮背景。右下角画质按钮保留实际分辨率文字。连续快进/快退在长按阈值后按实际经过时间积分：速度从 10 倍线性增加，每秒提升 10 倍，上限 120 倍（每秒最多推进或回退 2 分钟）；短按仍为 10 秒。预览期间不反复请求跳转，松开提交一次。双击返回的 2 秒退出确认保留。按照用户要求不自动操作电视验证，交互由用户手动验收；构建/安装记录见 `docs/validation/tv-controls-release.json`。


## B 站电影与账号迁移（0.6.0）

右上角账号按钮使用哔哩哔哩 App 扫码，在手机确认后保存到独立 AndroidKeyStore/AES-GCM 加密文件。可查看昵称、UID、会员状态，刷新登录或退出；会话不会通过 Intent、日志或备份传递，不读取旧包的私有账号文件。搜索先取得官方访客 Cookie；登录 Cookie 按域名/路径/HTTPS 隔离，不发给海报或媒体 CDN。

电影页上方是横向热播榜（官方近 3 日榜，最多 20 部），下方是全部内容（24 部/页，6 列），没有单片大海报或本地示例影片。排序、地区、风格、年份、付费类型由官方 condition 接口提供，选择后直接请求服务端，组合值与日期区间保持原样。筛选和翻页只更新全部内容，不改热播榜；片库分区复用全部内容，搜索只保留电影结果。

影片先请求 season 详情，由用户选择原版、配音版或其他正片，再通过 `ep_id` 请求 PGC 播放地址。DASH 将视频和 AAC 音轨以 SegmentBase 索引交给 Media3；默认优先 AVC、自动最高 1080P 级别，手动提供服务器实际可用档位，不能使用的档位置灰。服务器回退、试看片段和实际输入规格均按真实返回显示，不把请求成功当成完整授权。渐进式视频保留所有分段；与网盘共用同一播控、两秒内双击返回退出和本地续播存储。

Widevine 流使用设备自身 MediaDrm、官方 B 站许可证端点及服务证书，保留旧项目的 JSON provisioning 流程，由标准 Media3 DRM 会话处理安全解码。旧应用上的成功播放是历史依据，新版登录及加密影片仍由用户手动验收，未声称已在新版完成真机画面/声音确认。

长按快进/快退仍从 10 倍开始、每秒线性增加 10 倍，现在上限为 **600 倍（每秒 10 分钟）**。整数积分避免上限处浮点舍入越界；短按保持 10 秒，松开只提交一次跳转。

检查：`./build.sh :app:testDebugUnitTest :app:lintRelease` 执行发布构建和 14 项主机协议测试；`python3 scripts/verify_bili_api.py` 仅检查匿名接口，不读取账号或控制电视，9 项通过。发布安装记录见 `docs/validation/bilibili-release.json`，接口结果见 `docs/validation/bilibili-api.json`。不运行自动遥控器测试；扫码、实际播放、遥控器交互由用户手动确认。


## 交互与封面缓存（0.6.1）

右上角账号按钮向右保持原位，按确认仍正常打开账号。电影封面使用 8 MiB 解码内存缓存和 64 MiB 磁盘缓存，缓存成功的公开海报响应至少 7 天，保留服务端更长的缓存时间；断网时可复用旧缓存。磁盘缓存跨进程重启保留，客户端在进程内共享同一缓存目录，避免 Activity 重建导致多个缓存实例竞争。网络、TLS/磁盘初始化和图片解码均在后台；页面关闭仅取消自身图片请求。

画面/进度模式下，左右短按跳转 15 秒；长按阈值 400 ms，识别长按后按本次按住时长以固定 600 倍计算目标（每秒 10 分钟），不再逐渐加速，也不额外叠加短按的 15 秒。松开时采样最终时长并向播放器提交一次跳转，前进/后退均限制在影片时长内；底部按钮栏左右仍使用原生焦点移动。Media3 的标准 seek increments 同步为 15 秒。

获取播放地址时不显示全屏文字和按钮遮罩，直接显示 PlayerView 自带的居中 loading 动画；开始缓冲后由 Media3 原生缓冲状态接管，暂停状态下缓冲也会显示。解析期间不会打开空播控，失败后才显示错误和重试按钮。双击返回退出保持不变。

本机测试覆盖短按/长按目标、时长边界、溢出保护，以及关闭并重新打开磁盘缓存后、在测试 HTTP 服务已停止时仍能读取封面；失败响应不作为封面缓存。发布检查见 `docs/validation/launcher-0.6.1.json`。按照约定不运行电视自动交互测试。


## Home 后返回原播放器（0.6.2）

电影/网盘共用的原生播放器使用独立 `${applicationId}.playback` 任务，避免桌面 `singleTask` 在按 Home 时清除其上方的播放器 Activity。正常选片使用 NEW_TASK/CLEAR_TASK，替换上一个视频任务，只保留一个播放器。按 Home 仍进入电影首页，不改变桌面的默认焦点策略。

临时离开时播放器暂停，保留 Activity、ExoPlayer、位置与用户播放/暂停意图；停止进度定时任务并取消保持亮屏。返回前台不会重新运行首次获取地址，也不替换播放实例。在电影首页按返回键，通过 `ActivityManager.AppTask.moveToFront()` 将同一存活任务带回前台，不调用新的播放 Intent。其他分区的返回仍先执行原有导航，回到电影首页后再按返回可切回播放器。

若在获取地址时按 Home，允许该次请求完成，但后台准备的播放器始终暂停，直到用户返回才恢复原播放意图。主动暂停的影片在返回后仍暂停，长按预览暂时暂停不会覆盖原有意图。播放器内双击返回正式退出并清除恢复入口；手动另选影片会关闭旧任务。旧影视应用的独立播放器不属于此入口。

这是存活页面的恢复，不承诺在系统回收进程、应用更新或关闭任务后保留同一实例；没有存活任务时不会伪装成恢复并重新创建播放页。正常首次开播和服务端地址失效、解码回退、手动切换画质等已有路径仍可发起必要的解析。

23 项本机测试通过，其中 5 项检查 Home 往返不再次请求首次源、原先暂停保持暂停、后台异步解析不会出声、后台回退不覆盖播放意图、快进预览的意图恢复；静态检查无错误。APK 内已核对独立 taskAffinity。没有自动驱动电视，任务实际切换由用户手动确认；发布记录见 `docs/validation/launcher-0.6.2.json`。

实现依据：[Android 任务和返回栈](https://developer.android.com/guide/components/activities/tasks-and-back-stack)、[AppTask.moveToFront](https://developer.android.com/reference/android/app/ActivityManager.AppTask#moveToFront())。Android 9 的 [RecentTasks.getAppTasksList](https://github.com/aosp-mirror/platform_frameworks_base/blob/android-9.0.0_r1/services/core/java/com/android/server/am/RecentTasks.java) 按本应用身份列出任务，不通过最近任务界面的排除条件过滤。


## 短按菜单键返回播放器（0.6.3）

0.6.2 的首页返回键恢复播放器入口已移除，返回键恢复原有桌面导航。现在在桌面任一分区短按菜单键，会将同一存活播放器任务带回前台；没有存活播放器时不执行操作。按键松开后才触发，长按、重复事件、取消事件和离开桌面前未完成的按键不会触发恢复。播放器内部菜单键仍打开播放设置，双击返回退出仍保留。安装后先播放一次，再按 Home → 短按菜单测试；不运行自动遥控器测试。发布记录见 `docs/validation/launcher-0.6.3.json`。


## 本地播放记录（0.7.0）

统一记录新桌面原生播放器内的 B 站影视和夸克网盘资源。历史只保存来源引用：B 站保存账号、ep_id 和 season_id；夸克保存账号 ID、稳定账号身份、原始 fid 和原目录路径，另存标题、位置、时长、观看时间及试看/看完状态。没有保存 PlayableSource、生成的点播 URL、转码 URL、Cookie 或授权正文。记录位于应用私有 noBackupFilesDir，最多 200 条，同一来源/账号/文件合并更新、最近观看排在前面。

视频首帧产生后才进入可浏览历史，跳转、离开播放页和每 30 秒更新；打开失败的首次请求只保留原有匿名进度，不新增历史。存储使用 AtomicFile，进度/历史共用串行后台 IO，与慢网络解析分开，先保存当前进度再读取历史页，避免主线程 IO 和写入交错。夸克账号仓库也以跨实例锁保护读取与更新。原有匿名哈希进度继续读取、按需迁移，但无法从中反推出此前的标题和来源，因此不会伪造旧历史；可浏览记录从本版之后的实际播放开始积累。

桌面短按菜单：有存活播放器时切回同一任务，没有则打开历史页。播放器内短按菜单：打开历史页，原播放器自动暂停并保留；历史页按返回或短按菜单关闭，恢复原页面和播放/暂停意图。桌面返回键保持原导航，播放器双击返回仍正式退出；画质、音轨和字幕仍可从底部按钮进入。

选择历史条目时，若是当前尚未结束的视频，直接恢复保留的实例；其他情况从原始 ID 重新解析地址，并从保存位置续播，看完的条目从头播放。B 站使用当前登录账号的实际播放权限，账号变化时在列表提示；不会使用旧会话凭据。夸克必须匹配原账号，删除账号后条目显示不可用，重新添加同一账号可按稳定身份恢复，不能误用其他账号的同名文件。历史页提供清空本地记录/续播进度，不移除账号。

37 项本机测试通过，包括来源 JSON 往返、来源字段白名单、拒绝将播放 URL 当作 fid/ep_id/路径、旧匿名进度迁移、重命名去重、同账号重新添加、账号隔离、200 条上限、短片完成状态、刷新时保留已知时长，以及共享菜单短按识别。既有 Android 检查代码已编译兼容，但没有安装或运行设备测试。发布及安装记录见 `docs/validation/launcher-0.7.0.json`；交互由用户手动验证。


## 小米三条杠实体菜单键（0.7.1）

已被动捕获本机 MiTV-ASTP0 的小米蓝牙遥控器三条杠按键：底层扫描码 127 / KEY_COMPOSE / HID 0x00070065，系统映射仍为 Android MENU=82。应用实际收到的是 scan=0、DOWN 和 UP 都带 canceled 标记且时间差为 0 的系统转发事件。0.7.0 的正常短按过滤因该标记拒绝触发；并非用户按错或真正取消。

对照 `old/app/baseline/project.zip` 中旧版 MainActivity.onKeyDown：MENU=82 在 ACTION_DOWN 发布 keyMenuPress，视频列表据此刷新；旧版 MyPlayerView 也在 ACTION_DOWN 处理菜单键打开设置，没有用取消标记过滤。新版对 MiTV 这一实测转发形式沿用按下触发，UP 不再触发；其他正常 MENU 仍按松开/长按/取消规则判断。进程内共享 250 ms 去重，避免重复转发跨页面打开后立即关闭。保留普通 Android MENU，并为实测 2717:32b8 遥控器的物理扫描码提供兼容，不修改系统 keylayout、系统权限或默认桌面。

菜单入口行为仍为桌面有播放器时切回原任务，否则打开历史；播放器内打开历史，历史内关闭页面。仅记录匹配菜单事件的数值元数据用于核对，无键入内容、蓝牙地址、文件名或播放 URL。42 项本机测试通过，包括 MiTV 转发识别、真实取消区分、跨页面去重、其他按键不改映射；物理遥控器验证由用户手动按键，工具只读取事件，不注入按键。结果见 `docs/validation/launcher-0.7.1.json`。

0.7.1 实体按键验证：用户已确认在桌面正常单击三条杠键可打开历史记录。应用日志确认 MiTV 代理 ACTION_DOWN 被接受，后续取消/松开事件不重复触发，历史窗口保持打开；全过程由用户手动按键，无自动注入。


## 两次 Home 的桌面状态（0.7.2）

从播放器、历史或其他 Activity 按 Home 返回存活桌面时，不再调用 showMovies 重建页面；保留当前分区、网盘账号/目录、电影筛选/页码、搜索、横向/纵向滚动位置和原焦点。离开前在内存中保存焦点视图、祖先滚动坐标和 ListView 选中项/视口，返回时恢复，不访问磁盘、不重新加载目录，也不因默认列表选中逻辑改变原视口。

桌面已在前台时再按 Home，回到电影页顶部的初始焦点和热播带开头；不把播放器退出，也不改菜单键和播放历史的行为。冷启动仍显示默认桌面，本轮不承诺在进程已被系统回收后恢复已销毁的页面。

根据 [Activity.onNewIntent 生命周期](https://developer.android.com/reference/android/app/Activity#onNewIntent(android.content.Intent))，前台 Home intent 本身也会临时触发 onPause，因此不把 onPause 当作离开桌面。真正停止或显式启动其他 Activity/抬起播放器任务时标记离开，下一次恢复只还原状态；若启动失败则恢复原前台标记，避免下一次 Home 被误判。

48 项本机测试通过，新增 6 项覆盖后台返回/前台归位、临时暂停、onStop 前的快速返回、恢复前重复 intent、正常返回及失败启动、冷启动。没有自动注入 Home 或其他按键；真机交互由用户手动验证。发布记录见 `docs/validation/launcher-0.7.2.json`。


## 电视剧、纪录片、综艺（0.8.0）

顶部顺序为「电影、电视剧、纪录片、综艺、视频、网盘」，移除独立「片库」入口。四个 B 站影视分区共用 `bili/BiliCatalogPane.kt` 的电影布局，分别读取各自的热播榜、全部内容、筛选项和分页；按需创建页面，各自保留筛选和页码、滚动位置。确认切换分区后导航焦点保留，下键进入内容，上键返回该分区 Tab。

B 站 PGC 分类值为电影 2、电视剧 5、纪录片 3、综艺 7；筛选字段由接口返回，纪录片的出品方等专有筛选直接展示。右侧搜索使用当前影视分类，视频、网盘和应用页则默认搜索电影。搜索接口的分页涵盖混合影视类别，每页只展示当前分类，不将混合类别总数显示为该分类总量；空页仍允许翻至下一页。

点击剧集共用现有 B 站权限校验、Media3 播放器与原始季/集 ID 播放记录。新分区不再跳转旧应用。Home 两次行为和实体菜单键逻辑保持现有实现。已完成匿名接口 28 项检查及本机测试；真机 UI、登录权限和播放由用户手动验证，不注入遥控器按键。

验证记录：`docs/validation/bilibili-categories-api.json`、`docs/validation/launcher-0.8.0.json`。


## 普通视频与短视频模式（0.9.0）

点击顶部「视频」直接打开共用 `PlaybackActivity` 的短视频模式，移除旧应用中转页；如果该模式仍保留在后台，则回到现有实例。Home 返回桌面时保留进入前的桌面页和焦点，再按 Home 仍按原有逻辑归位。当前使用 B 站公开热门视频流，普通视频走 avid/cid 播放接口，登录时按当前账号权限请求；与电影的 PGC ep_id 接口分开解析，共用 Media3、AVC/AAC DASH 和播放器生命周期。

- 下键 / 媒体下一首切换下一条，上键 / 媒体上一首返回上一条；到第一条时向上保持原位，忽略长按连发。返回上一条从头播放。
- 确认键暂停 / 继续，左右键不唤出控件。播放结束自动进入下一条。双击返回退出，菜单键沿用历史记录入口。
- 播放时隐藏标题、进度条、画质与音轨按钮、缓冲动画和错误遮罩；失败时仅短暂提示如何切换或重试，保留退出确认提示。竖屏视频按比例显示，不裁切填满电视。
- 提前分页加载接下来的列表，缓存队列只在内存中保留当前、至多 20 条上一页引用和待播列表；切换取消旧解析，并用请求代次丢弃过期结果，同一时刻只有一个解码播放器。
- **不写入播放记录、不读写续播进度、不保存短视频位置或画质偏好。** 除播放器入口保护外，存储层也拒绝保存 `bilibili_video` 来源；电影与网盘的记录不变。

验证包括 5 项新增本机测试（列表过滤、上下导航、边界与队列裁剪、禁止历史/进度写入、原始 ID 校验），以及匿名热门列表、3 部普通视频 AVC/AAC 播放数据和 CDN 首段/跨段 Range 读取。没有自动操作电视按键；登录后的真实播放和遥控器体验由用户手动验证。记录见 `docs/validation/bilibili-videos-api.json` 和 `docs/validation/launcher-0.9.0.json`。


## 樱花动漫（0.10.0）

新增顶部「樱花动漫」，从 https://yhdm.one/ 的公开 HTML、搜索及 `/_get_plays/节目ID/集ID` 数据加载原生目录与剧集；不嵌入 WebView，不执行站点脚本。提供最新更新、全部、日本、国产、欧美分类、分页和右上角动漫搜索。封面使用独立缓存和站点域名限制。

点击剧集进入现有 Media3 播放器。公开 HLS 线路的播放列表、子列表和少量分片由至多 **6 路**并发探测，优先使用第一个有效响应，随后取消未完成探测；不会同时创建多个视频解码器。手动选择线路时先检测所选线路，不可用再尝试其他线路。原解析接口不提供稳定可用性或明确分辨率档位，右下角仍显示实际分辨率，点击选择「播放线路」，不把线路名当成画质。

播放失败自动尝试本次尚未失败的其他线路，保留当前播放位置；线路全部失败时停止回退，显示重试或返回入口。站点部分线路实测返回 404、403 或连接失败；接入不意味着每部动漫、每条线路均能播放。没有破解加密或绕过权限。

樱花动漫保存节目 ID、集 ID 和本机进度，重新播放时解析新地址；相同的 ep1 在不同节目中使用不同记录键，记录不含 m3u8/分片地址。短视频模式仍不保存记录。

先在本机电视通过独立 `.checks` 包静音离屏验证：两条线路均成功首帧、音频输出、1920×1080 AVC/AAC，并在跳至第 120 秒后恢复 READY；没有注入遥控器按键或打开测试 Activity。之后移除测试包，默认 Home 保持原样。测试期间前台页面有变化，记录保留这一事实，不把它作为可见 UI 冒烟通过的证据。目录、搜索和正式解析器另外在原生进程检查，界面交互仍由用户手动测试。

构建验证工具：`./gradlew -PcheckRunner=com.laoda.launcher.sakura.SakuraPlaybackChecks :app:assembleDebug :app:assembleDebugAndroidTest`。验证器支持 `-e mode resolver`（只验证目录/搜索/选集和并发解析），或默认的静音离屏媒体探测。不能把 `.checks` 包设为默认 Home；调试清单已删除 Home 入口。

记录：`docs/validation/sakura-playback-probe.json`、`docs/validation/sakura-resolver-probe.json`、`docs/validation/launcher-0.10.0.json`。HTML 使用 [jsoup 1.24.1](https://jsoup.org/download) 解析，Android 兼容支持来自 Google `desugar_jdk_libs_nio:2.1.5`。

## 0.10.1 名称与短视频预加载

首页左上角与系统应用名统一为「牢大电视」，首页引用同一 `app_name` 资源。包名 `com.ts.launcher`、namespace、签名和数据目录保持原样，使用覆盖安装。

短视频沿用共用播放页面与 Media3 内核，复用单个 ExoPlayer。当前视频首帧输出后，提前解析下一条的真实地址，用 DefaultPreloadManager 缓冲其开头 3 秒的音视频样本，预加载缓冲预算 4 MiB、当前播放器预算 12 MiB；不创建第二个播放器或解码器。切换时直接接管预加载 MediaSource，未完成的地址请求也随下一条提升为当前条继续，不重复获取。

快速上下切换会取消过期任务，最多持有当前和下一条。按 Home 离开会取消并释放下一条，返回播放器后恢复预加载。预取失败或地址超过 2 分钟时按需重新解析；网络拒绝或断连会尝试重新解析一次。短视频仍不写播放记录或进度。

预加载不能保证网络不佳或连续快速切换时完全无等待。构建及单元测试验证不代表已完成电视上的切换延迟实测，交互验证由用户手动完成。预加载使用 [Media3 官方机制](https://developer.android.com/media/media3/exoplayer/preloading-media/preloadmanager/create)。

## 应用设计资料

[影音首页探索预览与设计资料](docs/design/README.md)按应用独立维护，通用设计语言不规定本应用的导航和业务布局。
