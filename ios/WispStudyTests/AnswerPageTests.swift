import WebKit
import XCTest

/// The answer page of the bundle (`Web/answer.html`, shared with the Android app) in a real web view: a Mermaid
/// diagram drawn by the vendored mermaid.js, one it cannot read shown as its source, one still being written shown
/// as it comes, and mermaid.js not read at all for an answer without a diagram.
@MainActor
final class AnswerPageTests: XCTestCase {
    /// The page loaded, its script ready for `wispRender`.
    private func page() async throws -> WKWebView {
        let view = WKWebView(frame: CGRect(x: 0, y: 0, width: 360, height: 640))
        let url = try XCTUnwrap(Bundle.main.url(forResource: "answer", withExtension: "html", subdirectory: "Web"))
        view.loadFileURL(url, allowingReadAccessTo: url.deletingLastPathComponent())
        for _ in 0..<100 {
            try await Task.sleep(for: .milliseconds(100))
            if !view.isLoading, (try? await view.evaluateJavaScript("typeof wispRender")) as? String == "function" { return view }
        }
        XCTFail("the answer page did not load")
        return view
    }

    /// Renders `markdown` and waits until no diagram is waiting for mermaid; answers the answer's blocks as
    /// `class` or `class:svg`, and whether mermaid.js was read.
    private func render(_ view: WKWebView, _ markdown: String, coming: Bool = false) async throws -> (blocks: [String], mermaid: Bool) {
        let script = """
        wispRender(text, '画不出来', coming);
        for (let i = 0; i < 150 && document.querySelector('pre[data-diagram]'); i++) await new Promise(r => setTimeout(r, 100));
        return [[...document.querySelectorAll('#answer > *')].map(e => e.className + (e.querySelector('svg') ? ':svg' : '')), !!window.mermaid];
        """
        let result = try await view.callAsyncJavaScript(script, arguments: ["text": markdown, "coming": coming], contentWorld: .page)
        let pair = try XCTUnwrap(result as? [Any])
        return (try XCTUnwrap(pair[0] as? [String]), try XCTUnwrap(pair[1] as? Bool))
    }

    func testAnAnswerWithoutADiagramDoesNotReadMermaid() async throws {
        let view = try await page()
        let shown = try await render(view, "Plain words and `code`.\n\n```python\nprint(1)\n```\n")
        XCTAssertEqual(shown.blocks, ["", ""])
        XCTAssertFalse(shown.mermaid)
    }

    func testADiagramIsDrawnAndABrokenOneShowsItsSource() async throws {
        let view = try await page()
        let markdown = "Before.\n\n```mermaid\nflowchart TD\n  A[收集文献] --> B{筛选}\n  B -->|纳入| C[精读]\n```\n\n```mermaid\nflowchart TD\n  A -->\n  (((\n```\n"
        let shown = try await render(view, markdown)
        XCTAssertTrue(shown.mermaid)
        XCTAssertEqual(shown.blocks, ["", "diagram:svg", "mermaid-source"])
        let note = try await view.evaluateJavaScript("document.querySelector('.mermaid-source').dataset.note") as? String
        XCTAssertEqual(note, "画不出来")
        // Drawn again (as a streaming answer is), the picture comes back at once from what was kept.
        let again = try await view.evaluateJavaScript("wispRender(\(AnswerWebLiteral.of(markdown)), '画不出来', false); [...document.querySelectorAll('#answer > *')].map(e => e.className).join(',')") as? String
        XCTAssertEqual(again, ",diagram,mermaid-source")
    }

    func testADiagramStillBeingWrittenShowsItsSource() async throws {
        let view = try await page()
        let shown = try await render(view, "Look:\n\n```mermaid\nflowchart TD\n  A --> B\n", coming: true)
        XCTAssertEqual(shown.blocks, ["", ""])
        XCTAssertFalse(shown.mermaid)
        // Closed, though the answer is still coming: drawn.
        let closed = try await render(view, "Look:\n\n```mermaid\nflowchart TD\n  A --> B\n```\n\nAnd", coming: true)
        XCTAssertEqual(closed.blocks, ["", "diagram:svg", ""])
    }
}

/// A JavaScript string literal of a text, as the app writes one.
enum AnswerWebLiteral {
    static func of(_ text: String) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: [text])) ?? Data("[\"\"]".utf8)
        return String(String(decoding: data, as: UTF8.self).dropFirst().dropLast())
    }
}
