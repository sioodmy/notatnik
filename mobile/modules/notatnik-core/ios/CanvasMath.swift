import Foundation
import WebKit

@MainActor
final class CanvasMath: NSObject, WKNavigationDelegate {
  static let shared = CanvasMath()

  private struct Job {
    let source: String
    let continuation: CheckedContinuation<String, Error>
    let id = UUID()
  }

  private let page = Bundle.main.url(forResource: "CanvasMath", withExtension: "html", subdirectory: "CanvasMath")
  private var view: WKWebView?
  private var loaded = false
  private var queue = [Job]()
  private var job: Job?
  private var timeout: Task<Void, Never>?
  private var idle: Task<Void, Never>?

  func evaluate(_ source: String) async throws -> String {
    guard source.utf8.count <= 256 * 1024, page != nil else { throw MathError.unavailable }
    return try await withCheckedThrowingContinuation { continuation in
      queue.append(Job(source: source, continuation: continuation))
      runNext()
    }
  }

  private func runNext() {
    guard job == nil, !queue.isEmpty, let page else { return }
    idle?.cancel()
    let current = queue.removeFirst()
    job = current
    timeout = Task { [weak self] in
      do {
        try await Task.sleep(nanoseconds: 45_000_000_000)
        self?.finish(id: current.id, result: .failure(MathError.timeout), reset: true)
      } catch {}
    }
    if view == nil {
      let configuration = WKWebViewConfiguration()
      configuration.websiteDataStore = .nonPersistent()
      let webView = WKWebView(frame: .zero, configuration: configuration)
      webView.navigationDelegate = self
      view = webView
      webView.loadFileURL(page, allowingReadAccessTo: page.deletingLastPathComponent())
    } else if loaded {
      evaluatePending()
    }
  }

  private func evaluatePending() {
    guard let view, let job else { return }
    view.callAsyncJavaScript("return await globalThis.evaluateCanvasMath(request)",
      arguments: ["request": job.source], in: nil, in: .page) { [weak self] result in
      self?.finish(id: job.id, result: result.flatMap { value in
        if let text = value as? String { return .success(text) }
        return .failure(MathError.invalidResult)
      }, reset: (try? result.get()) == nil)
    }
  }

  private func finish(id: UUID, result: Result<String, Error>, reset: Bool = false) {
    guard let current = job, current.id == id else { return }
    timeout?.cancel()
    timeout = nil
    job = nil
    if reset {
      view?.stopLoading()
      view?.navigationDelegate = nil
      view = nil
      loaded = false
    }
    current.continuation.resume(with: result)
    if queue.isEmpty {
      idle = Task { [weak self] in
        do {
          try await Task.sleep(nanoseconds: 60_000_000_000)
          self?.view = nil
          self?.loaded = false
        } catch {}
      }
    } else {
      runNext()
    }
  }

  func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
               decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
    decisionHandler(navigationAction.request.url == page ? .allow : .cancel)
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    guard view === webView else { return }
    loaded = true
    evaluatePending()
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    fail(webView, error: error)
  }

  func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
    fail(webView, error: error)
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    fail(webView, error: MathError.unavailable)
  }

  private func fail(_ webView: WKWebView, error: Error) {
    guard webView === view else { return }
    if let job {
      finish(id: job.id, result: .failure(error), reset: true)
    } else {
      view = nil
      loaded = false
    }
  }

  private enum MathError: LocalizedError {
    case unavailable, timeout, invalidResult
    var errorDescription: String? {
      switch self {
      case .unavailable: return "The offline canvas math engine is unavailable."
      case .timeout: return "Canvas calculation timed out."
      case .invalidResult: return "Invalid result from the canvas math engine."
      }
    }
  }
}
