import SwiftUI
import WebKit

/// An answer of the assistant, drawn from Markdown with tables and formulas in a web view that loads
/// only the app's own files (markdown-it, KaTeX and Mermaid in `Web/`). Links are handed to the app and opened
/// nowhere else; the view is as tall as the answer.
struct AnswerView: View {
    let markdown: String
    /// Still streaming: a formula or a link not yet closed at the end is held back until it is.
    var coming = false
    var onLink: (URL) -> Void = { _ in }
    @State private var height: CGFloat = 24

    var body: some View {
        AnswerWeb(markdown: markdown, coming: coming, height: $height, onLink: onLink)
            .frame(height: height)
            .accessibilityElement(children: .contain)
    }
}

private struct AnswerWeb: UIViewRepresentable {
    let markdown: String
    let coming: Bool
    @Binding var height: CGFloat
    let onLink: (URL) -> Void
    @Environment(\.colorScheme) private var scheme
    @Environment(\.dynamicTypeSize) private var typeSize

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        let controller = WKUserContentController()
        for name in ["height", "link", "ready"] { controller.add(context.coordinator, name: name) }
        configuration.userContentController = controller
        configuration.websiteDataStore = .nonPersistent()
        configuration.dataDetectorTypes = []
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.isOpaque = false
        view.backgroundColor = .clear
        view.scrollView.backgroundColor = .clear
        view.scrollView.isScrollEnabled = false
        view.scrollView.bounces = false
        view.navigationDelegate = context.coordinator
        context.coordinator.view = view
        if let page = Bundle.main.url(forResource: "answer", withExtension: "html", subdirectory: "Web") {
            view.loadFileURL(page, allowingReadAccessTo: page.deletingLastPathComponent())
        }
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        context.coordinator.parent = self
        context.coordinator.show(markdown, coming: coming, typeSize: typeSize)
    }

    static func dismantleUIView(_ view: WKWebView, coordinator: Coordinator) {
        for name in ["height", "link", "ready"] { view.configuration.userContentController.removeScriptMessageHandler(forName: name) }
    }

    func makeCoordinator() -> Coordinator { Coordinator(parent: self) }

    @MainActor
    final class Coordinator: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
        var parent: AnswerWeb
        weak var view: WKWebView?
        private var ready = false
        private var shown: String?
        private var shownComing = false
        private var shownSize: DynamicTypeSize?
        private var waiting: (String, Bool)?

        init(parent: AnswerWeb) { self.parent = parent }

        func show(_ markdown: String, coming: Bool, typeSize: DynamicTypeSize) {
            guard ready else { waiting = (markdown, coming); return }
            if typeSize != shownSize, shownSize != nil {
                // A new text size: the page is loaded again so -apple-system-body is measured anew.
                shownSize = typeSize
                ready = false
                waiting = (markdown, coming)
                shown = nil
                view?.reload()
                return
            }
            shownSize = typeSize
            guard markdown != shown || coming != shownComing else { return }
            shown = markdown
            shownComing = coming
            let note = String(localized: "这张图画不出来，下面是它的源码")
            let call = "wispRender(\(Self.literal(markdown)), \(Self.literal(note)), \(coming))"
            view?.evaluateJavaScript(call)
        }

        /// A JavaScript string literal of a text.
        static func literal(_ text: String) -> String {
            let data = (try? JSONSerialization.data(withJSONObject: [text], options: [.fragmentsAllowed])) ?? Data("[\"\"]".utf8)
            let array = String(decoding: data, as: UTF8.self)
            return String(array.dropFirst().dropLast())
        }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            switch message.name {
            case "ready":
                ready = true
                if let waiting { self.waiting = nil; show(waiting.0, coming: waiting.1, typeSize: parent.typeSize) }
            case "height":
                if let height = message.body as? Double, abs(CGFloat(height) - parent.height) > 0.5 {
                    parent.height = max(CGFloat(height), 1)
                }
            case "link":
                if let text = message.body as? String, let url = URL(string: text) { parent.onLink(url) }
            default: break
            }
        }

        /// The app's own page is loaded; nothing else is: no network, no other address.
        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
            if action.request.url?.isFileURL == true && action.navigationType != .linkActivated {
                decisionHandler(.allow)
            } else {
                if let url = action.request.url, action.navigationType == .linkActivated { parent.onLink(url) }
                decisionHandler(.cancel)
            }
        }
    }
}

/// A link touched in an answer: a citation opens the paper at its page; any other address is offered to the
/// system only after a yes, since it was written by a model.
@MainActor
func follow(_ url: URL, router: Router, ask: (URL) -> Void) {
    if let link = OpenLink(url.absoluteString) {
        router.open(link)
    } else if let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http" {
        ask(url)
    }
}
