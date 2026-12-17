// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "LaodaCore",
    platforms: [.iOS(.v17), .macOS("15.0")],
    products: [.library(name: "LaodaCore", targets: ["LaodaCore"])],
    targets: [
        .target(name: "LaodaCore"),
        .testTarget(name: "LaodaCoreTests", dependencies: ["LaodaCore"])
    ]
)

