# 牢大电视

Android TV 原生桌面，使用 Kotlin、Android Views 和 Media3。默认小米兼容包名为 `com.ts.launcher`，通用包名与源码 namespace 为 `com.laoda.launcher`。以下命令除特别说明外在 `apps/laoda-tv/` 执行。

## 构建与安装

准备 JDK 17、Android SDK、Python 3 和本地 `.signing/launcher.p12`、`.signing/launcher.password`。版本、SDK 和签名要求以[应用构建配置](app/build.gradle.kts)为准。不要替换既有签名或提交凭据。

```sh
# 只打包并检查，不安装
LAODA_INSTALL_TV=0 ./build.sh :app:testDebugUnitTest :app:lintRelease
# 通用版本
./build.sh -PlauncherTarget=standard
# 确认目标电视后，构建小米版并通过 ADB 覆盖安装
ADB_SERIAL=电视地址:5555 ./build.sh
```

**小米版 `./build.sh` 默认会安装到电视。** 只检查构建也可在仓库根目录运行 `node make.mjs tv-test`。输出位于 `dist/`，包括版本化 APK、`laoda-launcher.apk` 和 `apk-info.json`。安装失败不代表 APK 没有生成；检查脚本退出状态和设备版本。

交付默认包含编译并安装到当前电视；只有用户明确要求不编译或不部署时才跳过对应步骤。交互验证由用户手动进行，除非用户明确要求，不运行自动遥控器测试。安装保留现有签名、账号数据和用户手动选择的默认桌面。

### 设置与恢复默认桌面

`com.ts.launcher` 是其他软件使用的包名，本项目只将它用于此电视上的本地兼容安装，不代表我们拥有该包名；不能与同包名的其他桌面共存。小米云控或固件升级可能改变接受规则，升级后需要重新检查 Home 行为。

安装后在「牢大电视 → 设置 → 设为默认桌面」中打开系统弹窗，点击「始终」。日常安装和验证无需再运行 `set-home-activity`，避免覆盖用户的手动确认结果。

恢复系统桌面：`scripts/restore_xiaomi_home.sh`，将系统桌面包恢复到默认启用状态并设回默认 Home，无需重新安装系统应用或修改无障碍权限。

## 导航与播放

顶部包含电影、电视剧、纪录片、综艺、樱花动漫、视频、网盘。方向键移动焦点，确认切换分区，下键进入内容。全部应用与小米桌面入口在设置中。

- Home：从播放器回到仍存活的桌面时保留原分区、滚动和焦点；桌面在前台时再按一次回到电影页顶部。进程被系统回收后不保证恢复。
- 菜单：桌面有存活播放器时切回播放器，否则打开历史。播放器中按菜单打开历史，返回或再按菜单关闭。
- 常规播放：确认暂停或继续，上键显示进度，下键进入按钮栏。画面或进度模式中左右短按跳转 15 秒，长按连续预览，松开提交。音轨、字幕和画质取决于片源。
- 返回：弹窗优先关闭；有续播提示时可选从头播放。播放中先收起控件，连续两次返回退出。临时离开暂停播放，不在后台播放。

### 账号与内容来源

电影、电视剧、纪录片和综艺使用 B 站目录和搜索。选集后按账号权限播放；服务端只提供试看时标注试看。Widevine 内容依赖设备和服务授权。

右上角账号按钮使用哔哩哔哩 App 扫码，在手机确认后保存到独立 AndroidKeyStore/AES-GCM 加密文件。可查看昵称、UID、会员状态，刷新登录或退出；会话不会通过 Intent、日志或备份传递，不读取旧包的私有账号文件。搜索先取得官方访客 Cookie；登录 Cookie 按域名/路径/HTTPS 隔离，不发给海报或媒体 CDN。

在电视选择「添加网盘账号 → 夸克网盘」后，使用夸克 App 扫码并在手机确认。二维码在本机生成，票据交换和目录请求仅访问夸克 HTTPS 域名，没有第三方登录中转服务。二维码支持刷新/取消，关闭弹窗、切换页面或离开桌面即停止扫码轮询。登录后由夸克返回的会话 Cookie 使用 AndroidKeyStore AES-GCM 加密，保存在 `noBackupFilesDir`，不输出凭据日志；重新安装时须保留应用数据和签名，卸载会删除这些本机账号。

网盘支持多账号管理、文件夹浏览和在线播放。账号管理在网盘根页，重新进入文件夹会重新请求目录。无需 WebDAV；不提供远程删除或文件下载。画质菜单以账号实际可用的转码档位或原画为准；链接失效时尝试保留位置重新解析。

樱花动漫使用公开目录和剧集信息。播放器中的线路选择不代表画质档位。线路失败时会尝试其他可用线路，全部失败则提示重试或返回。

### 本地记录与短视频

B 站影视、网盘和动漫按来源保存本地记录。首帧后才加入历史，跳转、离开及播放期间定期更新，最多 200 条。记录包含识别资源所需的信息、标题与进度，不保存播放链接或登录凭据。重新播放时重新解析地址。网盘提供稳定账号标识时，续播只读取该标识对应的进度，不迁移或覆盖曾按本地账号 ID 保存的进度。

视频分区播放 B 站热门普通视频。上下切换，确认暂停或继续，左右短按跳转 5 秒；播放结束自动进入下一条。短视频不写历史或续播进度。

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

## 设备验证

`python3 scripts/verify_tv.py` 可执行当前构建的真机 UI 冒烟检查；它安装新应用但不授予无障碍权限、不重写默认 Home。`python3 scripts/test_native_home.py --installed` 可检查原生 HOME 解析和三处按键返回，默认也不重写首选项；其历史诊断参数 `--configure-home`、`--disable-stock` 不用于日常安装。

构建验证工具：`./gradlew -PcheckRunner=com.laoda.launcher.sakura.SakuraPlaybackChecks :app:assembleDebug :app:assembleDebugAndroidTest`。验证器支持 `-e mode resolver`（只验证目录/搜索/选集和并发解析），或默认的静音离屏媒体探测。不能把 `.checks` 包设为默认 Home；调试清单已删除 Home 入口。

只在明确允许操作设备后运行真机脚本。构建通过不等同于真机验证。界面实现与原型见[设计资料](docs/design/README.md)。
