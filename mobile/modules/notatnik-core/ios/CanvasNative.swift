import Foundation
import UIKit

public enum CanvasOCRRuntime {
  public typealias Progress = @Sendable (String, Double) -> Void
  public typealias Recognize = @Sendable (Data, String, URL, @escaping Progress) async throws -> String
  // The host application supplies the MLX implementation. This pod also builds for
  // Expo's simulator and does not import the Metal package into CocoaPods.
  public static var recognize: Recognize?
}

enum CanvasNative {
  static func previews(_ scene: String, budget: Int) throws -> [[String: Any]] {
    let document = try CanvasDocument(scene)
    let pages = try document.pageIndices()
    var available = budget - scene.utf8.count
    guard available > pages.count * 512 else { throw CanvasError.storage }
    var result = [[String: Any]]()
    for (index, page) in pages.enumerated() {
      let rect = CGRect(x: 0, y: CGFloat(page) * CanvasDocument.pageHeight,
                        width: CanvasDocument.width, height: CanvasDocument.pageHeight)
      let allowance = available / (pages.count - index)
      var data: Data?
      for scale: CGFloat in [1.4, 1, 0.7, 0.45] {
        let image = document.raster(rect, scale: scale)
        if let jpeg = image.jpegData(compressionQuality: scale > 1 ? 0.88 : 0.7),
           jpeg.count <= allowance {
          data = jpeg
          break
        }
      }
      guard let data else { throw CanvasError.storage }
      available -= data.count
      result.append(["mime": "image/jpeg", "page": page, "data": data.base64EncodedString()])
    }
    return result
  }

  static func exportPDF(_ scene: String) throws -> String {
    let document = try CanvasDocument(scene)
    guard let last = try document.pageIndices().last, last < 1000 else { throw CanvasError.storage }
    let rect = CGRect(x: 0, y: 0, width: CanvasDocument.width, height: CanvasDocument.pageHeight)
    let renderer = UIGraphicsPDFRenderer(bounds: rect)
    let data = renderer.pdfData { renderer in
      for page in 0...last {
        renderer.beginPage()
        let ctx = renderer.cgContext
        let y = CGFloat(page) * rect.height
        ctx.translateBy(x: 0, y: -y)
        document.draw(ctx, region: rect.offsetBy(dx: 0, dy: y))
      }
    }
    return data.base64EncodedString()
  }

  static func handwriting(_ scene: String, ids: [String]) throws -> Data {
    let document = try CanvasDocument(scene)
    let selected = Set(ids)
    let strokes = document.elements.filter { selected.contains($0.id) && $0.type == "freedraw" }
    guard !strokes.isEmpty else { throw CanvasError.noInk }
    var rect = strokes.reduce(CGRect.null) { $0.union($1.bounds) }
    rect = rect.insetBy(dx: -8, dy: -8).integral
    guard rect.width > 0, rect.height > 0,
          rect.width.isFinite, rect.height.isFinite else { throw CanvasError.noInk }
    // Preserve enough pixels for small handwriting while bounding the number of
    // image tokens and the aspect ratio accepted by the GLM vision processor.
    if rect.width > 16 * rect.height { rect = rect.insetBy(dx: 0, dy: (rect.height - rect.width / 16) / 2) }
    if rect.height > 16 * rect.width { rect = rect.insetBy(dx: (rect.width - rect.height / 16) / 2, dy: 0) }
    let scale = min(3, 1344 / max(rect.width, rect.height))
    guard let png = document.raster(rect, scale: scale, only: Set(strokes.map(\.id))).pngData()
    else { throw CanvasError.noInk }
    return png
  }

  static func cropImage(_ data: String, _ region: [Double]) throws -> [String: Any] {
    guard region.count == 4, region.allSatisfy(\.isFinite),
          let bytes = Data(base64Encoded: data), let image = UIImage(data: bytes), let cg = image.cgImage
    else { throw CanvasError.invalidFile }
    let width = CGFloat(cg.width), height = CGFloat(cg.height)
    let rect = CGRect(x: region[0] * width, y: region[1] * height,
                      width: region[2] * width, height: region[3] * height).integral
      .intersection(CGRect(x: 0, y: 0, width: width, height: height))
    guard !rect.isEmpty, let cropped = cg.cropping(to: rect),
          let jpeg = UIImage(cgImage: cropped).jpegData(compressionQuality: 0.9) else { throw CanvasError.invalidFile }
    return ["data": jpeg.base64EncodedString(), "width": cropped.width, "height": cropped.height]
  }
}
