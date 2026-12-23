import CoreML
import FluidAudio
import Foundation

private struct Message: Encodable {
    let kind: String
    var value: String? = nil

    func send() throws {
        var data = try JSONEncoder().encode(self)
        data.append(0x0A)
        try FileHandle.standardOutput.write(contentsOf: data)
    }
}

@main
struct Parakeet {
    static func main() async throws {
        let arguments = Array(CommandLine.arguments.dropFirst())
        let devices = MLComputeDevice.allComputeDevices
        let hasNeuralEngine = devices.contains {
            if case .neuralEngine = $0 { return true }
            return false
        }
        let hasGPU = devices.contains {
            if case .gpu = $0 { return true }
            return false
        }
        let device = hasNeuralEngine ? "ane" : hasGPU ? "gpu" : "unavailable"
        if arguments == ["--probe"] {
            print(device)
            return
        }
        guard let cachePath = arguments.first else {
            try Message(kind: "error", value: "Missing Parakeet model directory.").send()
            return
        }
        guard hasNeuralEngine || hasGPU else {
            try Message(kind: "error", value: "No Core ML accelerator is available.").send()
            return
        }

        do {
            let cache = URL(fileURLWithPath: cachePath, isDirectory: true)
            let directory = cache.appendingPathComponent(
                AsrModels.defaultCacheDirectory(for: .v3).lastPathComponent, isDirectory: true)
            let configuration = AsrModels.defaultConfiguration()
            configuration.computeUnits = hasNeuralEngine ? .cpuAndNeuralEngine : .cpuAndGPU
            let models: AsrModels
            if AsrModels.modelsExist(at: directory, version: .v3) {
                models = try await AsrModels.load(from: directory, configuration: configuration, version: .v3)
            } else if arguments.contains("--download") {
                try Message(kind: "downloading").send()
                models = try await AsrModels.downloadAndLoad(
                    to: directory, configuration: configuration, version: .v3)
            } else {
                try Message(kind: "error", value: "Download Parakeet by requesting transcription manually.").send()
                return
            }
            let manager = AsrManager(models: models)
            try Message(kind: "ready", value: device).send()

            while let line = readLine() {
                let path = try JSONDecoder().decode(String.self, from: Data(line.utf8))
                var state = try TdtDecoderState()
                let result = try await manager.transcribe(URL(fileURLWithPath: path), decoderState: &state)
                try Message(kind: "result", value: result.text).send()
            }
        } catch {
            try Message(kind: "error", value: error.localizedDescription).send()
        }
    }
}
