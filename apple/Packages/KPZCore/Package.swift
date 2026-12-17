// swift-tools-version: 6.2
// KPZCore: the Rust core (kpz-ffi, D7) for the Apple apps. The XCFramework and the
// generated bindings come from tools/build-xcframework.sh and are not tracked.

import PackageDescription

let package = Package(
    name: "KPZCore",
    platforms: [.macOS(.v26), .iOS(.v26)],
    products: [
        .library(name: "KPZCore", targets: ["KPZCore"])
    ],
    targets: [
        .binaryTarget(name: "KPZCoreFFI", path: "KPZCoreFFI.xcframework"),
        .target(
            name: "KPZCore",
            dependencies: ["KPZCoreFFI"]
        ),
        .testTarget(
            name: "KPZCoreTests",
            dependencies: ["KPZCore"]
        ),
    ],
    swiftLanguageModes: [.v6]
)
