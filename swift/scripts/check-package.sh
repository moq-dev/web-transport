#!/usr/bin/env bash
set -euo pipefail

# Build an external consumer so only the public product and its re-exports are visible.
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/Dependency" "$stage/Sources/Consumer"
tar -xzf "${1:?expected Swift package archive}" -C "$stage/Dependency" --strip-components=1
cat > "$stage/Package.swift" <<'SWIFT'
// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "Consumer",
    platforms: [.macOS(.v12), .iOS(.v16)],
    dependencies: [.package(path: "Dependency")],
    targets: [
        .executableTarget(name: "Consumer", dependencies: [
            .product(name: "WebTransport", package: "Dependency"),
        ]),
    ]
)
SWIFT
cat > "$stage/Sources/Consumer/main.swift" <<'SWIFT'
import WebTransport

print(Client.self)
SWIFT
# Use the SDK paired with Xcode even inside the Nix dev shell.
if [[ ${DEVELOPER_DIR:-} == /nix/store/* ]]; then
    unset DEVELOPER_DIR SDKROOT MACOSX_DEPLOYMENT_TARGET
    export PATH="/usr/bin:$PATH"
fi
swift build --package-path "$stage"
ios_sdk=$(xcrun --sdk iphoneos --show-sdk-path)
swift build --package-path "$stage" --triple arm64-apple-ios16.0 --sdk "$ios_sdk"
