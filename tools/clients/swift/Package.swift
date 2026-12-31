// swift-tools-version:6.0
// A program with the generated client, which check.sh puts beside it.

import PackageDescription

let package = Package(
    name: "Play",
    platforms: [.macOS(.v12)],
    dependencies: [.package(name: "GomokuClient", path: "../generated")],
    targets: [
        .executableTarget(
            name: "Play",
            dependencies: [.product(name: "GomokuClient", package: "GomokuClient")]
        )
    ]
)
