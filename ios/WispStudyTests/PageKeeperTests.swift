import WebKit
import XCTest
@testable import WispStudy

/// 收这一页: what `Web/page.js` takes of a page in a real web view, and which addresses are opened for it.
@MainActor
final class PageKeeperTests: XCTestCase {
    private var window: UIWindow?

    override func tearDown() async throws {
        window?.isHidden = true
        window = nil
    }

    /// `late`: the view has no size when it is asked, and gets it a second after.
    private func read(_ body: String, late: Bool = false) async throws -> ReadPage? {
        let web = PageWeb()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 700))
        web.view.frame = late ? .zero : window.bounds
        window.addSubview(web.view)
        window.isHidden = false
        self.window = window
        let html = "<html><head><meta name='viewport' content='width=device-width'><title>一年综述</title><meta property='og:site_name' content='实验室'></head><body>\(body)</body></html>"
        web.view.loadHTMLString(html, baseURL: URL(string: "https://lab.example.org/2026"))
        for _ in 0..<100 {
            try await Task.sleep(for: .milliseconds(100))
            if !web.view.isLoading, web.view.url != nil, (try? await web.view.evaluateJavaScript("document.readyState")) as? String == "complete" { break }
        }
        if late {
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(1))
                web.view.frame = window.bounds
            }
        }
        return await web.read()
    }

    private let main = "<main><h1>一年综述</h1><p>湿实验绕不开。<a href='/more'>更多</a></p><p style='display:none'>还没点开的</p><script>document.querySelector('main').insertAdjacentHTML('beforeend', '<h2>脚本写的一节</h2>')</script></main>"

    func testAPageIsTakenAsItsScriptsLeftIt() async throws {
        let read = try await read(main + "<div role='dialog' hidden>关着的弹窗</div>")
        let page = try XCTUnwrap(read)
        XCTAssertEqual([page.article.title, page.article.site, page.url], ["一年综述", "实验室", "https://lab.example.org/2026"])
        XCTAssertTrue(page.html.contains("脚本写的一节") && page.html.contains("https://lab.example.org/more"))
        XCTAssertFalse(page.html.contains("还没点开的") || page.html.contains("关着的弹窗") || page.html.contains("<script"))
        XCTAssertEqual(page.article.links, ["https://lab.example.org/more"])
    }

    func testAnOpenDialogIsTakenAlone() async throws {
        let words = String(repeating: "这一篇的精读。", count: 40)
        // Said to be a dialog, and one that only stands over the page.
        for said in ["role='dialog' aria-modal='true'", ""] {
            let read = try await read(main + "<div \(said) style='position:fixed;inset:20px;background:#fff;overflow:auto'><button>关闭</button><h2>一篇精读</h2><p>\(words)</p></div>")
            let page = try XCTUnwrap(read)
            XCTAssertEqual(page.article.title, "一篇精读")
            XCTAssertTrue(page.html.contains("这一篇的精读"))
            XCTAssertFalse(page.html.contains("湿实验绕不开") || page.html.contains("关闭"))
        }
    }

    func testADialogIsFoundThoughThePageHadNoSizeYet() async throws {
        let words = String(repeating: "这一篇的精读。", count: 40)
        let read = try await read(main + "<div role='dialog' style='position:fixed;inset:20px;background:#fff;overflow:auto'><h2>一篇精读</h2><p>\(words)</p></div>", late: true)
        XCTAssertEqual(read?.article.title, "一篇精读")
    }

    func testAPageWithNothingToReadIsNotTaken() async throws {
        let empty = try await read("<main></main>")
        XCTAssertNil(empty)
    }

    func testTheAddressOpened() {
        XCTAssertEqual(PageAddress.first(in: "看看 https://lab.example.org/2026-ai。")?.absoluteString, "https://lab.example.org/2026-ai")
        XCTAssertNil(PageAddress.first(in: "https://mp.weixin.qq.com/s/abc"))
        XCTAssertNil(PageAddress.first(in: "10.1000/one"))
    }
}
