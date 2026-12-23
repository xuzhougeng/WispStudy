import SwiftUI
import WebKit

/// 收这一页: a web page opened in the app, where its scripts run and its dialogs open under the person's finger, and kept
/// as it stands on the screen: the page, or the dialog open over it, alone. The computer cannot do this: it has a page's
/// source and no browser. What was kept is an item of the 待发箱 at once; the page stays open for the next dialog.
/// docs/dev/mobile.md, "A page kept as it is shown".
struct PageKeeper: View {
    let url: URL
    /// Takes the page into the outbox; the sentence to show when it could not.
    let keep: (ReadPage) -> String?
    @Environment(\.dismiss) private var dismiss
    @State private var web = PageWeb()
    @State private var reading = false
    @State private var kept: [String] = []
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            PageWebView(web: web, url: url)
                .ignoresSafeArea(edges: .horizontal)
                .overlay(alignment: .top) {
                    if web.loading { ProgressView(value: web.progress).progressViewStyle(.linear).accessibilityHidden(true) }
                }
                .safeAreaInset(edge: .bottom, spacing: 0) { bar }
                .navigationTitle(Text(verbatim: web.host ?? url.host() ?? ""))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(kept.isEmpty ? "关闭" : "完成") { dismiss() }.accessibilityIdentifier("page-close")
                    }
                    ToolbarItem(placement: .primaryAction) {
                        Button { web.view.goBack() } label: { Label("后退", systemImage: "chevron.backward") }
                            .disabled(!web.canGoBack)
                    }
                }
        }
        .interactiveDismissDisabled()
    }

    private var bar: some View {
        VStack(spacing: 8) {
            if let said = problem ?? web.failure {
                line("exclamationmark.triangle", Text(verbatim: said), .orange).accessibilityIdentifier("page-problem")
            } else if let last = kept.last {
                line("checkmark.circle.fill", Text("收下了：《\(last)》"), Palette.accent).accessibilityIdentifier("page-kept")
            }
            Button(action: read) {
                HStack(spacing: 8) {
                    if reading { ProgressView() }
                    Text(reading ? "正在读这一页…" : "收这一页")
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            .disabled(reading || web.failure != nil)
            .accessibilityIdentifier("page-keep")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(.bar)
    }

    private func line(_ symbol: String, _ text: Text, _ colour: Color) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: symbol).foregroundStyle(colour).accessibilityHidden(true)
            text.foregroundStyle(.secondary).lineLimit(2)
            Spacer(minLength: 0)
        }
        .font(.footnote)
        .accessibilityElement(children: .combine)
    }

    private func read() {
        reading = true
        problem = nil
        Task { @MainActor in
            defer { reading = false }
            guard let page = await web.read() else {
                problem = String(localized: "这一页还没有能收的文字。等内容显示出来再试。")
                return
            }
            if let trouble = keep(page) { problem = trouble } else { kept.append(page.article.title) }
        }
    }
}

/// The web view of `PageKeeper` and what it says of itself.
@MainActor
@Observable
final class PageWeb: NSObject, WKNavigationDelegate, WKUIDelegate {
    private(set) var loading = true
    private(set) var progress = 0.0
    private(set) var canGoBack = false
    private(set) var host: String?
    private(set) var failure: String?
    @ObservationIgnored private var watched: [NSKeyValueObservation] = []
    @ObservationIgnored let view: WKWebView

    /// What a page is read by; Android runs the same file.
    nonisolated static let script: String = {
        guard let url = Bundle.main.url(forResource: "page", withExtension: "js", subdirectory: "Web") ?? Bundle.main.url(forResource: "page", withExtension: "js") else { return "" }
        return (try? String(contentsOf: url, encoding: .utf8)) ?? ""
    }()

    override init() {
        view = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
        super.init()
        view.navigationDelegate = self
        view.uiDelegate = self
        view.allowsBackForwardNavigationGestures = true
        watched = [
            view.observe(\.estimatedProgress) { [weak self] view, _ in MainActor.assumeIsolated { self?.progress = view.estimatedProgress } },
            view.observe(\.isLoading) { [weak self] view, _ in MainActor.assumeIsolated { self?.loading = view.isLoading } },
            view.observe(\.canGoBack) { [weak self] view, _ in MainActor.assumeIsolated { self?.canGoBack = view.canGoBack } },
            view.observe(\.url) { [weak self] view, _ in MainActor.assumeIsolated { self?.host = view.url?.host() } },
        ]
    }

    /// The page as it stands, or nil when it has no words to keep (or is a check to pass). The script asks to be run
    /// again while pictures further down are on their way.
    func read() async -> ReadPage? {
        for _ in 0..<20 {
            let answer: String? = await withCheckedContinuation { continuation in
                view.evaluateJavaScript(Self.script) { result, _ in continuation.resume(returning: result as? String) }
            }
            guard let answer, let json = try? JSON(data: Data(answer.utf8)) else { return nil }
            if json["wait"].bool != true { return Self.page(json) }
            try? await Task.sleep(for: .milliseconds(500))
        }
        return nil
    }

    nonisolated static func page(_ json: JSON) -> ReadPage? {
        let text = json["text"].text.trimmingCharacters(in: .whitespacesAndNewlines)
        let html = json["html"].text
        guard json["check"].bool != true, !text.isEmpty, !html.isEmpty else { return nil }
        return ReadPage(url: json["url"].text, html: html, article: ReadArticle(title: json["title"].text, site: json["site"].text, date: json["date"].text, text: text, links: json["links"].array.compactMap(\.string)))
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) { failure = nil }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(error) }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed(error) }

    private func failed(_ error: Error) {
        // Left for another address, or handed to a download: not a page that could not be opened.
        let code = (error as NSError).code
        guard code != NSURLErrorCancelled, code != 102 else { return }
        failure = String(localized: "打不开这个网页：\(error.localizedDescription)")
    }

    /// Web pages only: a link into another app is not followed.
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        ["http", "https", "about", "data", "blob"].contains(action.request.url?.scheme?.lowercased() ?? "") ? .allow : .cancel
    }

    /// A link that asks for a new window opens here.
    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        if let url = action.request.url, ["http", "https"].contains(url.scheme?.lowercased() ?? "") { webView.load(URLRequest(url: url)) }
        return nil
    }
}

private struct PageWebView: UIViewRepresentable {
    let web: PageWeb
    let url: URL

    func makeUIView(context: Context) -> WKWebView {
        web.view.load(URLRequest(url: url))
        return web.view
    }

    func updateUIView(_ view: WKWebView, context: Context) {}
}
