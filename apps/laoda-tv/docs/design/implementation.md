# 牢大电视 · 原生实现

[应用源码](../../app/src/main/kotlin/com/laoda/launcher/)使用 Android Views。交互与安装见[应用说明](../../README.md)，视觉规则见[共享设计语言](../../../../docs/design/README.md)。HTML 探索原型不代表原生页面。

| 区域 | 源码入口 | 检查重点 |
| --- | --- | --- |
| 桌面 | `HomeActivity.kt`、`DesktopFocus.kt`、`HomeNavigation.kt` | 移动焦点不切页，确认后焦点留在导航；返回存活桌面与再次按 Home 的行为不同 |
| 系统集成 | `DefaultHomeSetup.kt`、`AppCatalog.kt` | 保留用户选择的默认桌面，打开全部应用时再加载列表 |
| 内容与账号 | `bili/`、`cloud/`、`sakura/` | 权限、登录取消、空目录、线路失败和重试 |
| 播放 | `playback/` | 按键与焦点、暂停恢复、续播、短视频预加载与任务取消 |
| 手机配对 | `companion/` | 证书指纹、解除配对、播放会话切换 |

## 短视频预加载

短视频沿用共用播放页面与 Media3 内核，复用单个 ExoPlayer。当前视频首帧输出后，提前解析下一条的真实地址，用 DefaultPreloadManager 缓冲其开头 3 秒的音视频样本，预加载缓冲预算 4 MiB、当前播放器预算 12 MiB；不创建第二个播放器或解码器。切换时直接接管预加载 MediaSource，未完成的地址请求也随下一条提升为当前条继续，不重复获取。

快速上下切换会取消过期任务，最多持有当前和下一条。按 Home 离开会取消并释放下一条，返回播放器后恢复预加载。预取失败或地址超过 2 分钟时按需重新解析；网络拒绝或断连会尝试重新解析一次。短视频仍不写播放记录或进度。
