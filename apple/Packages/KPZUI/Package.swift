// swift-tools-version: 6.2
// KPZUI: SwiftUI views and their models, shared by the Mac app and later iPhone and iPad.
// Models talk to KPZCore (the Rust core) and KPZPlatform (OS services); views only to models.

import PackageDescription

let package = Package(
    name: "KPZUI",
    platforms: [.macOS(.v26), .iOS(.v26)],
    products: [
        .library(name: "KPZUI", targets: ["KPZUI"])
    ],
    dependencies: [
        .package(path: "../KPZCore"),
        .package(path: "../KPZPlatform"),
    ],
    targets: [
        .target(
            name: "KPZUI",
            dependencies: [
                .product(name: "KPZCore", package: "KPZCore"),
                .product(name: "KPZPlatform", package: "KPZPlatform"),
            ],
            resources: [.process("Resources")]
        ),
        .testTarget(
            name: "KPZUITests",
            dependencies: ["KPZUI"]
        ),
    ],
    swiftLanguageModes: [.v6]
)
