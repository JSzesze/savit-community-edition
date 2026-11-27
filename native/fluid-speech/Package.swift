// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SavitFluidSpeech",
    platforms: [.macOS(.v15)],
    products: [.executable(name: "savit-fluid-speech", targets: ["SavitFluidSpeech"])],
    dependencies: [
        .package(url: "https://github.com/altic-dev/FluidAudio.git", revision: "386f7195670b77f2954c7ee143ec63fcb50b6c3b")
    ],
    targets: [
        .executableTarget(name: "SavitFluidSpeech", dependencies: [
            .product(name: "FluidAudio", package: "FluidAudio")
        ])
    ]
)
