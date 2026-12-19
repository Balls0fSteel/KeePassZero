// swift-tools-version: 6.2
// KPZPlatform: operating-system services for the Apple apps (files, bookmarks, keychain and
// Secure Enclave, lock triggers, clipboard, screen capture, settings). It holds no format
// or crypto logic and does not import KPZCore (ARCHITECTURE.md, Apple side).

import PackageDescription

let package = Package(
    name: "KPZPlatform",
    platforms: [.macOS(.v26), .iOS(.v26)],
    products: [
        .library(name: "KPZPlatform", targets: ["KPZPlatform"])
    ],
    targets: [
        .target(
            name: "KPZPlatform",
            linkerSettings: [.linkedFramework("IOKit", .when(platforms: [.macOS]))]
        ),
        .testTarget(
            name: "KPZPlatformTests",
            dependencies: ["KPZPlatform"]
        ),
    ],
    swiftLanguageModes: [.v6]
)
