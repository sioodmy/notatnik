import ExpoModulesCore
import UIKit

private final class CanvasSurface: UIView {
  weak var owner: CanvasView?

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
    owner?.begin(touches, event: event)
  }

  override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
    owner?.move(touches, event: event)
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
    owner?.end(touches, event: event)
  }

  override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
    owner?.cancel(touches)
  }

  override func touchesEstimatedPropertiesUpdated(_ touches: Set<UITouch>) {
    owner?.updateEstimates(touches)
  }
}

private final class CanvasDisplay: UIView {
  var paint: ((CGContext, CGRect) -> Void)?
  override func draw(_ rect: CGRect) {
    guard let ctx = UIGraphicsGetCurrentContext() else { return }
    paint?(ctx, rect)
  }
}

final class CanvasView: ExpoView, UIScrollViewDelegate, UIPencilInteractionDelegate {
  let onCanvasGesture = EventDispatcher()
  let onCanvasAction = EventDispatcher()
  private let scroll = UIScrollView()
  private let surface = CanvasSurface()
  private let paper = CanvasDisplay()
  private let overlay = CanvasDisplay()
  private var document: CanvasDocument?
  private var assets = CanvasAssets()
  private var filesSource = ""
  private var selection = Set<String>()
  private var selectionRect: CGRect?
  private var sceneSource = ""
  private var activeTouch: UITouch?
  private var samples = [CanvasSample]()
  private var predictions = [CanvasSample]()
  private var inkPath = CGMutablePath()
  private var estimates = [NSNumber: Int]()
  private var lastTimestamp: TimeInterval = -1
  private var hoverPoint: CGPoint?
  private var targetHeight = CanvasDocument.pageHeight * 2
  private var lastSize = CGSize.zero
  private var gestureTool = "pen"
  private var pendingInk = false
  private var style = CanvasElement(["strokeColor": "#262423", "strokeWidth": 3])
  private var gestureStyle: CanvasElement?
  private var tool = "pen"
  private var fingerInk = false
  private var goToKey: Double?
  private var stabilizer = "light"
  private var holdSnap = true
  private var snapped = false
  private var snapWork: DispatchWorkItem?
  private var eraserRadius: CGFloat = 12

  required init(appContext: AppContext? = nil) {
    super.init(appContext: appContext)
    scroll.delegate = self
    scroll.contentInsetAdjustmentBehavior = .never
    scroll.delaysContentTouches = false
    scroll.canCancelContentTouches = true
    scroll.keyboardDismissMode = .none
    scroll.maximumZoomScale = 4
    scroll.alwaysBounceVertical = true
    scroll.addSubview(surface)
    surface.owner = self
    surface.isMultipleTouchEnabled = true
    paper.isOpaque = false
    overlay.isOpaque = false
    paper.isUserInteractionEnabled = false
    overlay.isUserInteractionEnabled = false
    addSubview(paper)
    addSubview(scroll)
    addSubview(overlay)
    paper.paint = { [weak self] ctx, rect in self?.drawPaper(ctx, rect: rect) }
    overlay.paint = { [weak self] ctx, rect in self?.drawOverlay(ctx, rect: rect) }
    let pencil = UIPencilInteraction()
    pencil.delegate = self
    addInteraction(pencil)
    let hover = UIHoverGestureRecognizer(target: self, action: #selector(didHover(_:)))
    hover.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.pencil.rawValue)]
    surface.addGestureRecognizer(hover)
    updateInput()
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    scroll.frame = bounds
    paper.frame = bounds
    overlay.frame = bounds
    guard !bounds.isEmpty, lastSize != bounds.size else { return }
    let wasFit = abs(scroll.zoomScale - fitScale(for: lastSize.width)) < 0.02 || lastSize == .zero
    let fit = fitScale(for: bounds.width)
    lastSize = bounds.size
    scroll.minimumZoomScale = fit * 0.75
    updateSize()
    if wasFit || scroll.zoomScale < scroll.minimumZoomScale {
      scroll.zoomScale = fit
      scroll.setContentOffset(CGPoint(x: -scroll.contentInset.left, y: scroll.contentOffset.y), animated: false)
    }
  }

  private func fitScale(for width: CGFloat) -> CGFloat {
    max(0.15, min(1.5, (width - 30) / CanvasDocument.width))
  }

  func setFiles(_ value: String) {
    guard value != filesSource,
          let files = (try? JSONSerialization.jsonObject(with: Data(value.utf8))) as? [String: [String: Any]] else { return }
    filesSource = value
    assets = CanvasAssets(files)
    document?.assets = assets
    if !files.isEmpty {
      let cache = assets
      let ids = Array(files.keys)
      DispatchQueue.global(qos: .userInitiated).async {
        for id in ids { _ = cache.image(id) }
      }
    }
    paper.setNeedsDisplay()
  }

  func setScene(_ value: String) {
    guard sceneSource != value, let next = try? CanvasDocument(value, assets: assets, previous: document) else { return }
    sceneSource = value
    document = next
    updateSelectionBounds()
    if pendingInk { clearGesture() }
    updateSize()
  }

  func setSelection(_ ids: [String]) {
    selection = Set(ids)
    updateSelectionBounds()
    overlay.setNeedsDisplay()
  }

  private func updateSelectionBounds() {
    selectionRect = document?.elements.filter { selection.contains($0.id) }
      .reduce(CGRect.null) { $0.union($1.selectionBounds) }
  }

  func setOptions(_ options: [String: Any]) {
    tool = options["tool"] as? String ?? "pen"
    fingerInk = options["fingerInk"] as? Bool ?? false
    stabilizer = options["stabilizer"] as? String ?? "light"
    holdSnap = options["holdSnap"] as? Bool ?? true
    eraserRadius = (options["eraserRadius"] as? NSNumber).map { CGFloat($0.doubleValue) } ?? 12
    style = CanvasElement(options)
    updateInput()
    overlay.setNeedsDisplay()
  }

  func navigate(_ command: [String: Double]) {
    guard let key = command["key"], key != goToKey else { return }
    goToKey = key
    if let y = command["y"], y.isFinite {
      let target = max(0, CGFloat(y))
      if target + CanvasDocument.pageHeight > targetHeight {
        targetHeight = target + CanvasDocument.pageHeight
        updateSize()
      }
      scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x,
        y: min(max(0, target * scroll.zoomScale - 36), max(0, scroll.contentSize.height - scroll.bounds.height))),
        animated: true)
    } else {
      let fit = fitScale(for: bounds.width)
      scroll.setZoomScale(fit, animated: true)
    }
  }

  private func updateSize() {
    let lastY = document?.lastY ?? 0
    if lastY.isFinite {
      targetHeight = max(targetHeight, min(100_000 * CanvasDocument.pageHeight,
          (floor(lastY / CanvasDocument.pageHeight) + 2) * CanvasDocument.pageHeight))
    }
    let size = CGSize(width: CanvasDocument.width, height: targetHeight)
    surface.bounds = CGRect(origin: .zero, size: size)
    let scaled = CGSize(width: size.width * scroll.zoomScale, height: size.height * scroll.zoomScale)
    surface.center = CGPoint(x: scaled.width / 2, y: scaled.height / 2)
    scroll.contentSize = scaled
    centerContent()
    invalidate()
  }

  private func centerContent() {
    let margin = max(12, floor((scroll.bounds.width - scroll.contentSize.width) * 0.5))
    let inset = UIEdgeInsets(top: 12, left: margin, bottom: 24, right: margin)
    if scroll.contentInset != inset { scroll.contentInset = inset }
  }

  private func invalidate() {
    paper.setNeedsDisplay()
    overlay.setNeedsDisplay()
  }

  func viewForZooming(in scrollView: UIScrollView) -> UIView? { surface }

  func scrollViewDidZoom(_ scrollView: UIScrollView) {
    centerContent()
    invalidate()
  }

  func scrollViewDidScroll(_ scrollView: UIScrollView) {
    if !scroll.isZooming, scroll.contentSize.height > 0,
       scroll.contentOffset.y + bounds.height >= scroll.contentSize.height - 80,
       targetHeight < 100_000 * CanvasDocument.pageHeight {
      targetHeight += CanvasDocument.pageHeight
      updateSize()
    }
    invalidate()
  }

  private func withScene(_ ctx: CGContext, rect: CGRect, _ draw: (CGRect) -> Void) {
    let origin = surface.convert(CGPoint.zero, to: self)
    let zoom = scroll.zoomScale
    guard zoom > 0 else { return }
    ctx.saveGState()
    ctx.translateBy(x: origin.x, y: origin.y)
    ctx.scaleBy(x: zoom, y: zoom)
    draw(CGRect(x: (rect.minX - origin.x) / zoom, y: (rect.minY - origin.y) / zoom,
                width: rect.width / zoom, height: rect.height / zoom))
    ctx.restoreGState()
  }

  private func drawPaper(_ ctx: CGContext, rect: CGRect) {
    withScene(ctx, rect: rect) { document?.draw(ctx, region: $0, decorations: true) }
  }

  private func drawOverlay(_ ctx: CGContext, rect: CGRect) {
    withScene(ctx, rect: rect) { visible in
      let zoom = scroll.zoomScale
      ctx.setLineWidth(1.3 / zoom)
      ctx.setStrokeColor(UIColor.systemBlue.cgColor)
      ctx.setLineDash(phase: 0, lengths: [5 / zoom, 4 / zoom])
      if let rect = selectionRect, !rect.isNull {
        ctx.stroke(rect)
        ctx.setFillColor(UIColor.systemBlue.cgColor)
        for (row, y) in [rect.minY, rect.midY, rect.maxY].enumerated() {
          for (col, x) in [rect.minX, rect.midX, rect.maxX].enumerated() where row != 1 || col != 1 {
            ctx.fillEllipse(in: CGRect(x: x - 4 / zoom, y: y - 4 / zoom, width: 8 / zoom, height: 8 / zoom))
          }
        }
      }
      if let first = samples.first, let last = samples.last {
        switch gestureTool {
        case "pen":
          ctx.saveGState()
          ctx.clip(to: CGRect(x: 0, y: 0, width: CanvasDocument.width, height: targetHeight))
          let ink = gestureStyle ?? style
          ctx.setFillColor(ink.color.withAlphaComponent(ink.opacity).cgColor)
          if snapped {
            let path = CGMutablePath()
            CanvasDocument.extendInk(path, from: nil, to: first, width: ink.width, nib: ink.nib)
            CanvasDocument.extendInk(path, from: first, to: last, width: ink.width, nib: ink.nib)
            ctx.addPath(path)
          } else {
            ctx.addPath(inkPath)
          }
          if !snapped && !predictions.isEmpty {
            let prediction = CGMutablePath()
            var previous: CanvasSample? = last
            for sample in predictions {
              CanvasDocument.extendInk(prediction, from: previous, to: sample, width: ink.width, nib: ink.nib)
              previous = sample
            }
            ctx.addPath(prediction)
          }
          ctx.fillPath()
          ctx.restoreGState()
        case "lasso", "select":
          ctx.addLines(between: samples.map(\.point))
          ctx.strokePath()
        case "eraser":
          drawCursor(last.point, radius: eraserRadius, in: ctx)
        case "rectangle", "ellipse", "diamond", "arrow", "line":
          var json = style.json
          json["type"] = gestureTool
          if gestureTool == "arrow" || gestureTool == "line" {
            json["x"] = first.point.x; json["y"] = first.point.y
            json["points"] = [[0, 0], [last.point.x - first.point.x, last.point.y - first.point.y]]
          } else {
            let frame = CanvasDocument.bounds([first.point, last.point])
            json["x"] = frame.minX; json["y"] = frame.minY
            json["width"] = frame.width; json["height"] = frame.height
          }
          CanvasElement(json).draw(ctx, image: nil, monochrome: false)
        default: break
        }
      } else if let hoverPoint, visible.contains(hoverPoint) {
        let radius = tool == "eraser" ? eraserRadius : max(2.5 / zoom, style.width * 0.5)
        drawCursor(hoverPoint, radius: radius, in: ctx)
      }
    }
  }

  private func drawCursor(_ p: CGPoint, radius: CGFloat, in ctx: CGContext) {
    ctx.setLineDash(phase: 0, lengths: [])
    ctx.setStrokeColor(style.color.withAlphaComponent(0.65).cgColor)
    ctx.strokeEllipse(in: CGRect(x: p.x - radius, y: p.y - radius, width: radius * 2, height: radius * 2))
  }

  @objc private func didHover(_ recognizer: UIHoverGestureRecognizer) {
    hoverPoint = recognizer.state == .began || recognizer.state == .changed ? recognizer.location(in: surface) : nil
    overlay.setNeedsDisplay()
  }

  private func updateInput() {
    let pan = scroll.panGestureRecognizer
    let pencil = NSNumber(value: UITouch.TouchType.pencil.rawValue)
    let direct = NSNumber(value: UITouch.TouchType.direct.rawValue)
    pan.allowedTouchTypes = tool == "hand" ? [direct, pencil] : [direct]
    pan.minimumNumberOfTouches = fingerInk && tool != "hand" ? 2 : 1
    scroll.pinchGestureRecognizer?.allowedTouchTypes = [direct]
  }

  private func sample(_ touch: UITouch, previous: CanvasSample?, smooth: Bool) -> CanvasSample {
    let raw = touch.preciseLocation(in: surface)
    let p = CGPoint(x: min(CanvasDocument.width, max(0, raw.x)), y: min(targetHeight, max(0, raw.y)))
    guard touch.type == .pencil else { return CanvasSample(point: p, pressure: 0.56) }
    let force = pow(min(1, max(0.02, touch.force / max(0.1, touch.maximumPossibleForce))), 0.68)
    let flat = 1 - min(1, max(0, touch.altitudeAngle / (.pi / 2)))
    var dynamics: CGFloat = 0
    if style.nib == "brush" || style.nib == "fountain" {
      var direction = touch.azimuthAngle(in: surface)
      if #available(iOS 17.5, *) { direction += touch.rollAngle }
      dynamics = flat * (0.25 + 0.13 * cos(direction * 2))
    }
    let blend: CGFloat = stabilizer == "strong" ? 0.48 : stabilizer == "light" ? 0.82 : 1
    let point: CGPoint
    if let previous, smooth, gestureTool == "pen" {
      point = CGPoint(x: previous.point.x + (p.x - previous.point.x) * blend,
                      y: previous.point.y + (p.y - previous.point.y) * blend)
    } else {
      point = p
    }
    return CanvasSample(point: point, pressure: min(1, max(0.08, force + dynamics)))
  }

  fileprivate func begin(_ touches: Set<UITouch>, event: UIEvent?) {
    guard window != nil, UIDevice.current.userInterfaceIdiom == .pad, activeTouch == nil,
          !scroll.isZooming, tool != "hand" else { return }
    let touch = touches.first(where: { $0.type == .pencil }) ?? touches.first
    guard let touch else { return }
    let point = touch.location(in: surface)
    guard point.x >= 0, point.x <= CanvasDocument.width, point.y >= 0, point.y <= targetHeight else { return }
    let fingerTool = tool == "text" || tool == "formula" || tool == "pin" || tool == "select"
    guard touch.type != .direct || (touches.count == 1 && (fingerInk || fingerTool)) else { return }
    clearGesture()
    hoverPoint = nil
    activeTouch = touch
    gestureTool = tool
    gestureStyle = style
    _ = becomeFirstResponder()
    if touch.type == .pencil {
      scroll.panGestureRecognizer.isEnabled = false
      scroll.pinchGestureRecognizer?.isEnabled = false
    }
    append(touch, event: event)
    overlay.setNeedsDisplay()
  }

  private func append(_ touch: UITouch, event: UIEvent?, final: Bool = false) {
    for point in event?.coalescedTouches(for: touch) ?? [touch] {
      guard point.timestamp > lastTimestamp, samples.count < 8192 else { continue }
      let next = sample(point, previous: samples.last, smooth: !final)
      lastTimestamp = point.timestamp
      if let last = samples.last, hypot(last.point.x - next.point.x, last.point.y - next.point.y) < 0.18 { continue }
      if let index = point.estimationUpdateIndex, !point.estimatedPropertiesExpectingUpdates.isEmpty {
        estimates[index] = samples.count
      }
      if gestureTool == "pen", let ink = gestureStyle {
        CanvasDocument.extendInk(inkPath, from: samples.last, to: next, width: ink.width, nib: ink.nib)
      }
      samples.append(next)
    }
  }

  fileprivate func move(_ touches: Set<UITouch>, event: UIEvent?) {
    guard let touch = activeTouch, touches.contains(touch) else { return }
    let count = samples.count
    append(touch, event: event)
    if samples.count > count { armSnap() }
    predictions = gestureTool == "pen" ? (event?.predictedTouches(for: touch) ?? [])
      .filter { $0.timestamp > lastTimestamp }.prefix(8)
      .map { sample($0, previous: nil, smooth: false) } : []
    overlay.setNeedsDisplay()
  }

  private func armSnap() {
    guard holdSnap, gestureTool == "pen", !snapped, samples.count >= 4 else { return }
    snapWork?.cancel()
    let item = DispatchWorkItem { [weak self] in
      guard let self, activeTouch != nil, let first = samples.first, let last = samples.last else { return }
      let dx = last.point.x - first.point.x, dy = last.point.y - first.point.y
      let length = hypot(dx, dy)
      guard length >= 20, samples.allSatisfy({ sample in
        let x = sample.point.x - first.point.x, y = sample.point.y - first.point.y
        return abs(dx * y - dy * x) / length <= max(4, length * 0.07)
      }) else { return }
      snapped = true
      predictions.removeAll()
      UISelectionFeedbackGenerator().selectionChanged()
      overlay.setNeedsDisplay()
    }
    snapWork = item
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.38, execute: item)
  }

  fileprivate func updateEstimates(_ touches: Set<UITouch>) {
    for touch in touches {
      guard let index = touch.estimationUpdateIndex, let position = estimates[index], position < samples.count else { continue }
      samples[position] = sample(touch, previous: nil, smooth: false)
      if touch.estimatedPropertiesExpectingUpdates.isEmpty { estimates.removeValue(forKey: index) }
    }
    if gestureTool == "pen", let ink = gestureStyle {
      inkPath = CGMutablePath()
      var previous: CanvasSample?
      for sample in samples {
        CanvasDocument.extendInk(inkPath, from: previous, to: sample, width: ink.width, nib: ink.nib)
        previous = sample
      }
    }
    overlay.setNeedsDisplay()
  }

  fileprivate func end(_ touches: Set<UITouch>, event: UIEvent?) {
    guard let touch = activeTouch, touches.contains(touch) else { return }
    append(touch, event: event, final: true)
    activeTouch = nil
    scroll.panGestureRecognizer.isEnabled = true
    scroll.pinchGestureRecognizer?.isEnabled = true
    predictions.removeAll()
    snapWork?.cancel()
    snapWork = nil
    if !samples.isEmpty {
      let output = snapped && samples.count > 1 ? [samples[0], samples[samples.count - 1]] : samples
      var style = gestureStyle?.json ?? [:]
      if snapped {
        var custom = style["customData"] as? [String: Any] ?? [:]
        custom["snapped"] = true
        style["customData"] = custom
      }
      onCanvasGesture(["tool": gestureTool, "samples": output.map(\.json), "zoom": scroll.zoomScale,
                       "taps": touch.tapCount, "style": style])
    }
    pendingInk = gestureTool == "pen" && !samples.isEmpty
    if !pendingInk { clearGesture() }
    overlay.setNeedsDisplay()
  }

  private func clearGesture() {
    pendingInk = false
    gestureStyle = nil
    snapped = false
    snapWork?.cancel()
    snapWork = nil
    inkPath = CGMutablePath()
    samples.removeAll(keepingCapacity: true)
    estimates.removeAll(keepingCapacity: true)
    predictions.removeAll(keepingCapacity: true)
    lastTimestamp = -1
  }

  fileprivate func cancel(_ touches: Set<UITouch>) {
    guard let touch = activeTouch, touches.contains(touch) else { return }
    activeTouch = nil
    clearGesture()
    scroll.panGestureRecognizer.isEnabled = true
    scroll.pinchGestureRecognizer?.isEnabled = true
    overlay.setNeedsDisplay()
  }

  override var canBecomeFirstResponder: Bool { true }

  override var keyCommands: [UIKeyCommand]? {
    [
      makeKey("z", .command, "undo"),
      makeKey("z", [.command, .shift], "redo"),
      makeKey("c", .command, "copy"),
      makeKey("v", .command, "paste"),
      makeKey("a", .command, "all"),
      makeKey("d", .command, "duplicate"),
      makeKey("\u{8}", [], "delete"),
      makeKey(UIKeyCommand.inputEscape, [], "escape"),
    ]
  }

  private func makeKey(_ key: String, _ flags: UIKeyModifierFlags, _ action: String) -> UIKeyCommand {
    let command = UIKeyCommand(title: "", action: #selector(handleKey(_:)), input: key, modifierFlags: flags,
                               propertyList: action)
    command.wantsPriorityOverSystemBehavior = true
    return command
  }

  @objc private func handleKey(_ command: UIKeyCommand) {
    if let action = command.propertyList as? String { onCanvasAction(["action": action]) }
  }

  private func perform(_ action: UIPencilPreferredAction) {
    switch action {
    case .switchEraser: onCanvasAction(["action": "eraser"])
    case .switchPrevious: onCanvasAction(["action": "previous"])
    case .showColorPalette: onCanvasAction(["action": "palette"])
    default: break
    }
  }

  func pencilInteractionDidTap(_ interaction: UIPencilInteraction) {
    perform(UIPencilInteraction.preferredTapAction)
  }

  @available(iOS 17.5, *)
  func pencilInteraction(_ interaction: UIPencilInteraction, didReceiveTap tap: UIPencilInteraction.Tap) {
    perform(UIPencilInteraction.preferredTapAction)
  }

  @available(iOS 17.5, *)
  func pencilInteraction(_ interaction: UIPencilInteraction, didReceiveSqueeze squeeze: UIPencilInteraction.Squeeze) {
    guard squeeze.phase == .ended else { return }
    let action = UIPencilInteraction.preferredSqueezeAction
    if action == .showContextualPalette {
      if let point = squeeze.hoverPose?.location, bounds.contains(point) {
        onCanvasAction(["action": "palette", "x": point.x, "y": point.y])
      } else {
        onCanvasAction(["action": "palette"])
      }
    } else {
      perform(action)
    }
  }
}
