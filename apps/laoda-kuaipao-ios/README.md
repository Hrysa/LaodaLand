# 牢大快跑 · iPhone

原生 iOS 17+ / Swift 6 应用，包含家庭、电视、遥控器、Agent 和设置。家庭已接入中枢的米家登录、家庭与房间列表和动态设备控制。Agent 支持语音和文字、设备查询和灯光操作确认。

「电视」页通过牢大桌面浏览电影、电视剧、纪录片、综艺、樱花动漫、短视频和网盘。首次使用时，在电视打开「桌面设置 → 手机遥控与点播」，用手机「电视 → 扫码配对」扫描。两端要在同一局域网，手机继续使用遥控器里的电视地址。点选单集视频会在电视直接播放，多集内容先选剧集。手机播放器可查看进度、播放、暂停、拖动进度及结束播放，并调整电视当前片源可用的音轨、字幕、画质或线路和倍速。「遥控器」页继续提供原有方向键和音量控制。

用 Xcode 16+ 打开 `LaodaKuaipao.xcodeproj`，选择 `LaodaKuaipao` Scheme。只依赖本地 Swift Package `Core/` 和 Apple 系统框架，无需 XcodeGen 或第三方包下载。真机签名需选择自己的开发团队，Bundle ID 为 `com.laoda.kuaipao.ios`，显示名为「牢大快跑」。

`Core/` 包含 Sendable 模型与 actor 网络客户端，URLSession 使用 async/await，界面状态使用 `@Observable` 与 `@MainActor`。地址和家庭选择存入 UserDefaults；米家令牌仅保存在中枢，不下发到手机。

## 构建与连接

在仓库根目录执行 `node make.mjs ios-core-test ios-state-test`。真机安装见[下文](#usb-真机安装)。

允许本地网络访问。按[家庭模块](../laoda-hub/README.md#家庭模块)启动手机接口；只运行 `node make.mjs hub` 不会自动开放该接口。两端需在同一可信网络，使用 Bonjour 发现或在设置中填写中枢的局域网 IP 或 `.local` 主机名。`localhost` 仅适用于连接本机的模拟器。

- 演示：在仓库根目录执行 `LAODA_AGENT=demo node make.mjs hub`，在「设置 → 扫码配对中枢」扫描生成的 `pair.svg`，使用模拟灯验证确认和取消。
- 米家控制：改用 `LAODA_AGENT=local node make.mjs hub`，按该模式的二维码配对，登录米家并选择家庭。核对目标设备后再确认操作。
- 非执行模式：需显式设置 `LAODA_BIND`，Agent 只确认送达。此时家庭接口为无认证 HTTP，不要在不可信网络开放。

## 米家家庭

「家庭 → 登录米家」优先尝试跳转米家 App；无法打开时使用临时 WebKit 登录页面。跳转协议由原生 Swift 实现，没有嵌入旧 MiOAuth 二进制 SDK。原生回调与网页回调均校验中枢提供的 state 和回调地址，再把授权码提交给中枢交换令牌。网页回调在导航前拦截，因此 App 登录无需把 `homeassistant.local:8123` 解析到本机。

登录后可切换家庭、按房间浏览设备，按 MIoT Spec 显示只读属性、开关、枚举、数值滑条和动作参数。写入成功后读回状态；失败不自动重放。尚未接入 MQTT 推送，设备页支持手动刷新。

设备页按标准 MIoT 设备、服务和属性名称生成主要控制界面，不绑定某个型号或固定 siid/piid。类型包含灯、温控、风扇/新风、净化器、加湿/除湿、窗帘/升降、扫地机、开关/插座、传感器、宠物饮水、喂食器、摄像机、音箱、电视、路由器和热水设备。实际展示由设备提供的能力决定。

- 主要状态使用大号读数，其余读数集中在状态卡片；匹配到唯一且可读取的主电源时提供大号电源按钮。
- 常用设置按类型整合；多路灯或开关保持独立。屏幕和指示灯的开关不会误认为主设备电源。
- 扫地机展示清扫/回充等已提供的动作，喂食器的出粮按钮先打开参数表单；动作参数范围和顺序遵循实际能力定义。
- 灯具提供亮度、色温和 RGB 选色入口（设备支持时）。颜色确认后才发送，不在调色过程中排队发送请求。
- 优先使用设备能力定义内的中文 comment，保留“感应出水”等型号语义；缺少中文时使用通用翻译和原文。
- 未纳入主要页面的属性和动作保留在“更多设置”；未知或不满足匹配条件的设备继续使用完整通用列表。摄像机视频和扫地机地图尚未接入。

## 语音与文字指令

仅在中枢启用 `responses` 模式时显示模型设置。配对后从中枢读取可用模型，按中枢地址保存本机选择；模型提供商凭据由中枢管理。

在 Agent 页按住「按住说话」录音，松开后离线识别并向当前中枢发送文字；手指移出按钮取消。按下后先开启麦克风采集，再在后台准备中文识别资源，录音不等待识别模型加载。松手立即停止采集；资源尚未就绪时只在识别阶段等待，保留已经录好的声音。首次麦克风授权期间松手会取消，不会在松手后启动录音。录音最多 60 秒，离开页面、切换中枢、锁屏或音频中断会取消；识别失败不会提交，发送失败保留文字供手动重试，不会自动重复提交。

已授权麦克风后，进入 Agent 页预热音频会话和引擎，按住时才安装音频采集回调并启动引擎；松手停止采集，保留空闲引擎供下一次按住复用。离开 Agent 页、锁屏或进入后台会释放预热资源。按钮按下直接显示「松开发送」，不显示开麦加载状态。


iOS 26+ 使用系统 SpeechAnalyzer / SpeechTranscriber，较早系统使用仅限本机的 SFSpeechRecognizer。AVAudioEngine 按麦克风原生格式采集，结束时先关闭并完成音频文件写入，再进行识别。录音只存放在 App 私有临时目录，识别结束或取消即删除，音频不会上传中枢。首次使用可能需要系统下载中文识别资源；资源已存在时不会提示下载。

语音实机测试前必须停止 Device Hub 的 View Screen 会话，并直接在手机上操作。Apple 明确说明远程查看实机时麦克风不可用，普通录音 App 可能采集到静音；不能用这个环境判断语音识别是否正常。见 [Apple Device Hub 文档](https://developer.apple.com/documentation/xcode/interacting-with-your-app-in-device-hub)。

断线恢复时查询原任务，不重复提交。

## 小米电视遥控

[电视点播配对](../laoda-tv/README.md#手机同步与点播)与中枢配对相互独立。小米遥控不需要中枢或 ADB，在遥控页填写实际电视地址。电源键只发送切换指令，不能保证唤醒待机电视。

点击音量图标弹出独立竖向音量条，采用圆角轨道、底部白色填充和扬声器图标；上滑增大、下滑减小，拖动时实时发送最新目标并读回电视实际音量，点外部收起。在 iPhone 上也保持小型弹层，不转为底部大面板。VoiceOver 支持上下调整；暂时读不到音量时给出提示和音量加减备用操作。电视音量仍使用既有 9093 协议，方向、主页、返回及菜单继续走 6091。

- **6091 TCP MiLink**：方向、确定、返回、主页、菜单、电源。发送 DOWN/UP 并匹配两次 ACK，最多四个在途/排队按键。空闲 4 秒后重建，避免累积心跳。
- 读到音量时，按钮与滑条通过 9093 设置目标值；读不到时使用 6091 音量加减键。拖动每 40 毫秒合并最新目标，只允许一个设置在途，成功后查询实际值，避免旧目标堆积。空闲每 3 秒同步；退出页面或进入后台取消后续操作。

仅在允许操作实体电视时，从仓库根目录运行以下测试；会调整并尝试恢复音量，发送左右按键。

```sh
LAODA_TV_VOLUME_HOST=电视局域网IP swift test --package-path apps/laoda-kuaipao-ios/Core
```

## USB 真机安装

首次安装前，在 Xcode 的 Apple Accounts 登录自己的 Apple 账户，并在应用目标的 Signing & Capabilities 选择 Personal Team。手机需要信任此电脑，并开启「设置 → 隐私与安全性 → 开发者模式」，按提示重启后确认开启。安装成功后，若启动被提示开发者未受信任，在「设置 → 通用 → VPN 与设备管理」手动信任本次使用的个人开发者证书，再启动应用。

```sh
# 在 apps/laoda-kuaipao-ios/ 执行；先通过列表确认自己的设备 ID。
xcrun devicectl list devices
export LAODA_IOS_DEVICE=你的设备ID
xcodebuild -project LaodaKuaipao.xcodeproj -scheme LaodaKuaipao \
  -configuration Debug -destination "id=$LAODA_IOS_DEVICE" \
  -derivedDataPath build/ios \
  -allowProvisioningUpdates -allowProvisioningDeviceRegistration build
xcrun devicectl device install app --device "$LAODA_IOS_DEVICE" \
  build/ios/Build/Products/Debug-iphoneos/LaodaKuaipao.app
xcrun devicectl device process launch --device "$LAODA_IOS_DEVICE" com.laoda.kuaipao.ios
```

个人开发签名的有效期由 Apple 下发的描述文件决定；到期后重新签名安装。手机上的中枢地址需要使用中枢的局域网地址。
