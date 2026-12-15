// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "marsmelo-listen",
    platforms: [.macOS(.v13)],
    targets: [
        .executableTarget(
            name: "marsmelo-listen",
            path: "Sources/marsmelo-listen",
            exclude: ["Info.plist"],
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [
                // Embed usage strings so macOS can attribute microphone / speech prompts.
                .unsafeFlags(["-Xlinker", "-sectcreate", "-Xlinker", "__TEXT", "-Xlinker", "__info_plist",
                              "-Xlinker", "Sources/marsmelo-listen/Info.plist"])
            ]
        )
    ]
)
