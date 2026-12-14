// swift-tools-version:5.9
//
// Swift Package Manager manifest for WebTransport.
//
// The XCFramework is bundled in the Swift release archive.
// Run `just test-swift` from the repository root to test an isolated host package
// without a published release or changes to this release manifest.

import PackageDescription

let package = Package(
    name: "WebTransport",
    platforms: [
        .iOS(.v16),
        .macOS(.v12),
    ],
    products: [
        .library(name: "WebTransport", targets: ["WebTransport"]),
    ],
    targets: [
        .target(
            name: "WebTransport",
            dependencies: ["WebTransportFFI"],
            path: "Sources/WebTransport"
        ),
        .target(name: "WebTransportFFI", dependencies: ["web_transportFFI"]),
        .binaryTarget(name: "web_transportFFI", path: "WebTransportFFI.xcframework"),
        .testTarget(
            name: "WebTransportTests",
            dependencies: ["WebTransport"],
            path: "Tests/WebTransportTests"
        ),
    ]
)
