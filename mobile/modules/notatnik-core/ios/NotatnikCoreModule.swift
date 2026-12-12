import ExpoModulesCore
import Foundation

public final class NotatnikCoreModule: Module {
  private static let worker = DispatchQueue(label: "pl.notatnik.core", qos: .userInitiated)

  public func definition() -> ModuleDefinition {
    Name("NotatnikCore")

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
}
