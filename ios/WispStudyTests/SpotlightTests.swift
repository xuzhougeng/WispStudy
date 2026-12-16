import CoreSpotlight
import XCTest
@testable import WispStudy

/// The papers the system's search is given, and what a tapped result opens.
final class SpotlightTests: XCTestCase {
    private let list: JSON = .object([
        "library": "植物根尖单细胞",
        "total": 3,
        "papers": .array([
            .object(["id": "P-1", "title": "A single-cell RNA sequencing profiles the developmental landscape of Arabidopsis root", "authors": "Zhang, Tian-Qi 等", "year": 2019, "journal": "Molecular Plant", "doi": "10.1016/j.molp.2019.04.004"]),
            .object(["id": "P-2", "title": "  ", "authors": "Nobody"]),
            .object(["id": "P-3", "title": "Cell Identity Along a Model Root Tip", "authors": "", "year": .null, "journal": "", "doi": ""]),
        ]),
    ])

    func testAListGivesEachTitledPaperWithItsLibrary() {
        let entries = Spotlight.entries(tool: "list_papers", args: ["library": "L-1", "query": "root"], answer: list, names: [:])
        XCTAssertEqual(entries.map(\.paper), ["P-1", "P-3"])
        XCTAssertEqual(entries[0].title, "A single-cell RNA sequencing profiles the developmental landscape of Arabidopsis root")
        XCTAssertEqual(entries[0].detail, "Zhang, Tian-Qi 等 · 2019 · Molecular Plant\n植物根尖单细胞")
        XCTAssertEqual(entries[0].keywords, ["10.1016/j.molp.2019.04.004", "植物根尖单细胞"])
        XCTAssertEqual(entries[1].detail, "植物根尖单细胞")
        XCTAssertEqual(entries[1].library, "L-1")
    }

    func testOnePaperTakesItsLibrarysNameFromHello() {
        let record: JSON = .object(["id": "P-9", "title": "Root hairs", "authors": "Li", "year": 2024, "journal": "Plant Cell"])
        let entries = Spotlight.entries(tool: "get_paper", args: ["library": "L-2", "paperId": "P-9"], answer: record, names: ["L-2": "根毛"])
        XCTAssertEqual(entries, [Spotlight.Entry(library: "L-2", paper: "P-9", title: "Root hairs", detail: "Li · 2024 · Plant Cell\n根毛", keywords: ["根毛"])])
    }

    func testOtherToolsAndAnswersWithoutALibraryGiveNothing() {
        XCTAssertTrue(Spotlight.entries(tool: "list_notes", args: ["library": "L-1"], answer: list, names: [:]).isEmpty)
        XCTAssertTrue(Spotlight.entries(tool: "list_papers", args: [:], answer: list, names: [:]).isEmpty)
    }

    /// The item's id is the paper's open link; a result tapped opens that paper, whatever its ids hold.
    func testATappedResultOpensItsPaper() throws {
        let entry = Spotlight.Entry(library: "C++ 书房", paper: "P-1+2", title: "T", detail: "", keywords: [])
        let item = Spotlight.item(entry)
        XCTAssertEqual(item.domainIdentifier, "C++ 书房")
        XCTAssertEqual(item.attributeSet.title, "T")
        let activity = NSUserActivity(activityType: CSSearchableItemActionType)
        activity.userInfo = [CSSearchableItemActivityIdentifier: item.uniqueIdentifier]
        XCTAssertEqual(Spotlight.opened(activity), OpenLink(library: "C++ 书房", paper: "P-1+2"))
        let other = NSUserActivity(activityType: "com.wisp.study.ios.other")
        other.userInfo = [CSSearchableItemActivityIdentifier: item.uniqueIdentifier]
        XCTAssertNil(Spotlight.opened(other))
    }
}
