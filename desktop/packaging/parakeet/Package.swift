// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SputnikParakeet",
    platforms: [.macOS(.v15)],
    products: [.executable(name: "sputnik-parakeet", targets: ["SputnikParakeet"])],
    dependencies: [
        .package(url: "https://github.com/FluidInference/FluidAudio.git",
                 revision: "56607d90b97de7d95a731200563bf49aa5beef20"),
    ],
    targets: [
        .executableTarget(name: "SputnikParakeet", dependencies: [
            .product(name: "FluidAudio", package: "FluidAudio"),
        ]),
    ]
)
