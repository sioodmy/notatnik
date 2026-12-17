import UIKit

private func canvasNumber(_ value: Any?, _ fallback: CGFloat = 0) -> CGFloat {
  guard let number = value as? NSNumber, number.doubleValue.isFinite else { return fallback }
  return CGFloat(number.doubleValue)
}

func canvasColor(_ value: Any?, fallback: UIColor = .clear) -> UIColor {
  guard let hex = value as? String, hex.count == 7, hex.first == "#",
        let rgb = UInt32(hex.dropFirst(), radix: 16) else { return fallback }
  return UIColor(red: CGFloat(rgb >> 16) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                 blue: CGFloat(rgb & 255) / 255, alpha: 1)
}

struct CanvasSample {
  let point: CGPoint
  let pressure: CGFloat

  var json: [CGFloat] { [point.x, point.y, pressure] }
}

struct CanvasElement {
  typealias JSON = [String: Any]
  let json: JSON
  let id: String
  let type: String
  let rect: CGRect
  let points: [CGPoint]
  let pointRect: CGRect
  let angle: CGFloat
  let width: CGFloat
  let color: UIColor
  let opacity: CGFloat
  let nib: String
  let pressures: [CGFloat]
  let deleted: Bool
  let inkPath: CGPath?

  init(_ json: JSON) {
    self.json = json
    id = json["id"] as? String ?? ""
    type = json["type"] as? String ?? ""
    let x = canvasNumber(json["x"]), y = canvasNumber(json["y"])
    rect = CGRect(x: x, y: y, width: max(4, canvasNumber(json["width"])), height: max(4, canvasNumber(json["height"])))
    points = (json["points"] as? [[CGFloat]] ?? []).compactMap {
      guard $0.count == 2, $0[0].isFinite, $0[1].isFinite else { return nil }
      return CGPoint(x: x + $0[0], y: y + $0[1])
    }
    pointRect = CanvasDocument.bounds(points)
    angle = canvasNumber(json["angle"])
    width = min(256, max(0.35, canvasNumber(json["strokeWidth"], 2)))
    color = canvasColor(json["strokeColor"], fallback: UIColor(white: 0.14, alpha: 1))
    opacity = min(1, max(0, canvasNumber(json["opacity"], 100) / 100))
    let custom = json["customData"] as? JSON
    nib = (type == "freedraw" && (opacity < 0.6 || width >= 8) ? "highlighter" : custom?["nib"] as? String) ?? "pen"
    pressures = json["pressures"] as? [CGFloat] ?? []
    deleted = json["isDeleted"] as? Bool ?? false
    if type == "freedraw" {
      let path = CGMutablePath()
      var previous: CanvasSample?
      let pressure = pressures
      for (index, point) in points.enumerated() {
        let sample = CanvasSample(point: point, pressure: index < pressure.count ? pressure[index] : 0.5)
        CanvasDocument.extendInk(path, from: previous, to: sample, width: width, nib: nib)
        previous = sample
      }
      inkPath = path
    } else {
      inkPath = nil
    }
  }

  var pivot: CGPoint {
    let source = points.isEmpty ? rect : pointRect
    return CGPoint(x: source.midX, y: source.midY)
  }

  var selectionBounds: CGRect {
    if !points.isEmpty {
      let center = pivot
      let sinAngle = sin(angle), cosAngle = cos(angle)
      let rotated = points.map { point in
        let x = point.x - center.x, y = point.y - center.y
        return CGPoint(x: center.x + x * cosAngle - y * sinAngle, y: center.y + x * sinAngle + y * cosAngle)
      }
      let pad = max(1, width * 0.55)
      return CanvasDocument.bounds(rotated).insetBy(dx: -pad, dy: -pad)
    }
    return transformedBounds
  }

  var bounds: CGRect { transformedBounds.insetBy(dx: -width * 2 - 12, dy: -width * 2 - 12) }

  private var transformedBounds: CGRect {
    let source = points.isEmpty ? rect : pointRect
    let center = pivot
    let tr = CGAffineTransform(translationX: -center.x, y: -center.y)
      .concatenating(CGAffineTransform(rotationAngle: angle))
      .concatenating(CGAffineTransform(translationX: center.x, y: center.y))
    return source.applying(tr)
  }

  func draw(_ ctx: CGContext, image: UIImage?, monochrome: Bool) {
    ctx.saveGState()
    defer { ctx.restoreGState() }
    if abs(angle) > 0.0001 {
      ctx.translateBy(x: pivot.x, y: pivot.y)
      ctx.rotate(by: angle)
      ctx.translateBy(x: -pivot.x, y: -pivot.y)
    }
    ctx.setAlpha(monochrome ? 1 : opacity)
    ctx.setStrokeColor((monochrome ? UIColor.black : color).cgColor)
    ctx.setFillColor((monochrome ? UIColor.black : color).cgColor)
    ctx.setLineWidth(width)
    ctx.setLineCap(.round)
    ctx.setLineJoin(.round)
    switch json["strokeStyle"] as? String {
    case "dashed": ctx.setLineDash(phase: 0, lengths: [width * 3.2 + 4, width * 2 + 3.5])
    case "dotted": ctx.setLineDash(phase: 0, lengths: [0.1, width * 2.2 + 3])
    default: break
    }

    switch type {
    case "freedraw":
      if let inkPath {
        ctx.addPath(inkPath)
        ctx.fillPath()
      }
    case "line", "arrow":
      guard let first = points.first, let last = points.last else { return }
      ctx.addLines(between: points)
      if type == "arrow", points.count > 1 {
        let start = points[points.count - 2]
        let direction = atan2(last.y - start.y, last.x - start.x)
        let size = min(hypot(last.x - first.x, last.y - first.y) * 0.45, max(12, 4 * width))
        for offset in [-CGFloat.pi / 6, CGFloat.pi / 6] {
          ctx.move(to: last)
          ctx.addLine(to: CGPoint(x: last.x - cos(direction + offset) * size,
                                  y: last.y - sin(direction + offset) * size))
        }
      }
      ctx.strokePath()
    case "rectangle", "ellipse", "diamond":
      let path = CGMutablePath()
      switch type {
      case "rectangle":
        let radius = min(rect.width, rect.height, 16) * 0.14
        path.addRoundedRect(in: rect, cornerWidth: radius, cornerHeight: radius)
      case "ellipse": path.addEllipse(in: rect)
      default:
        path.addLines(between: [CGPoint(x: rect.midX, y: rect.minY), CGPoint(x: rect.maxX, y: rect.midY),
                                CGPoint(x: rect.midX, y: rect.maxY), CGPoint(x: rect.minX, y: rect.midY)])
        path.closeSubpath()
      }
      if let fill = json["backgroundColor"] as? String, fill != "transparent" {
        ctx.setFillColor(canvasColor(fill).cgColor)
        ctx.addPath(path)
        ctx.fillPath()
      }
      ctx.addPath(path)
      ctx.strokePath()
    case "image":
      if let image { image.draw(in: rect) }
      else if let formula = (json["customData"] as? JSON)?["formula"] as? String { drawText(formula) }
    case "text":
      drawText(json["text"] as? String ?? "")
    default: break
    }
  }

  private func drawText(_ text: String) {
    let size = min(256, max(5, canvasNumber(json["fontSize"], 20)))
    let font: UIFont
    switch (json["fontFamily"] as? Int) ?? 2 {
    case 1, 5: font = UIFont(name: "Kalam-Regular", size: size) ?? UIFont(name: "Noteworthy-Light", size: size) ?? .systemFont(ofSize: size)
    case 3: font = .monospacedSystemFont(ofSize: size, weight: .regular)
    default: font = UIFont(name: "Inter-Regular", size: size) ?? .systemFont(ofSize: size)
    }
    (text as NSString).draw(with: rect.insetBy(dx: 0, dy: -2), options: [.usesLineFragmentOrigin, .usesFontLeading],
                          attributes: [.font: font, .foregroundColor: color], context: nil)
  }
}

final class CanvasAssets: @unchecked Sendable {
  private let files: [String: [String: Any]]
  private let images = NSCache<NSString, UIImage>()

  init(_ files: [String: [String: Any]] = [:]) {
    self.files = files
    images.totalCostLimit = 64 * 1024 * 1024
  }

  func image(_ id: String?) -> UIImage? {
    guard let id, let url = files[id]?["dataURL"] as? String,
          let comma = url.firstIndex(of: ",") else { return nil }
    if let cached = images.object(forKey: id as NSString) { return cached }
    guard let bytes = Data(base64Encoded: String(url[url.index(after: comma)...])) else { return nil }
    let decoded: UIImage?
    if url.hasPrefix("data:image/svg+xml"), let xml = String(data: bytes, encoding: .utf8) {
      let result = notatnik_canvas_svg(xml)
      defer { if let value = result.value { notatnik_free(value) } }
      if result.success, let value = result.value, let data = Data(base64Encoded: String(cString: value)) {
        decoded = UIImage(data: data)
      } else {
        decoded = nil
      }
    } else {
      decoded = UIImage(data: bytes)
    }
    if let decoded {
      let pixels = min(32_000_000, decoded.size.width * decoded.size.height * decoded.scale * decoded.scale)
      images.setObject(decoded, forKey: id as NSString, cost: Int(pixels) * 4)
    }
    return decoded
  }

}
 
final class CanvasDocument {
  static let width: CGFloat = 794
  static let pageHeight: CGFloat = 1123
  static let paper = UIColor(red: 1, green: 254.0 / 255, blue: 250.0 / 255, alpha: 1)

  let elements: [CanvasElement]
  let markers: [[String: Any]]
  let pattern: String
  var assets: CanvasAssets

  init(_ source: String, assets: CanvasAssets? = nil, previous: CanvasDocument? = nil) throws {
    guard let json = try JSONSerialization.jsonObject(with: Data(source.utf8)) as? [String: Any],
          json["version"] as? Int == 1, let contents = json["elements"] as? [[String: Any]],
          let files = json["files"] as? [String: [String: Any]] else {
      throw CanvasError.invalidScene
    }
    let cached = Dictionary(previous?.elements.map { ($0.id, $0) } ?? [], uniquingKeysWith: { first, _ in first })
    elements = contents.compactMap { item in
      if item["isDeleted"] as? Bool == true { return nil }
      if let id = item["id"] as? String, let prior = cached[id], NSDictionary(dictionary: prior.json).isEqual(to: item) {
        return prior
      }
      return CanvasElement(item)
    }
    markers = json["markers"] as? [[String: Any]] ?? []
    pattern = json["paper"] as? String ?? "dots"
    self.assets = assets ?? CanvasAssets(files)
  }

  var lastY: CGFloat {
    max(elements.map { $0.bounds.maxY }.max() ?? 0, markers.map { canvasNumber($0["y"]) }.max() ?? 0)
  }

  static func bounds(_ points: [CGPoint]) -> CGRect {
    guard let first = points.first else { return .zero }
    var minX = first.x, minY = first.y, maxX = first.x, maxY = first.y
    for point in points {
      minX = min(minX, point.x); maxX = max(maxX, point.x)
      minY = min(minY, point.y); maxY = max(maxY, point.y)
    }
    return CGRect(x: minX, y: minY, width: maxX - minX, height: maxY - minY)
  }

  static func extendInk(_ path: CGMutablePath, from previous: CanvasSample?, to sample: CanvasSample,
                        width: CGFloat, nib: String) {
    func radius(_ sample: CanvasSample) -> CGFloat {
      let p = min(1, max(0.05, sample.pressure))
      let scale: CGFloat
      switch nib {
      case "highlighter": scale = 1
      case "brush": scale = 0.22 + 1.32 * p
      case "fountain": scale = 0.28 + 1.04 * p
      default: scale = 0.32 + 0.92 * p
      }
      return max(0.35, width * 0.52 * scale)
    }
    let r = radius(sample)
    if let previous {
      let old = radius(previous)
      let delta = CGPoint(x: sample.point.x - previous.point.x, y: sample.point.y - previous.point.y)
      let length = hypot(delta.x, delta.y)
      if length > 0.01 {
        let dx = delta.y / length, dy = -delta.x / length
        path.addLines(between: [
          CGPoint(x: previous.point.x - dx * old, y: previous.point.y - dy * old),
          CGPoint(x: sample.point.x - dx * r, y: sample.point.y - dy * r),
          CGPoint(x: sample.point.x + dx * r, y: sample.point.y + dy * r),
          CGPoint(x: previous.point.x + dx * old, y: previous.point.y + dy * old),
        ])
        path.closeSubpath()
      }
    }
    path.addEllipse(in: CGRect(x: sample.point.x - r, y: sample.point.y - r, width: r * 2, height: r * 2))
  }

  private func paperPattern(_ ctx: CGContext, in rect: CGRect) {
    guard pattern != "blank", !rect.isEmpty else { return }
    let step: CGFloat = pattern == "ruled" ? 30 : 20
    let line = UIColor(red: 0.81, green: 0.78, blue: 0.74, alpha: 0.62)
    ctx.setFillColor(line.cgColor)
    ctx.setStrokeColor(line.cgColor)
    ctx.setLineWidth(0.6)
    let top = ceil(rect.minY / step) * step
    let left = ceil(max(step, rect.minX) / step) * step
    if pattern == "dots" {
      for y in stride(from: top, through: rect.maxY + 1, by: step) {
        for x in stride(from: left, through: min(Self.width - 6, rect.maxX + 1), by: step) {
          ctx.fillEllipse(in: CGRect(x: x - 0.8, y: y - 0.8, width: 1.6, height: 1.6))
        }
      }
    } else {
      for y in stride(from: top, through: rect.maxY + 1, by: step) {
        ctx.move(to: CGPoint(x: rect.minX, y: y))
        ctx.addLine(to: CGPoint(x: rect.maxX, y: y))
      }
      if pattern == "grid" {
        for x in stride(from: left, through: rect.maxX + 1, by: step) {
          ctx.move(to: CGPoint(x: x, y: rect.minY))
          ctx.addLine(to: CGPoint(x: x, y: rect.maxY))
        }
      }
      ctx.strokePath()
    }
  }

  func draw(_ ctx: CGContext, region: CGRect, only: Set<String>? = nil, decorations: Bool = false) {
    ctx.saveGState()
    defer { ctx.restoreGState() }
    ctx.clip(to: region)
    if only == nil {
      let paperRegion = region.intersection(CGRect(x: 0, y: 0, width: Self.width, height: max(1, region.maxY)))
      guard !paperRegion.isEmpty else { return }
      ctx.clip(to: paperRegion)
      ctx.setFillColor(Self.paper.cgColor)
      ctx.fill(paperRegion)
      paperPattern(ctx, in: paperRegion)
    } else {
      ctx.setFillColor(UIColor.white.cgColor)
      ctx.fill(region)
    }

    for element in elements where element.bounds.intersects(region) && (only?.contains(element.id) ?? true) {
      element.draw(ctx, image: assets.image(element.json["fileId"] as? String), monochrome: only != nil)
    }

    if decorations {
      ctx.setStrokeColor(UIColor.gray.withAlphaComponent(0.25).cgColor)
      ctx.setLineWidth(0.8)
      for y in stride(from: max(Self.pageHeight, ceil(region.minY / Self.pageHeight) * Self.pageHeight),
                      through: region.maxY, by: Self.pageHeight) {
        ctx.move(to: CGPoint(x: region.minX, y: y))
        ctx.addLine(to: CGPoint(x: region.maxX, y: y))
      }
      ctx.strokePath()
      for marker in markers {
        let x = canvasNumber(marker["x"], 24), y = canvasNumber(marker["y"])
        let label = CGRect(x: x, y: y - 10, width: 220, height: 24)
        guard label.intersects(region) else { continue }
        let color = canvasColor(marker["color"], fallback: .systemBlue)
        let prefix = marker["done"] as? Bool == true ? "✓ " : "• "
        let title = prefix + (marker["title"] as? String ?? "")
        (title as NSString).draw(in: label, withAttributes: [.font: UIFont.systemFont(ofSize: 13, weight: .semibold),
                                                          .foregroundColor: color, .backgroundColor: Self.paper])
      }
    }
  }

  func raster(_ rect: CGRect, scale: CGFloat, only: Set<String>? = nil) -> UIImage {
    let format = UIGraphicsImageRendererFormat()
    format.opaque = true
    format.scale = scale
    return UIGraphicsImageRenderer(size: rect.size, format: format).image {
      $0.cgContext.translateBy(x: -rect.minX, y: -rect.minY)
      draw($0.cgContext, region: rect, only: only)
    }
  }

  func pageIndices() throws -> [Int] {
    var pages: Set<Int> = [0]
    for element in elements {
      let b = element.bounds
      guard b.minY.isFinite, b.maxY.isFinite, b.maxY <= Self.pageHeight * 100_000 else { throw CanvasError.invalidScene }
      let start = Int(max(0, b.minY) / Self.pageHeight)
      let end = Int(max(0, b.maxY) / Self.pageHeight)
      guard end - start < 1000 else { throw CanvasError.storage }
      pages.formUnion(start...end)
    }
    return pages.sorted()
  }
}

enum CanvasError: LocalizedError {
  case invalidScene, storage, noInk, unavailable, invalidFile

  var errorDescription: String? {
    switch self {
    case .invalidScene: return "Invalid canvas scene."
    case .storage: return "Canvas storage limit reached."
    case .noInk: return "No handwriting selected."
    case .unavailable: return "GLM-OCR needs a physical iPad with Metal support."
    case .invalidFile: return "The image or PDF could not be opened."
    }
  }
}
