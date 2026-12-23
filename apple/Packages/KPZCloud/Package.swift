// swift-tools-version: 6.2
// KPZCloud: the only Swift code that opens network connections (D39). OneDrive, Dropbox and
// Google Drive for the iPhone app and its AutoFill extension. The Mac app does not link it.

import PackageDescription

let package = Package(
    name: "KPZCloud",
    platforms: [.macOS(.v26), .iOS(.v26)],
    products: [
        .library(name: "KPZCloud", targets: ["KPZCloud"])
    ],
    dependencies: [
        .package(path: "../KPZPlatform")
    ],
    targets: [
        .target(
            name: "KPZCloud",
            dependencies: [.product(name: "KPZPlatform", package: "KPZPlatform")]
        ),
        .testTarget(name: "KPZCloudTests", dependencies: ["KPZCloud"]),
    ],
    swiftLanguageModes: [.v6]
)
