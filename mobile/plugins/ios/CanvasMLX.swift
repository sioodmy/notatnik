import Foundation
internal import NotatnikCore
import UIKit

#if !targetEnvironment(simulator)
import CoreImage
import CryptoKit
import Metal
import MLX
import MLXLMCommon
import MLXNN
import MLXVLM
import os
import Tokenizers

private struct CanvasTokenizerLoader: TokenizerLoader {
  func load(from directory: URL) async throws -> any MLXLMCommon.Tokenizer {
    let tokenizer = try await AutoTokenizer.from(modelFolder: directory)
    return CanvasTokenizer(base: tokenizer)
  }
}

private struct CanvasTokenizer: MLXLMCommon.Tokenizer {
  let base: any Tokenizers.Tokenizer

  var bosToken: String? { base.bosToken }
  var eosToken: String? { base.eosToken }
  var unknownToken: String? { base.unknownToken }
  func encode(text: String, addSpecialTokens: Bool) -> [Int] {
    base.encode(text: text, addSpecialTokens: addSpecialTokens)
  }
  func decode(tokenIds: [Int], skipSpecialTokens: Bool) -> String {
    base.decode(tokens: tokenIds, skipSpecialTokens: skipSpecialTokens)
  }
  func convertTokenToId(_ token: String) -> Int? { base.convertTokenToId(token) }
  func convertIdToToken(_ id: Int) -> String? { base.convertIdToToken(id) }

  func applyChatTemplate(messages: [[String: any Sendable]], tools: [[String: any Sendable]]?,
                         additionalContext: [String: any Sendable]?) throws -> [Int] {
    // Match the single-image GLM-OCR prompt used by the desktop worker. Supplying
    // the tokens explicitly also avoids Jinja/Transformers template differences.
    guard messages.count == 1, tools == nil,
          let parts = messages[0]["content"] as? [[String: any Sendable]],
          let prompt = parts.first(where: { $0["type"] as? String == "text" })?["text"] as? String
    else { throw OCRError.invalidPrompt }
    return base.encode(text: "[gMASK]<sop><|user|>\n<|begin_of_image|><|image|><|end_of_image|>\(prompt)<|assistant|>\n",
                       addSpecialTokens: false)
  }
}

private enum OCRError: LocalizedError {
  case unavailable, busy, invalidPrompt, invalidImage, invalidFile(String), http(Int), space, memory, invalidAdapter, empty

  var errorDescription: String? {
    switch self {
    case .unavailable: return "GLM-OCR requires a physical iPad with Metal support."
    case .busy: return "GLM-OCR is already running."
    case .invalidPrompt: return "Invalid GLM-OCR prompt."
    case .invalidImage: return "Could not read the handwriting image."
    case .invalidFile(let file): return "GLM-OCR download verification failed for \(file)."
    case .http(let code): return "Could not download GLM-OCR (HTTP \(code))."
    case .space: return "Not enough space to download GLM-OCR."
    case .memory: return "There is not enough memory to run GLM-OCR on this iPad."
    case .invalidAdapter: return "The Polish GLM-OCR adapter could not be loaded."
    case .empty: return "GLM-OCR did not recognize any handwriting."
    }
  }
}

private struct ModelFile: Sendable {
  let name: String
  let size: Int64
  let sha256: String
  init(_ name: String, _ size: Int64, _ digest: String) {
    self.name = name
    self.size = size
    sha256 = digest
  }

  func valid(at url: URL) throws -> Bool {
    guard let metadata = try? url.resourceValues(forKeys: [.fileSizeKey]), Int64(metadata.fileSize ?? -1) == size
    else { return false }
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    var digest = SHA256()
    while let chunk = try file.read(upToCount: 4 * 1024 * 1024), !chunk.isEmpty {
      try Task.checkCancellation()
      digest.update(data: chunk)
    }
    return digest.finalize().map { String(format: "%02x", $0) }.joined() == sha256
  }
}

private final class OCRDownloadProgress: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
  let callback: CanvasOCRRuntime.Progress
  let previousBytes: Int64
  let downloadSize: Int64
  private var lastStep = -1

  init(callback: @escaping CanvasOCRRuntime.Progress, previousBytes: Int64, downloadSize: Int64) {
    self.callback = callback
    self.previousBytes = previousBytes
    self.downloadSize = downloadSize
  }

  func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {}

  func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData bytesWritten: Int64,
                  totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
    let fraction = min(0.999, Double(previousBytes + totalBytesWritten) / Double(downloadSize))
    let step = Int(fraction * 400)
    if step != lastStep {
      lastStep = step
      callback("downloading", fraction)
    }
  }
}

private actor CanvasMLXEngine {
  static let shared = CanvasMLXEngine()
  private static let revision = "97f587506984cc92fa69b2694b4128e53db6b081"
  private static let files = [
    ModelFile("config.json", 2080, "c5c23ce928b8ccd72468c36de821a4132091e7bfc8dc3011e4349acafa63b72a"),
    ModelFile("preprocessor_config.json", 367, "02cc50c36240882ae35e8cd4077a25a379664108185d728d261cb785aefeccff"),
    ModelFile("tokenizer_config.json", 1066, "7a76fcb27abbc2cb0249d81884fef972b2c27194e3e13db54baae50f58f141fb"),
    ModelFile("tokenizer.json", 6838609, "aa0fd058c73a5718bb191f6672dc16d122ee0147b20c123d1726514298f9968a"),
    ModelFile("generation_config.json", 165, "4e2a3412f65b2a21d315d928986c55723d3e60dfb92c3982a5b9fd56835b0aa5"),
    ModelFile("model.safetensors", 1247191941, "089e0339fcbc0fbf2225c3bd1cd94c6b4d49fdb3b1adfbb35ea22eb60b2afc95"),
  ]

  private var container: ModelContainer?
  private var idle: Task<Void, Never>?
  private var running = false
  private let session: URLSession = {
    let configuration = URLSessionConfiguration.ephemeral
    configuration.timeoutIntervalForRequest = 60
    configuration.timeoutIntervalForResource = 2 * 60 * 60
    configuration.waitsForConnectivity = false
    return URLSession(configuration: configuration)
  }()

  private func transfer(_ file: ModelFile, from url: URL, to target: URL,
                        completed: Int64, total: Int64, progress: @escaping CanvasOCRRuntime.Progress) async throws {
    let manager = FileManager.default
    let partial = target.appendingPathExtension("part")
    let keys: Set<URLResourceKey> = [.fileSizeKey]
    var offset = Int64((try? partial.resourceValues(forKeys: keys).fileSize) ?? 0)
    if offset > file.size {
      try manager.removeItem(at: partial)
      offset = 0
    }
    let missing = file.size - offset
    if missing > 0,
       let available = (try? target.deletingLastPathComponent().resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]))?
          .volumeAvailableCapacityForImportantUsage,
       available < missing + min(missing, 64 * 1024 * 1024) + 32 * 1024 * 1024 {
      throw OCRError.space
    }
    let chunkSize: Int64 = 64 * 1024 * 1024
    while offset < file.size {
      try Task.checkCancellation()
      let end = min(file.size, offset + chunkSize) - 1
      let length = end - offset + 1
      var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
      request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
      if offset > 0 || length < file.size {
        request.setValue("bytes=\(offset)-\(end)", forHTTPHeaderField: "Range")
      }
      let delegate = OCRDownloadProgress(callback: progress, previousBytes: completed + offset, downloadSize: total)
      let (download, response) = try await session.download(for: request, delegate: delegate)
      defer { try? manager.removeItem(at: download) }
      let http = response as? HTTPURLResponse
      let received = Int64((try? download.resourceValues(forKeys: keys).fileSize) ?? 0)
      let status = http?.statusCode ?? 0
      if status == 200 {
        guard received == file.size else { throw OCRError.invalidFile(file.name) }
        if manager.fileExists(atPath: partial.path) { try manager.removeItem(at: partial) }
        try manager.moveItem(at: download, to: partial)
        offset = file.size
      } else {
        guard status == 206 else { throw OCRError.http(status) }
        guard received == length, http?.value(forHTTPHeaderField: "Content-Range") == "bytes \(offset)-\(end)/\(file.size)"
        else { throw OCRError.invalidFile(file.name) }
        if offset == 0, !manager.fileExists(atPath: partial.path) {
          try manager.moveItem(at: download, to: partial)
        } else {
          let input = try FileHandle(forReadingFrom: download)
          let output = try FileHandle(forWritingTo: partial)
          defer { try? input.close(); try? output.close() }
          try output.seek(toOffset: UInt64(offset))
          while let block = try input.read(upToCount: 2 * 1024 * 1024), !block.isEmpty {
            try output.write(contentsOf: block)
          }
          try output.synchronize()
        }
        offset += length
      }
    }
    progress("checking", Double(completed + file.size) / Double(total))
    guard try file.valid(at: partial) else {
      try manager.removeItem(at: partial)
      throw OCRError.invalidFile(file.name)
    }
    try manager.moveItem(at: partial, to: target)
  }

  private func weights(in root: URL, progress: @escaping CanvasOCRRuntime.Progress) async throws -> URL {
    let folder = root.appendingPathComponent("glm-ocr-4bit", isDirectory: true)
      .appendingPathComponent(Self.revision, isDirectory: true)
    let manager = FileManager.default
    let base = URL(string: "https://huggingface.co/mlx-community/GLM-OCR-4bit/resolve/\(Self.revision)/")!
    try manager.createDirectory(at: folder, withIntermediateDirectories: true)
    let total = Self.files.reduce(Int64(0)) { $0 + $1.size }
    var completed: Int64 = 0

    for file in Self.files {
      let target = folder.appendingPathComponent(file.name)
      progress("checking", Double(completed) / Double(total))
      if try !file.valid(at: target) {
        if manager.fileExists(atPath: target.path) { try manager.removeItem(at: target) }
        for attempt in 0..<3 {
          do {
            progress("downloading", Double(completed) / Double(total))
            try await transfer(file, from: base.appendingPathComponent(file.name), to: target,
                               completed: completed, total: total, progress: progress)
            break
          } catch {
            try Task.checkCancellation()
            if attempt == 2 { throw error }
            try await Task.sleep(nanoseconds: UInt64(attempt + 1) * 750_000_000)
          }
        }
      }
      completed += file.size
    }
    return folder
  }

  private static func applyPolishAdapter(to model: any LanguageModel) throws {
    guard let url = Bundle.main.url(forResource: "glm-ocr-pl-lora", withExtension: "safetensors") else {
      throw OCRError.invalidAdapter
    }
    let raw = try MLX.loadArrays(url: url)
    let prefix = "base_model.model.model.language_model.layers."
    let target = "language_model.model.layers."
    let projections = ["q_proj", "k_proj", "v_proj", "o_proj"]
    let layers = 16
    guard raw.count == layers * projections.count * 2 else { throw OCRError.invalidAdapter }
    var tensors = [String: MLXArray]()
    for layer in 0..<layers {
      for projection in projections {
        let path = "\(layer).self_attn.\(projection)"
        guard let a = raw[prefix + path + ".lora_A.weight"],
              let b = raw[prefix + path + ".lora_B.weight"] else { throw OCRError.invalidAdapter }
        tensors[target + path + ".lora_a"] = a.transposed()
        tensors[target + path + ".lora_b"] = b.transposed()
      }
    }
    let config = LoRAConfiguration(numLayers: layers, loraParameters: .init(rank: 8, scale: 2,
      keys: projections.map { "self_attn." + $0 }))
    try LoRAContainer(configuration: config, parameters: ModuleParameters.unflattened(tensors)).load(into: model)
  }

  private func unload() {
    guard !running else { return }
    container = nil
    Memory.clearCache()
  }

  func recognize(_ data: Data, mode: String, root: URL, progress: @escaping CanvasOCRRuntime.Progress) async throws -> String {
    guard MTLCreateSystemDefaultDevice() != nil else { throw OCRError.unavailable }
    guard !running else { throw OCRError.busy }
    running = true
    idle?.cancel()
    defer {
      running = false
      idle = Task { [weak self] in
        do {
          try await Task.sleep(nanoseconds: 45_000_000_000)
          await self?.unload()
        } catch {}
      }
    }

    guard let image = CIImage(data: data) else { throw OCRError.invalidImage }
    let model: ModelContainer
    if let container {
      model = container
    } else {
      let modelBytes = Int(Self.files.last?.size ?? 0)
      let headroom = 320 * 1024 * 1024
      guard os_proc_available_memory() >= modelBytes + headroom else { throw OCRError.memory }
      let folder = try await weights(in: root, progress: progress)
      guard os_proc_available_memory() >= modelBytes + headroom else { throw OCRError.memory }
      progress("loading", 1)
      Memory.cacheLimit = 96 * 1024 * 1024
      model = try await VLMModelFactory.shared.loadContainer(from: folder, using: CanvasTokenizerLoader())
      try await model.perform { context in try Self.applyPolishAdapter(to: context.model) }
      container = model
    }

    progress("recognizing", 1)
    let prompt = mode == "formula" ? "Formula Recognition:" : "Text Recognition:"
    let input = try await model.prepare(input: UserInput(prompt: prompt, images: [.ciImage(image)]))
    let output = try await model.generate(input: input, parameters: .init(maxTokens: 512, temperature: 0,
      repetitionPenalty: 1.08, repetitionContextSize: 64))
    var text = ""
    for await item in output {
      if case .chunk(let value) = item { text += value }
    }
    try Task.checkCancellation()
    let cleaned = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !cleaned.isEmpty else { throw OCRError.empty }
    return cleaned
  }
}
#endif

enum CanvasMLX {
  static func install() {
    #if !targetEnvironment(simulator)
    guard UIDevice.current.userInterfaceIdiom == .pad else { return }
    CanvasOCRRuntime.recognize = { data, mode, root, progress in
      try await CanvasMLXEngine.shared.recognize(data, mode: mode, root: root, progress: progress)
    }
    #endif
  }
}
