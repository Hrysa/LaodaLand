// swift-tools-version: 6.0
import PackageDescription

// 在 Mac 上测试真实 App 状态逻辑；iPhone UI 仍由 Xcode 工程构建。
let package = Package(
    name: "LaodaRemoteState",
    platforms: [.iOS(.v17), .macOS("15.0")],
    dependencies: [.package(path: "Core")],
    targets: [
        .target(name: "LaodaRemoteState", dependencies: [.product(name: "LaodaCore", package: "Core")],
                path: "Sources", exclude: ["ContentView.swift", "LaodaKuaipaoApp.swift", "TVRemoteView.swift", "TVDesktopView.swift", "DesktopQRScanner.swift", "XiaomiHomeView.swift", "XiaomiLoginView.swift", "XiaomiAppAuthorization.swift", "MiotDashboardView.swift", "SystemVoiceRecognizer.swift", "AgentView.swift"],
                sources: ["TVRemoteStore.swift", "TVDesktopModel.swift", "HubStore.swift", "HubDiscovery.swift", "MiotDeviceStore.swift", "VoiceInputStore.swift"]),
        .testTarget(name: "LaodaRemoteStateTests", dependencies: ["LaodaRemoteState", .product(name: "LaodaCore", package: "Core")], path: "StateTests")
    ]
)
