// swift-tools-version:5.10
//
// Manifest-only activation of the iOS Swift package.
// Contract: docs/architecture/ios-package-swift-manifest-only-activation-validation-contract.md
//
// NetworkCorePacketTunnel is reserved for the Network Extension gate and is intentionally not declared here.
// Swift sources are enabled by the later Swift source gate, under Sources/ and Tests/ only.
import PackageDescription

let package = Package(
    name: "NetworkCoreIOS",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
    ],
    products: [
        // NetworkCoreApp is compiled directly by the XcodeGen app target, so it is not a product.
        .library(name: "NetworkCoreIOS", targets: ["NetworkCoreBridge"]),
        // The shared layer (crates/client-view) for the apps only. NetworkCoreBridge must never depend on it: the
        // tunnel extensions and the widget link NetworkCoreBridge (.github/scripts/check-extension-isolation.sh).
        .library(name: "NetworkCoreView", targets: ["NetworkCoreView"]),
        // The link to AI tools on a paired computer (crates/phone-link-ffi), for the iPhone app only, like
        // NetworkCoreView: it listens in the app process, never in an extension.
        .library(name: "NetworkCorePhoneLink", targets: ["NetworkCorePhoneLink"]),
    ],
    targets: [
        .target(
            name: "NetworkCoreBridge",
            path: "Sources/NetworkCoreBridge"
        ),
        .target(
            name: "NetworkCoreApp",
            dependencies: ["NetworkCoreBridge"],
            path: "Sources/NetworkCoreApp",
            exclude: ["Resources"]
        ),
        // Built by .github/scripts/build-client-view-xcframework.sh; never committed.
        .binaryTarget(
            name: "AnixOpsViewRust",
            path: "Generated/AnixOpsView.xcframework"
        ),
        .target(
            name: "NetworkCoreView",
            dependencies: ["AnixOpsViewRust"],
            path: "Sources/NetworkCoreView"
        ),
        .testTarget(
            name: "NetworkCoreViewTests",
            dependencies: ["NetworkCoreView"],
            path: "Tests/NetworkCoreViewTests"
        ),
        // Built by .github/scripts/build-phone-link-xcframework.sh; never committed.
        .binaryTarget(
            name: "AnixOpsPhoneRust",
            path: "Generated/AnixOpsPhoneLink.xcframework"
        ),
        .target(
            name: "NetworkCorePhoneLink",
            dependencies: ["NetworkCoreBridge", "AnixOpsPhoneRust"],
            path: "Sources/NetworkCorePhoneLink"
        ),
        .testTarget(
            name: "NetworkCorePhoneLinkTests",
            dependencies: ["NetworkCorePhoneLink", "NetworkCoreBridge"],
            path: "Tests/NetworkCorePhoneLinkTests"
        ),
        .testTarget(
            name: "NetworkCoreBridgeTests",
            dependencies: ["NetworkCoreBridge", "NetworkCoreApp"],
            path: "Tests/NetworkCoreBridgeTests"
        ),
    ]
)
