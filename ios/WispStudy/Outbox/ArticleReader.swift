import SwiftUI
import WebKit

/// A 公众号 article read where a browser is: in the app's own web view, with the system's user agent, shown while it
/// loads (the page is the person's to see). 微信 answers no client but a browser, and the computer does not pass for
/// one. A script run in the page reads the title, the 公众号, the date, the words of `#js_content` and the links in them.
/// A page that is a check (「环境异常」, 「完成验证」) or has no words yet stays shown for the person to pass; nothing is
/// filled in. docs/dev/mobile.md, "Reading an article on the phone".
enum ArticleReader {
    enum State: Equatable {
        case loading
        /// Loaded and not read: a check to pass, or words not there yet.
        case check
        case failed(String)
        case read(ReadArticle)
    }

    /// What the page is read by: one JSON string.
    static let script = """
    (() => {
      const meta = n => { const m = document.querySelector('meta[property="' + n + '"]'); return m ? (m.getAttribute('content') || '') : ''; };
      const html = document.documentElement ? document.documentElement.innerHTML : '';
      const pick = re => { const m = html.match(re); return m ? m[1] : ''; };
      const title = (meta('og:title') || document.title || '').trim();
      const name = document.querySelector('#js_name');
      const site = ((name ? name.innerText : '') || pick(/var\\s+nickname\\s*=\\s*(?:htmlDecode\\()?\\s*["']([^"']*)["']/)).trim();
      const ct = pick(/var\\s+ct\\s*=\\s*["']?(\\d+)["']?/);
      let date = '';
      if (ct) { const d = new Date(parseInt(ct, 10) * 1000); date = d.getFullYear() + '-' + String(d.getMonth() + 1).padStart(2, '0') + '-' + String(d.getDate()).padStart(2, '0'); }
      const content = document.querySelector('#js_content');
      const text = content ? (content.innerText || '').trim() : '';
      const links = content ? Array.from(content.querySelectorAll('a[href]')).map(a => a.href) : [];
      const body = document.body ? (document.body.innerText || '') : '';
      return JSON.stringify({ title, site, date, text, links, check: /环境异常|完成验证/.test(body) });
    })()
    """

    /// What the script answered: the article, or nil while the page is a check or has no words.
    static func article(from answer: String) -> ReadArticle? {
        guard let json = try? JSON(data: Data(answer.utf8)), json["check"].bool != true else { return nil }
        let text = json["text"].text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        let links = json["links"].array.compactMap(\.string).filter { $0.hasPrefix("http") }
        var seen = Set<String>()
        return ReadArticle(title: json["title"].text, site: json["site"].text, date: json["date"].text, text: text, links: links.filter { seen.insert($0).inserted })
    }
}

/// The web view and a line over it saying how far the reading came; `onRead` hears the article once.
struct ArticleReaderView: View {
    let url: URL
    let onRead: (ReadArticle) -> Void
    @State private var state = ArticleReader.State.loading

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                switch state {
                case .loading:
                    ProgressView().controlSize(.small)
                    Text("正在打开文章…").foregroundStyle(.secondary)
                case .check:
                    Image(systemName: "hand.raised").foregroundStyle(.orange).accessibilityHidden(true)
                    Text("还没读到文章：页面要验证的话，请在下面完成，读到后自动继续。").foregroundStyle(.secondary)
                case .failed(let message):
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange).accessibilityHidden(true)
                    Text("打不开这篇文章：\(message)。它留在待发箱里，联网后在那里再打开。").foregroundStyle(.secondary)
                case .read(let article):
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(Palette.accent).accessibilityHidden(true)
                    Text("读到了：《\(article.title)》").foregroundStyle(.secondary).lineLimit(2)
                }
            }
            .font(.footnote)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("article-state")
            ArticleWebView(url: url) { now in
                if case .read(let article) = now, !isRead { onRead(article) }
                if !isRead { state = now }
            }
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(Color(uiColor: .separator), lineWidth: 0.5))
            .accessibilityIdentifier("article-web")
        }
    }

    private var isRead: Bool {
        if case .read = state { true } else { false }
    }
}

/// `WKWebView` with the system's own user agent; read once it loaded, and again every second and a half until the words
/// are there (a check passed, a page that draws itself late).
private struct ArticleWebView: UIViewRepresentable {
    let url: URL
    let heard: (ArticleReader.State) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(heard: heard) }

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .default()
        let web = WKWebView(frame: .zero, configuration: configuration)
        web.navigationDelegate = context.coordinator
        context.coordinator.web = web
        web.load(URLRequest(url: url))
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {
        context.coordinator.heard = heard
    }

    static func dismantleUIView(_ web: WKWebView, coordinator: Coordinator) {
        coordinator.stop()
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate {
        var heard: (ArticleReader.State) -> Void
        weak var web: WKWebView?
        private var polling: Task<Void, Never>?
        private var done = false

        init(heard: @escaping (ArticleReader.State) -> Void) { self.heard = heard }

        func stop() {
            polling?.cancel()
            polling = nil
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            guard !done else { return }
            polling?.cancel()
            polling = Task { [weak self] in
                while !Task.isCancelled {
                    guard let self, !self.done else { return }
                    await self.readOnce()
                    if self.done { return }
                    try? await Task.sleep(for: .milliseconds(1500))
                }
            }
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { failed(error) }

        func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { failed(error) }

        private func failed(_ error: Error) {
            guard !done, (error as NSError).code != NSURLErrorCancelled else { return }
            heard(.failed(error.localizedDescription))
        }

        private func readOnce() async {
            guard let web else { return }
            let answer: String? = await withCheckedContinuation { continuation in
                web.evaluateJavaScript(ArticleReader.script) { result, _ in
                    continuation.resume(returning: result as? String)
                }
            }
            guard !done else { return }
            if let answer, let article = ArticleReader.article(from: answer) {
                done = true
                heard(.read(article))
            } else {
                heard(.check)
            }
        }
    }
}
