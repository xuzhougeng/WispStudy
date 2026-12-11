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

    /// Bold of Chinese that ends in its punctuation, with words right after it, is bold: CommonMark's own rule leaves its
    /// asterisks. Text with no Chinese beside the asterisks is read as CommonMark reads it.
    func testChineseBoldEndingInPunctuationIsBold() async throws {
        let view = try await page()
        let cases: [(String, [String])] = [
            ("**不是同一批细胞同时测两种数据。**这里的关键是配对。", ["不是同一批细胞同时测两种数据。"]),
            ("4. **两套数据在设计上互相依赖。**MERFISH 的基因面板来自单核测序。", ["两套数据在设计上互相依赖。"]),
            ("先看**「配对」**这个词，再看**（图 2）**。", ["「配对」", "（图 2）"]),
            ("结论是**“同一批”**而不是两批。", ["“同一批”"]),
            ("中_文_字 与 a_b_c 不变。", []),
            ("**Bold.**then and **bold** words.", ["bold"]),
        ]
        for (markdown, strong) in cases {
            let script = "wispRender(text, '', false); return [[...document.querySelectorAll('#answer strong')].map(e => e.textContent), document.getElementById('answer').textContent];"
            let raw = try await view.callAsyncJavaScript(script, arguments: ["text": markdown], contentWorld: .page)
            let result = try XCTUnwrap(raw as? [Any])
            XCTAssertEqual(result[0] as? [String], strong, markdown)
            if markdown.contains("**"), !markdown.hasPrefix("**Bold.") { XCTAssertFalse((result[1] as? String ?? "*").contains("*"), markdown) }
        }
    }

    /// A citation that quotes a sentence longer than the line wraps with the words (its label kept whole), and the full
    /// stop after it stays on its last line instead of going to a line of its own.
    func testTheFullStopAfterAQuotingCitationStaysOnItsLine() async throws {
        let view = try await page()
        let link = "[P7 p.4 “MERFISH data were acquired on adjacent sections from the same tissue blocks used for single-nucleus profiling”](wisp-study://open?library=L&paper=P&page=4&quote=MERFISH)"
        let markdown = "两种数据来自相邻切片 \(link)。所以它们能对上。\n\n短的 [P7 p.2](wisp-study://open?library=L&paper=P&page=2)。"
        let script = """
        wispRender(text, '', false);
        const out = [];
        for (const a of document.querySelectorAll('#answer a.cite')) {
          const rects = a.getClientRects(), next = a.nextSibling;
          const range = document.createRange(); range.setStart(next, 0); range.setEnd(next, 1);
          const stop = range.getBoundingClientRect(), last = rects[rects.length - 1];
          out.push([a.className, rects.length, next.data[0], Math.abs((stop.top + stop.bottom) / 2 - (last.top + last.bottom) / 2) < 4, stop.left >= last.right - 1, /^P7\\u00a0p\\.\\d\\S*( “|$)/.test(a.textContent)]);
        }
        return out;
        """
        let raw = try await view.callAsyncJavaScript(script, arguments: ["text": markdown], contentWorld: .page)
        let result = try XCTUnwrap(raw as? [[Any]])
        XCTAssertEqual(result.count, 2)
        XCTAssertEqual(result[0][0] as? String, "cite")
        XCTAssertGreaterThan(result[0][1] as? Int ?? 0, 1, "the long quotation wraps")
        XCTAssertEqual(result[0][2] as? String, "。")
        XCTAssertEqual(result[0][3] as? Bool, true, "the 。 is on the citation's last line")
        XCTAssertEqual(result[0][4] as? Bool, true, "right after it")
        XCTAssertEqual(result[0][5] as? Bool, true, "its label is kept on one line")
        XCTAssertEqual(result[1][0] as? String, "cite whole")
        XCTAssertEqual(result[1][1] as? Int, 1)
        XCTAssertEqual(result[1][3] as? Bool, true)
    }
}

/// A JavaScript string literal of a text, as the app writes one.
enum AnswerWebLiteral {
    static func of(_ text: String) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: [text])) ?? Data("[\"\"]".utf8)
        return String(String(decoding: data, as: UTF8.self).dropFirst().dropLast())
    }
}
