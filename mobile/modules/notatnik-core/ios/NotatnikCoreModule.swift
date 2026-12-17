import AVFoundation
import ExpoModulesCore
import Foundation
import PDFKit
import UIKit

public final class NotatnikCoreModule: Module {
  private static let worker = DispatchQueue(label: "pl.notatnik.core", qos: .userInitiated)
  private static let mediaWorker = DispatchQueue(label: "pl.notatnik.media", qos: .userInitiated)
  // Accessed only from mediaWorker, including cleanup after the async job.
  private static var canvasOCRTask: Task<Void, Never>?

  public func definition() -> ModuleDefinition {
    Name("NotatnikCore")

    Events("onCanvasOCRProgress")

    View(CanvasView.self) {
      Events("onCanvasGesture", "onCanvasAction")
      Prop("files") { (view: CanvasView, files: String) in view.setFiles(files) }
      Prop("scene") { (view: CanvasView, scene: String) in view.setScene(scene) }
      Prop("selection") { (view: CanvasView, ids: [String]) in view.setSelection(ids) }
      Prop("options") { (view: CanvasView, options: [String: Any]) in view.setOptions(options) }
      Prop("navigation") { (view: CanvasView, command: [String: Double]) in view.navigate(command) }
    }

    AsyncFunction("canvasPreviews") { (scene: String, budget: Int) in
      try CanvasNative.previews(scene, budget: budget)
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("canvasPDF") { (scene: String) in
      try CanvasNative.exportPDF(scene)
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("canvasCrop") { (data: String, region: [Double]) in
      try CanvasNative.cropImage(data, region)
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("copyCanvasText") { (text: String) in
      UIPasteboard.general.setItems([["public.utf8-plain-text": text]], options: [.localOnly: true])
    }.runOnQueue(.main)

    AsyncFunction("canvasPasteboard") { () -> [String: Any]? in
      let board = UIPasteboard.general
      if let image = board.image, image.size.width > 0, image.size.height > 0 {
        let scale = min(1, 2200 / max(image.size.width, image.size.height))
        let size = CGSize(width: image.size.width * scale, height: image.size.height * scale)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let normalized = UIGraphicsImageRenderer(size: size, format: format).image { _ in
          image.draw(in: CGRect(origin: .zero, size: size))
        }
        if let jpeg = normalized.jpegData(compressionQuality: 0.9) {
          return ["mime": "image/jpeg", "data": jpeg.base64EncodedString(), "width": size.width, "height": size.height]
        }
      }
      if let text = board.string, !text.isEmpty { return ["text": text] }
      return nil
    }.runOnQueue(.main)

    AsyncFunction("cancelCanvasOCR") {
      Self.canvasOCRTask?.cancel()
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("canvasMath") { (source: String, promise: Promise) in
      Task { @MainActor in
        do {
          promise.resolve(try await CanvasMath.shared.evaluate(source))
        } catch {
          promise.reject("ERR_CANVAS_MATH", error.localizedDescription)
        }
      }
    }.runOnQueue(.main)

    AsyncFunction("recognizeCanvas") { (scene: String, ids: [String], mode: String, promise: Promise) in
      guard let recognize = CanvasOCRRuntime.recognize else {
        promise.reject("ERR_CANVAS_OCR", CanvasError.unavailable.localizedDescription)
        return
      }
      guard Self.canvasOCRTask == nil else {
        promise.reject("ERR_CANVAS_OCR", "An OCR request is already in progress.")
        return
      }
      do {
        let image = try CanvasNative.handwriting(scene, ids: ids)
        let root = try URL(fileURLWithPath: Self.modelsDirectory(), isDirectory: true)
        Self.canvasOCRTask = Task {
          do {
            let text = try await recognize(image, mode, root) { [weak self] phase, fraction in
              DispatchQueue.main.async {
                self?.sendEvent("onCanvasOCRProgress", ["phase": phase, "fraction": fraction])
              }
            }
            try Task.checkCancellation()
            Self.mediaWorker.async {
              Self.canvasOCRTask = nil
              promise.resolve(text)
            }
          } catch {
            Self.mediaWorker.async {
              Self.canvasOCRTask = nil
              promise.reject("ERR_CANVAS_OCR", error.localizedDescription)
            }
          }
        }
      } catch {
        promise.reject("ERR_CANVAS_OCR", error.localizedDescription)
      }
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("execute") { (command: String, promise: Promise) in
      let directory: String
      do {
        directory = try Self.storageDirectory()
      } catch {
        promise.reject("ERR_STORAGE", "Could not open notebook storage.")
        return
      }

      let response = notatnik_execute(directory, command)
      guard let value = response.value else {
        promise.reject("ERR_NOTATNIK", "Could not run the notebook command.")
        return
      }
      defer { notatnik_free(value) }
      let text = String(cString: value)
      if response.success {
        promise.resolve(text)
      } else {
        promise.reject("ERR_NOTATNIK", text)
      }
    }.runOnQueue(Self.worker)

    AsyncFunction("parseFeed") { (base64: String, url: String, contentType: String, promise: Promise) in
      let response = notatnik_parse_feed(base64, url, contentType.isEmpty ? nil : contentType)
      Self.resolve(response, errorCode: "ERR_FEED", fallback: "Could not parse feed.", promise: promise)
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("extractArticle") { (base64: String, url: String, contentType: String, promise: Promise) in
      let response = notatnik_extract_article(base64, url, contentType.isEmpty ? nil : contentType)
      Self.resolve(response, errorCode: "ERR_FEED", fallback: "Could not read article.", promise: promise)
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("feedArticle") { (feedJson: String, itemId: String, promise: Promise) in
      let response = notatnik_feed_article(feedJson, itemId)
      Self.resolve(response, errorCode: "ERR_FEED", fallback: "Could not read article.", promise: promise)
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("mergeArticle") { (fallbackJson: String, extractedJson: String, promise: Promise) in
      let response = notatnik_merge_article(fallbackJson, extractedJson)
      Self.resolve(response, errorCode: "ERR_FEED", fallback: "Could not read article.", promise: promise)
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("modelDirectory") { (promise: Promise) in
      do {
        let dir = try Self.modelsDirectory()
        promise.resolve(dir)
      } catch {
        promise.reject("ERR_STORAGE", "Could not open local model directory.")
      }
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("renderPdfPage") { (base64Pdf: String, pageIndex: Int, widthPx: Int, promise: Promise) in
      guard let data = Data(base64Encoded: base64Pdf, options: .ignoreUnknownCharacters),
            let doc = PDFDocument(data: data) else {
        promise.reject("ERR_PDF", "Could not open PDF document.")
        return
      }
      let count = max(1, doc.pageCount)
      let clamped = min(max(0, pageIndex), count - 1)
      guard let page = doc.page(at: clamped) else {
        promise.reject("ERR_PDF", "PDF page out of range.")
        return
      }
      let bounds = page.bounds(for: .mediaBox)
      let baseW = max(1.0, bounds.width)
      let baseH = max(1.0, bounds.height)
      let targetW = CGFloat(min(max(120, widthPx), 2200))
      let scale = targetW / baseW
      let targetH = min(max(120.0, (baseH * scale).rounded()), 3200.0)
      let size = CGSize(width: targetW, height: targetH)

      let format = UIGraphicsImageRendererFormat()
      format.scale = 1.0
      let renderer = UIGraphicsImageRenderer(size: size, format: format)
      let image = renderer.image { ctx in
        UIColor.white.setFill()
        ctx.fill(CGRect(origin: .zero, size: size))
        ctx.cgContext.translateBy(x: 0, y: size.height)
        ctx.cgContext.scaleBy(x: scale, y: -scale)
        ctx.cgContext.translateBy(x: -bounds.origin.x, y: -bounds.origin.y)
        page.draw(with: .mediaBox, to: ctx.cgContext)
      }
      let quality: CGFloat = targetW <= 240 ? 0.74 : 0.88
      guard let jpeg = image.jpegData(compressionQuality: quality) else {
        promise.reject("ERR_PDF", "Could not encode PDF page image.")
        return
      }
      promise.resolve([
        "data": jpeg.base64EncodedString(),
        "width": Int(targetW),
        "height": Int(targetH),
        "pageCount": count,
      ])
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("decodeAudioToWav16k") { (base64Audio: String, mime: String, promise: Promise) in
      guard let data = Data(base64Encoded: base64Audio, options: .ignoreUnknownCharacters) else {
        promise.reject("ERR_AUDIO", "Invalid audio data.")
        return
      }
      let ext: String
      if mime.contains("mpeg") || mime.contains("mp3") { ext = "mp3" }
      else if mime.contains("wav") { ext = "wav" }
      else if mime.contains("aac") { ext = "aac" }
      else { ext = "m4a" }

      let tmpDir = FileManager.default.temporaryDirectory
      let inputUrl = tmpDir.appendingPathComponent("in-\(UUID().uuidString).\(ext)")
      let outputUrl = tmpDir.appendingPathComponent("pcm16k-\(UUID().uuidString).wav")
      defer { try? FileManager.default.removeItem(at: inputUrl) }

      do {
        try data.write(to: inputUrl)
        let inFile = try AVAudioFile(forReading: inputUrl)
        let srcFormat = inFile.processingFormat
        guard let dstFormat = AVAudioFormat(
          commonFormat: .pcmFormatInt16,
          sampleRate: 16000,
          channels: 1,
          interleaved: true
        ), let converter = AVAudioConverter(from: srcFormat, to: dstFormat) else {
          promise.reject("ERR_AUDIO", "Could not initialize audio converter.")
          return
        }
        let outFile = try AVAudioFile(
          forWriting: outputUrl,
          settings: dstFormat.settings,
          commonFormat: .pcmFormatInt16,
          interleaved: true
        )
        let srcFrames: AVAudioFrameCount = 4096
        let ratio = 16000.0 / max(8000.0, srcFormat.sampleRate)
        let dstCap = AVAudioFrameCount(max(512, Int(Double(srcFrames) * ratio) + 256))
        guard let inBuf = AVAudioPCMBuffer(pcmFormat: srcFormat, frameCapacity: srcFrames),
              let outBuf = AVAudioPCMBuffer(pcmFormat: dstFormat, frameCapacity: dstCap) else {
          promise.reject("ERR_AUDIO", "Could not allocate audio buffers.")
          return
        }

        var done = false
        while !done {
          var readError: NSError?
          var convError: NSError?
          let status = converter.convert(to: outBuf, error: &convError) { _, outStatus in
            if inFile.framePosition >= inFile.length {
              outStatus.pointee = .endOfStream
              return nil
            }
            do {
              try inFile.read(into: inBuf)
              if inBuf.frameLength == 0 {
                outStatus.pointee = .endOfStream
                return nil
              }
              outStatus.pointee = .haveData
              return inBuf
            } catch let err as NSError {
              readError = err
              outStatus.pointee = .endOfStream
              return nil
            }
          }
          if let err = convError ?? readError {
            throw err
          }
          if outBuf.frameLength > 0 {
            try outFile.write(from: outBuf)
          }
          if status == .endOfStream || status == .error {
            done = true
          }
        }
        promise.resolve(outputUrl.path)
      } catch {
        try? FileManager.default.removeItem(at: outputUrl)
        promise.reject("ERR_AUDIO", error.localizedDescription)
      }
    }.runOnQueue(Self.mediaWorker)

    AsyncFunction("compressAudioForSpeech") { (inputPath: String, targetBitrate: Int, targetSampleRate: Int, promise: Promise) in
      let inputUrl = URL(fileURLWithPath: inputPath)
      let tmpDir = FileManager.default.temporaryDirectory
      let outputUrl = tmpDir.appendingPathComponent("speech-\(UUID().uuidString).m4a")
      do {
        let inFile = try AVAudioFile(forReading: inputUrl)
        let srcFormat = inFile.processingFormat
        let safeRate = Double(min(max(12000, targetSampleRate), 24000))
        let safeBitrate = min(max(12000, targetBitrate), 48000)
        guard let pcmFormat = AVAudioFormat(
          commonFormat: .pcmFormatFloat32,
          sampleRate: safeRate,
          channels: 1,
          interleaved: false
        ), let converter = AVAudioConverter(from: srcFormat, to: pcmFormat) else {
          promise.reject("ERR_AUDIO", "Could not initialize speech compressor.")
          return
        }
        let outSettings: [String: Any] = [
          AVFormatIDKey: kAudioFormatMPEG4AAC,
          AVSampleRateKey: safeRate,
          AVNumberOfChannelsKey: 1,
          AVEncoderBitRateKey: safeBitrate,
        ]
        let outFile = try AVAudioFile(
          forWriting: outputUrl,
          settings: outSettings,
          commonFormat: .pcmFormatFloat32,
          interleaved: false
        )
        let srcFrames: AVAudioFrameCount = 4096
        let ratio = safeRate / max(8000.0, srcFormat.sampleRate)
        let dstCap = AVAudioFrameCount(max(512, Int(Double(srcFrames) * ratio) + 256))
        guard let inBuf = AVAudioPCMBuffer(pcmFormat: srcFormat, frameCapacity: srcFrames),
              let outBuf = AVAudioPCMBuffer(pcmFormat: pcmFormat, frameCapacity: dstCap) else {
          promise.reject("ERR_AUDIO", "Could not allocate compression buffers.")
          return
        }
        var done = false
        while !done {
          var readError: NSError?
          var convError: NSError?
          let status = converter.convert(to: outBuf, error: &convError) { _, outStatus in
            if inFile.framePosition >= inFile.length {
              outStatus.pointee = .endOfStream
              return nil
            }
            do {
              try inFile.read(into: inBuf)
              if inBuf.frameLength == 0 {
                outStatus.pointee = .endOfStream
                return nil
              }
              outStatus.pointee = .haveData
              return inBuf
            } catch let err as NSError {
              readError = err
              outStatus.pointee = .endOfStream
              return nil
            }
          }
          if let err = convError ?? readError {
            throw err
          }
          if outBuf.frameLength > 0 {
            try outFile.write(from: outBuf)
          }
          if status == .endOfStream || status == .error {
            done = true
          }
        }
        promise.resolve(outputUrl.path)
      } catch {
        try? FileManager.default.removeItem(at: outputUrl)
        promise.reject("ERR_AUDIO", error.localizedDescription)
      }
    }.runOnQueue(Self.mediaWorker)
  }

  private static func resolve(_ response: NotatnikResult, errorCode: String, fallback: String, promise: Promise) {
    guard let value = response.value else {
      promise.reject(errorCode, fallback)
      return
    }
    defer { notatnik_free(value) }
    let text = String(cString: value)
    if response.success {
      promise.resolve(text)
    } else {
      promise.reject(errorCode, text)
    }
  }

  private static func storageDirectory() throws -> String {
    let files = FileManager.default
    let support = try files.url(
      for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
    )
    var directory = support.appendingPathComponent("Notatnik", isDirectory: true)
    try files.createDirectory(at: directory, withIntermediateDirectories: true)
    var attributes = URLResourceValues()
    attributes.isExcludedFromBackup = true
    try directory.setResourceValues(attributes)
    return directory.path
  }

  private static func modelsDirectory() throws -> String {
    let files = FileManager.default
    let support = try files.url(
      for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
    )
    var directory = support
      .appendingPathComponent("Notatnik", isDirectory: true)
      .appendingPathComponent("models", isDirectory: true)
    try files.createDirectory(at: directory, withIntermediateDirectories: true)
    var attributes = URLResourceValues()
    attributes.isExcludedFromBackup = true
    try directory.setResourceValues(attributes)
    return directory.path
  }
}
