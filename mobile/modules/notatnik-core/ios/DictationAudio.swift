import AVFoundation
import Foundation

/// Keeps microphone PCM in memory for the local speech recognizer.
final class DictationAudio {
  private var capture: Capture?

  func start(id: String) throws {
    guard capture == nil else { throw Failure("Dictation is already running.") }
    capture = try Capture(id: id)
  }

  func read(id: String, finish: Bool) throws -> String {
    guard let active = capture, active.id == id else { return "" }
    if finish {
      capture = nil
      active.stop()
    }
    return try active.read()
  }

  func cancel(id: String? = nil) {
    guard let active = capture, id == nil || active.id == id else { return }
    capture = nil
    active.stop()
  }

  private struct Failure: LocalizedError {
    let errorDescription: String?
    init(_ detail: String) { errorDescription = detail }
  }

  private final class Capture {
    let id: String
    private let engine = AVAudioEngine()
    private let lock = NSLock()
    private var pending = Data()
    private var error: Error?

    init(id: String) throws {
      self.id = id
      try AVAudioSession.sharedInstance().setActive(true)
      let input = engine.inputNode
      let format = input.outputFormat(forBus: 0)
      guard format.sampleRate > 0, format.channelCount > 0,
            let outputFormat = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000,
                                             channels: 1, interleaved: true),
            let converter = AVAudioConverter(from: format, to: outputFormat) else {
        throw Failure("Could not open the microphone for dictation.")
      }
      input.installTap(onBus: 0, bufferSize: 2048, format: format) { [weak self] buffer, _ in
        let capacity = AVAudioFrameCount(ceil(Double(buffer.frameLength) * 16_000 / format.sampleRate)) + 32
        guard let out = AVAudioPCMBuffer(pcmFormat: outputFormat, frameCapacity: capacity) else { return }
        var sent = false
        var error: NSError?
        let status = converter.convert(to: out, error: &error) { _, flag in
          flag.pointee = sent ? .noDataNow : .haveData
          if sent { return nil }
          sent = true
          return buffer
        }
        guard let self else { return }
        lock.lock()
        defer { lock.unlock() }
        if status == .error {
          self.error = (error as Error?) ?? Failure("Could not convert microphone audio.")
        } else if let samples = out.int16ChannelData?.pointee {
          let count = Int(out.frameLength) * MemoryLayout<Int16>.size
          if pending.count + count <= 16_000 * 2 * 60 {
            pending.append(UnsafeRawPointer(samples).assumingMemoryBound(to: UInt8.self), count: count)
          } else {
            self.error = Failure("Dictation audio buffer overflowed.")
          }
        }
      }
      do {
        try engine.start()
      } catch {
        input.removeTap(onBus: 0)
        throw error
      }
    }

    func read() throws -> String {
      lock.lock()
      defer { lock.unlock() }
      if let error { throw error }
      let data = pending
      pending.removeAll(keepingCapacity: true)
      return data.base64EncodedString()
    }

    func stop() {
      engine.stop()
      engine.inputNode.removeTap(onBus: 0)
    }
  }
}
