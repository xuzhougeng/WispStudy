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
        XCTAssertTrue(app.otherElements["pdf"].waitForExistence(timeout: 20) || app.navigationBars.staticTexts["第 1 / 4 页"].waitForExistence(timeout: 20))
        XCTAssertTrue(app.navigationBars.staticTexts["第 1 / 4 页"].waitForExistence(timeout: 10))
        app.navigationBars.buttons.element(boundBy: 0).tap()

        // A question about the paper, and its answer
        let ask = app.buttons["ask-paper"]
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
}
