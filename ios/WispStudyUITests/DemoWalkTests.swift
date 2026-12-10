import XCTest

/// Walks the demo as a reviewer would: from the welcome screen through a library, a paper, its PDF,
/// a question and its citation, and back out of the demo. Runs with the network off as well: the demo
/// asks nothing of it.
final class DemoWalkTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    func testTheDemoFromWelcomeToACitation() throws {
        let app = XCUIApplication()
        app.launchArguments += ["-AppleLanguages", "(zh-Hans)", "-AppleLocale", "zh_CN"]
        app.launch()

        // 欢迎 → 看看演示
        let demo = app.buttons["demo"]
        XCTAssertTrue(demo.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["scan"].exists)
        XCTAssertTrue(app.buttons["paste"].exists)
        demo.tap()
        XCTAssertTrue(app.otherElements["demo-banner"].waitForExistence(timeout: 5) || app.staticTexts["演示"].waitForExistence(timeout: 5))

        // The shelf → the library of the demo's paper
        let library = app.staticTexts["植物根尖单细胞"]
        XCTAssertTrue(library.waitForExistence(timeout: 10))
        library.tap()

        // The library's papers, with search
        let paper = app.staticTexts["Cell Identity Along a Model Root Tip: A Sample Single-Cell Atlas"]
        XCTAssertTrue(paper.waitForExistence(timeout: 10))
        paper.tap()

        // The paper: its record, its marks; then its PDF
        XCTAssertTrue(app.staticTexts["Wisp Study Demo Team"].waitForExistence(timeout: 10))
        let read = app.buttons["read-pdf"]
        XCTAssertTrue(read.waitForExistence(timeout: 5))
        read.tap()
        // At page 1, or where it was left the last time.
        let anyPage = app.navigationBars.staticTexts.matching(NSPredicate(format: "label MATCHES '第 [1-4] / 4 页'")).firstMatch
        XCTAssertTrue(app.otherElements["pdf"].waitForExistence(timeout: 20) || anyPage.waitForExistence(timeout: 20))
        XCTAssertTrue(anyPage.waitForExistence(timeout: 10))

        // Its outline goes to a heading's page; a search there counts the matches through the whole PDF.
        app.buttons["pdf-outline"].tap()
        let results = app.buttons["3 Results"]
        XCTAssertTrue(results.waitForExistence(timeout: 5))
        results.tap()
        XCTAssertTrue(app.navigationBars.staticTexts["第 3 / 4 页"].waitForExistence(timeout: 10))
        app.buttons["pdf-find"].tap()
        let field = app.textFields["pdf-search"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("quiescent")
        let count = app.staticTexts["pdf-search-count"]
        XCTAssertTrue(count.waitForExistence(timeout: 5))
        XCTAssertEqual(count.label, "3 / 5", "the first match on the page being read, of every match")
        app.buttons["pdf-search-done"].tap()
        app.navigationBars.buttons.element(boundBy: 0).tap()

        // A question about the paper, and its answer
        let ask = app.buttons["ask"]
        XCTAssertTrue(ask.waitForExistence(timeout: 5))
        ask.tap()
        let suggestion = app.buttons["suggestion"].firstMatch
        XCTAssertTrue(suggestion.waitForExistence(timeout: 5))
        suggestion.tap()
        XCTAssertTrue(app.buttons["tool-lines"].waitForExistence(timeout: 10))
        let send = app.buttons["send"]
        XCTAssertTrue(send.waitForExistence(timeout: 30), "the answer ends and the composer can send again")

        // Its citation opens the PDF at the page cited
        let cite = app.links.matching(NSPredicate(format: "label BEGINSWITH 'Demo 2026'")).firstMatch
        XCTAssertTrue(cite.waitForExistence(timeout: 10))
        cite.tap()
        XCTAssertTrue(app.navigationBars.staticTexts["第 3 / 4 页"].waitForExistence(timeout: 20))

        // Back to the shelf, and out of the demo
        app.buttons["leave-demo"].tap()
        XCTAssertTrue(app.buttons["demo"].waitForExistence(timeout: 5))
    }

    /// 添加文献 and 生成播客 in the demo: offered as with a computer, and each says the demo does not do it.
    @MainActor
    func testTheDemoNeitherAddsNorMakesAPodcast() throws {
        let app = XCUIApplication()
        app.launchArguments += ["-AppleLanguages", "(zh-Hans)", "-AppleLocale", "zh_CN", "-demo", "-fast"]
        app.launch()

        let library = app.staticTexts["植物根尖单细胞"]
        XCTAssertTrue(library.waitForExistence(timeout: 10))
        library.tap()

        // 添加文献: the sheet, a DOI, and the demo's refusal
        let add = app.buttons["add-paper"]
        XCTAssertTrue(add.waitForExistence(timeout: 10))
        add.tap()
        let field = app.textViews["add-text"].exists ? app.textViews["add-text"] : app.textFields["add-text"]
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("10.1038/s41586-020-2649-2")
        app.buttons["add"].tap()
        XCTAssertTrue(app.staticTexts["演示里不能往文献库里添加文献。"].waitForExistence(timeout: 10))
        app.buttons["取消"].tap()

        // 生成播客 on the paper that has no podcast: asked first, then the demo's refusal in the row
        let paper = app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'A single-cell RNA sequencing'")).firstMatch
        XCTAssertTrue(paper.waitForExistence(timeout: 10))
        paper.tap()
        let make = app.buttons["make-podcast"]
        XCTAssertTrue(make.waitForExistence(timeout: 10))
        make.tap()
        XCTAssertTrue(app.alerts["生成这篇的播客？"].waitForExistence(timeout: 5))
        app.alerts.buttons["生成"].tap()
        XCTAssertTrue(app.staticTexts["演示里不能生成播客：演示的文献已经带着一期播客。"].waitForExistence(timeout: 10))
        XCTAssertFalse(app.buttons["make-podcast-again"].exists, "a refusal is not offered again")
    }

    /// 待发箱 in the demo: the shelf's row, the list of two items done and one waiting, a done one opened; and the same
    /// list in 设置.
    @MainActor
    func testTheDemosOutbox() throws {
        let app = XCUIApplication()
        app.launchArguments += ["-AppleLanguages", "(zh-Hans)", "-AppleLocale", "zh_CN", "-demo", "-fast"]
        app.launch()

        let row = app.buttons["outbox-shelf"]
        XCTAssertTrue(row.waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["待发 1 项"].exists)
        row.tap()
        XCTAssertTrue(app.staticTexts["等电脑"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["根毛发育综述.pdf"].exists)
        XCTAssertTrue(app.staticTexts["认出 1 篇"].exists, "the article that named a paper")
        XCTAssertTrue(app.staticTexts["已在库里"].exists)
        let open = app.buttons.matching(identifier: "outbox-open")
        XCTAssertEqual(open.count, 2, "the two done items open what they became")
        // The newest first: the article, whose paper opens.
        open.element(boundBy: 0).tap()
        XCTAssertTrue(app.staticTexts["Wisp Study Demo Team"].waitForExistence(timeout: 10))

        // Back on the shelf, 设置 › 待发箱 is the same list.
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.buttons["settings"].tap()
        let settings = app.buttons["settings-outbox"]
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        XCTAssertTrue(app.staticTexts["等电脑"].waitForExistence(timeout: 5))
    }
}
