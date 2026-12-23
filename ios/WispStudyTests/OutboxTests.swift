import XCTest
@testable import WispStudy

/// 待发箱: the items as files (kept, read again, in order, one outbox a pairing, done ones gone after a week), and their
/// sending through `RelayPeer` to a desk played by `FakeRelay` that answers `add` and `put` as docs/dev/mobile.md says.
final class OutboxTests: XCTestCase {
    let secret = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
    var relay: FakeRelay!
    var desk: Desk!
    var root: URL!

    /// The computer's side: `add` answered from a queue of answers, `put` held by upload as the computer holds it.
    final class Desk: @unchecked Sendable {
        let lock = NSLock()
        /// What the next `add`s answer (a frame's head without `v` and `re`); then `added`.
        var adds: [JSON] = []
        /// Every `add`'s text and id, in the order they came.
        var added: [(text: String, id: String)] = []
        /// The bytes held of each upload, and the answer of each taken in.
        var bytes: [String: Data] = [:]
        var finished: [String: JSON] = [:]
        /// Every part, as (upload, from, size, last).
        var parts: [(upload: String, from: Int, size: Int, last: Bool)] = []
        /// The part at this offset is answered `busy` once, written nowhere.
        var busyAt: Int?
        /// Every `put` is refused as a computer refuses a file it does not read.
        var refusePuts = false

        func answer(_ frame: Frame) -> [Frame] {
            let head = frame.head
            let id = head["id"]
            func reply(_ fields: JSON) -> [Frame] {
                var object = fields.object
                object["v"] = 1
                object["re"] = id
                return [Frame(head: .object(object))]
            }
            switch head["do"].text {
            case "add":
                let next: JSON = lock.withLock {
                    added.append((head["text"].text, id.text))
                    return adds.isEmpty ? ["ok": ["outcome": "added", "paperId": .string("P-" + head["text"].text), "title": .string("Title of " + head["text"].text), "pdf": "saved"]] : adds.removeFirst()
                }
                return reply(next)
            case "put":
                return reply(lock.withLock { put(head, frame.body) })
            default:
                return []
            }
        }

        private func put(_ head: JSON, _ body: Data) -> JSON {
            let upload = head["upload"].text
            let part = head["part"]
            let from = part["from"].int ?? -1, size = part["size"].int ?? 0, total = part["total"].int ?? 0, last = part["last"].bool ?? false
            parts.append((upload, from, size, last))
            if refusePuts { return ["error": "电脑只收 PDF 和参考文献文件。", "code": "refused"] }
            if let kept = finished[upload] { return ["ok": kept] }
            if let at = busyAt, at == from, size > 0 {
                busyAt = nil
                return ["error": "电脑正忙。", "code": "busy"]
            }
            var held = bytes[upload] ?? Data()
            guard size == body.count else { return ["error": "这一段的长度不对。", "code": "failed"] }
            if from == held.count, size > 0 {
                held.append(body)
                bytes[upload] = held
            }
            if last, held.count == total {
                guard sha256Hex(held) == part["sha256"].text else {
                    bytes[upload] = nil
                    return ["error": "文件传坏了。", "code": "failed"]
                }
                let row: JSON = ["outcome": "added", "paperId": "P-file", "title": "A paper from its PDF", "pdf": "had", "kind": "pdf"]
                finished[upload] = row
                return ["ok": row]
            }
            return ["ok": ["have": .number(Double(held.count))]]
        }
    }

    override func setUp() {
        let desk = Desk()
        self.desk = desk
        relay = FakeRelay(secret: secret) { desk.answer($0) }
        FakeRelay.current = relay
        root = FileManager.default.temporaryDirectory.appendingPathComponent("outbox-" + UUID().uuidString, isDirectory: true)
    }

    override func tearDown() {
        FakeRelay.current = nil
        try? FileManager.default.removeItem(at: root)
    }

    private func peer() throws -> RelayPeer {
        let pairing = Pairing(relay: URL(string: "https://relay.test/base")!, secret: Base64URL.encode(secret), name: "Mac", pairedAt: Date())
        return try XCTUnwrap(RelayPeer(pairing: pairing, session: FakeRelayProtocol.session(), deviceId: String(repeating: "b", count: 32), deviceName: "Test", watchNetwork: false))
    }

    private let roots = ShareState.Library(id: "L-1", name: "根尖")

    @MainActor
    private func outbox(room: String = "room-a") -> Outbox {
        let outbox = Outbox()
        outbox.use(OutboxStore(room: room, root: root))
        return outbox
    }

    /// A file of `count` bytes in the temporary folder.
    private func file(_ count: Int, name: String = "paper.pdf") throws -> URL {
        let url = root.appendingPathComponent("source-" + UUID().uuidString).appendingPathComponent(name)
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data((0..<count).map { UInt8(($0 * 7) % 251) }).write(to: url)
        return url
    }

    // MARK: the store

    func testItemsAreKeptAndReadAgainInTheOrderAdded() throws {
        let store = OutboxStore(room: "room-a", root: root)
        let now = Date()
        let second = store.add(text: "10.1000/b", library: roots, at: now)
        let first = store.add(text: "  10.1000/a\n", library: roots, at: now.addingTimeInterval(-60))
        let pdf = try store.add(copying: file(1000), name: "a/b:c.pdf", library: roots, at: now.addingTimeInterval(60))
        let again = OutboxStore(room: "room-a", root: root)
        XCTAssertEqual(again.all().map(\.id), [first.id, second.id, pdf.id])
        XCTAssertEqual(again.item(pdf.id)?.file, "a-b-c.pdf")
        XCTAssertEqual(again.item(pdf.id)?.size, 1000)
        XCTAssertEqual(again.fileURL(pdf).flatMap { try? Data(contentsOf: $0) }?.count, 1000, "the file was copied into the outbox")
        XCTAssertEqual(first.id.count, 32)
        XCTAssertEqual(again.item(first.id)?.shownName, "10.1000/a")
        var done = second
        done.state = .done
        done.title = "Roots"
        again.save(done)
        XCTAssertEqual(store.item(second.id), done)
        XCTAssertEqual(store.item(second.id)?.shownName, "Roots")
        store.remove(pdf.id)
        XCTAssertEqual(store.all().count, 2)
        XCTAssertFalse(FileManager.default.fileExists(atPath: store.folder.appendingPathComponent(pdf.id).path), "its file went with it")
        XCTAssertThrowsError(try store.add(copying: file(0), library: roots)) { XCTAssertEqual($0 as? OutboxStore.Refusal, .empty) }
    }

    func testEachPairingHasAnOutboxOfItsOwn() {
        let a = OutboxStore(room: "room-a", root: root)
        let b = OutboxStore(room: "room-b", root: root)
        a.add(text: "10.1000/a", library: roots)
        b.add(text: "10.1000/b", library: roots)
        XCTAssertEqual(a.all().map(\.text), ["10.1000/a"])
        XCTAssertEqual(b.all().map(\.text), ["10.1000/b"])
        a.forget()
        XCTAssertTrue(a.all().isEmpty)
        XCTAssertEqual(b.all().count, 1, "forgetting one pairing's outbox leaves the other's")

        let state = ShareState(room: "room-b", computer: "书房的 Mac", libraries: [roots], last: "L-1")
        OutboxStore.writeShare(state, root: root)
        XCTAssertEqual(OutboxStore.readShare(root: root), state)
        OutboxStore.writeShare(nil, root: root)
        XCTAssertNil(OutboxStore.readShare(root: root), "unpaired: the extension says to pair first")
    }

    func testDoneItemsGoAfterSevenDays() {
        let store = OutboxStore(room: "room-a", root: root)
        let now = Date()
        var old = store.add(text: "old", library: roots, at: now.addingTimeInterval(-9 * 86400))
        old.state = .done
        old.doneAt = now.addingTimeInterval(-8 * 86400)
        store.save(old)
        var recent = store.add(text: "recent", library: roots, at: now.addingTimeInterval(-9 * 86400))
        recent.state = .done
        recent.doneAt = now.addingTimeInterval(-6 * 86400)
        store.save(recent)
        let waiting = store.add(text: "waiting", library: roots, at: now.addingTimeInterval(-30 * 86400))
        store.prune(now: now)
        XCTAssertEqual(Set(store.all().map(\.id)), [recent.id, waiting.id], "only done items go, a week after they were done")
    }

    // MARK: sending

    @MainActor
    func testTextsGoAsAddsInOrderEachWithItsItemsId() async throws {
        let peer = try peer()
        let outbox = outbox()
        let items = ["10.1000/1", "10.1000/2", "10.1000/3"].compactMap { outbox.add(text: $0, library: roots) }
        XCTAssertEqual(outbox.open.count, 3)
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(desk.added.map(\.text), ["10.1000/1", "10.1000/2", "10.1000/3"], "in the order added")
        XCTAssertEqual(desk.added.map(\.id), items.map(\.id), "each add's request id is its item's id")
        XCTAssertTrue(outbox.items.allSatisfy { $0.state == .done })
        XCTAssertEqual(outbox.items.first?.title, "Title of 10.1000/1")
        XCTAssertEqual(outbox.items.first?.added?.pdf, .saved)
        XCTAssertTrue(outbox.open.isEmpty)
        let head = try XCTUnwrap(relay.heads.first { $0["do"].text == "add" })
        XCTAssertEqual(head["library"].text, "L-1")
        // Read again from the files, as a new launch does.
        let later = self.outbox()
        XCTAssertEqual(later.items.map(\.state), [.done, .done, .done])
        withExtendedLifetime(peer) {}
    }

    @MainActor
    func testWhatMayPassIsTriedAgainAndWhatWasNotRecognisedIsNot() async throws {
        let peer = try peer()
        let outbox = outbox()
        let start = Date()
        outbox.now = { start }
        desk.adds = [
            ["ok": ["outcome": "failed", "reason": "这个网页要先验证，过一会儿再试。"]],
            ["ok": ["outcome": "not_recognised", "reason": "没有在这段文字里认出文献。"]],
        ]
        let page = try XCTUnwrap(outbox.add(text: "https://example.org/post/1", library: roots))
        let words = try XCTUnwrap(outbox.add(text: "hello", library: roots))
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(page.id)?.state, .failed)
        XCTAssertEqual(outbox.item(page.id)?.reason, "这个网页要先验证，过一会儿再试。")
        XCTAssertEqual(outbox.item(page.id)?.tries, 1)
        XCTAssertEqual(outbox.item(page.id)?.nextTry, start.addingTimeInterval(60))
        XCTAssertEqual(outbox.item(words.id)?.state, .refused)
        XCTAssertFalse(outbox.hasDue, "a failure waits its minute; what was not recognised is not tried again")
        // The computer keeps its answer by the id it was asked by: the next attempt goes by a new one.
        let next = try XCTUnwrap(outbox.item(page.id)?.sendId)
        XCTAssertNotEqual(next, page.id)

        // A minute on, the failure is due; the refusal does not go.
        outbox.now = { start.addingTimeInterval(61) }
        XCTAssertTrue(outbox.hasDue)
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(page.id)?.state, .done)
        XCTAssertEqual(desk.added.map(\.id), [page.id, words.id, next])

        // 再试一次 on a refusal sends it again, by a new id too.
        outbox.retry(words.id)
        XCTAssertEqual(outbox.item(words.id)?.state, .waiting)
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(desk.added.count, 4)
        XCTAssertNotEqual(desk.added.last?.id, words.id)
        XCTAssertEqual(outbox.item(words.id)?.state, .done)
        withExtendedLifetime(peer) {}
    }

    /// Not answered (the relay out of reach): it waits for the computer, and goes again by the same id, so that a
    /// computer that had it already does not add it twice.
    @MainActor
    func testAnItemNotAnsweredWaitsAndGoesAgainByItsId() async throws {
        let peer = try peer()
        let outbox = outbox()
        let item = try XCTUnwrap(outbox.add(text: "10.1000/a", library: roots))
        relay.down = true
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(item.id)?.state, .waiting)
        XCTAssertEqual(outbox.item(item.id)?.tries, 0)
        XCTAssertEqual(outbox.item(item.id)?.sendId, item.id)
        relay.down = false
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(item.id)?.state, .done)
        XCTAssertEqual(desk.added.map(\.id), [item.id])
        withExtendedLifetime(peer) {}
    }

    @MainActor
    func testAnErrorIsReadAsWhatItMeansForTheItem() {
        XCTAssertEqual(OutboxSending.result(of: PeerError.away()), .unreached)
        XCTAssertEqual(OutboxSending.result(of: PeerError.offline()), .unreached)
        XCTAssertEqual(OutboxSending.result(of: CancellationError()), .unreached)
        XCTAssertEqual(OutboxSending.result(of: PeerError(code: .busy, message: "忙")), .again("忙"))
        XCTAssertEqual(OutboxSending.result(of: PeerError(code: .failed, message: "坏了")), .failed("坏了"))
        XCTAssertEqual(OutboxSending.result(of: PeerError(code: .refused, message: "不收")), .refused("不收"))
        XCTAssertEqual(OutboxSending.result(of: Added(["outcome": "held", "paperId": "P-1"])), .taken(Added(["outcome": "held", "paperId": "P-1"])))
        XCTAssertEqual(OutboxSending.result(of: Added(["outcome": "not_found", "reason": "没有这个 DOI"])), .refused("没有这个 DOI"))
        var item = OutboxItem(id: "x", library: "L", libraryName: "L", text: "t", at: Date(), state: .sending)
        Outbox.apply(.unreached, to: &item, at: Date())
        XCTAssertEqual(item.state, .waiting, "not reached: it waits for the computer, no try counted")
        XCTAssertEqual(item.tries, 0)
        for tries in 1...8 { Outbox.apply(.failed("x"), to: &item, at: Date(timeIntervalSince1970: 0)); XCTAssertEqual(item.tries, tries) }
        XCTAssertEqual(item.nextTry, Date(timeIntervalSince1970: 3600), "an hour at most between tries")
    }

    @MainActor
    func testAFileGoesInPartsAfterAProbeAndGoesOnFromWhatTheComputerHolds() async throws {
        let peer = try peer()
        let outbox = outbox()
        let total = 600_000
        let item = try outbox.add(file: file(total), library: roots)
        // The second part is answered busy: the attempt fails with the computer holding the first.
        desk.busyAt = PutPart.most
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(item.id)?.state, .failed)
        XCTAssertEqual(outbox.item(item.id)?.sent, PutPart.most, "how far it came")
        XCTAssertEqual(outbox.item(item.id)?.sendId, item.id, "busy: the upload goes on under its id")
        let sum = try XCTUnwrap(outbox.item(item.id)?.sha256)
        XCTAssertEqual(sum, sha256Hex(try Data(contentsOf: XCTUnwrap(OutboxStore(room: "room-a", root: root).fileURL(item)))))

        outbox.retry(item.id)
        await outbox.deliverNow(peer: peer)
        let done = try XCTUnwrap(outbox.item(item.id))
        XCTAssertEqual(done.state, .done)
        XCTAssertEqual(done.title, "A paper from its PDF")
        XCTAssertEqual(done.added?.kind, .pdf)
        XCTAssertEqual(done.sent, total)
        let parts = desk.parts.map { [$0.from, $0.size, $0.last ? 1 : 0] }
        XCTAssertEqual(parts, [
            [0, 0, 0], [0, PutPart.most, 0], [PutPart.most, PutPart.most, 0],
            // The second attempt: asked how far it came, then on from there.
            [0, 0, 0], [PutPart.most, PutPart.most, 0], [2 * PutPart.most, total - 2 * PutPart.most, 1],
        ])
        XCTAssertTrue(desk.parts.allSatisfy { $0.upload == item.id }, "every part of every attempt names the item")
        let head = try XCTUnwrap(relay.heads.first { $0["do"].text == "put" })
        XCTAssertEqual(head["library"].text, "L-1")
        XCTAssertEqual(head["name"].text, "paper.pdf")
        XCTAssertEqual(head["part"]["sha256"].text, sum)
        XCTAssertEqual(head["part"]["total"].int, total)
        XCTAssertEqual(desk.bytes[item.id]?.count, total)
        withExtendedLifetime(peer) {}
    }

    private let shown = ReadPage(url: "https://lab.example.org/2026", html: "<!DOCTYPE html><html><body><main><h1>一年综述</h1><p>湿实验绕不开。</p></main></body></html>",
                                 article: ReadArticle(title: "一年/综述", site: "实验室", date: "2026-12-17", text: "一年综述\n湿实验绕不开。", links: ["https://doi.org/10.1000/one"]))

    @MainActor
    func testAPageKeptAsItWasShownIsSentAsAFileWithItsAddress() async throws {
        let peer = try peer()
        let outbox = outbox()
        let item = try outbox.add(page: shown, library: roots, tag: " 知识库 ")
        XCTAssertFalse(item.unread, "read already")
        XCTAssertEqual(OutboxStore(room: "room-a", root: root).item(item.id), item, "kept as it is")
        XCTAssertEqual([item.file, item.shownName], ["一年-综述.html", "一年/综述"])
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(item.id)?.state, .done)
        let heads = relay.heads.filter { $0["do"].text == "put" }
        XCTAssertFalse(heads.isEmpty)
        XCTAssertTrue(heads.allSatisfy { $0["page"]["url"].text == shown.url && $0["tag"].text == "知识库" }, "every part names the page")
        XCTAssertEqual(desk.bytes[item.id], Data(shown.html.utf8))
        XCTAssertTrue(desk.added.isEmpty)
        withExtendedLifetime(peer) {}
    }

    @MainActor
    func testAComputerThatTakesNoPageIsSentItsWords() async throws {
        let peer = try peer()
        let outbox = outbox()
        desk.refusePuts = true
        let item = try outbox.add(page: shown, library: roots, tag: "知识库")
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(item.id)?.state, .done)
        XCTAssertEqual(desk.added.map(\.text), [shown.url])
        XCTAssertNotEqual(desk.added.first?.id, item.id, "the computer keeps its refusal by the upload's id")
        let head = try XCTUnwrap(relay.heads.first { $0["do"].text == "add" })
        XCTAssertEqual([head["article"]["title"].text, head["article"]["text"].text, head["tag"].text], [shown.article.title, shown.article.text, "知识库"])
        XCTAssertEqual(head["whole"].bool, true)
        withExtendedLifetime(peer) {}
    }

    @MainActor
    func testAFileTheComputerHoldsWholeIsAskedForWhatBecameOfIt() async throws {
        let peer = try peer()
        let outbox = outbox()
        let source = try file(1000, name: "refs.ris")
        let item = try outbox.add(file: source, library: roots)
        // The computer has every byte (the last part's answer was lost), not taken in yet.
        desk.bytes[item.id] = try Data(contentsOf: source)
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(item.id)?.state, .done)
        XCTAssertEqual(desk.parts.map { [$0.from, $0.size, $0.last ? 1 : 0] }, [[0, 0, 0], [1000, 0, 1]], "the last part of no bytes at the end")
        // Taken in already: the probe of another attempt is answered with what became of it.
        let finished = Added(["outcome": "added", "paperId": "P-file", "title": "A paper from its PDF", "pdf": "had", "kind": "pdf"])
        XCTAssertEqual(try RelayPeer.putAnswer(finished.json), .taken(finished))
        withExtendedLifetime(peer) {}
    }

    @MainActor
    func testAFileTheComputerDoesNotReadIsRefusedAndNotTriedAgain() async throws {
        let peer = try peer()
        let outbox = outbox()
        desk.refusePuts = true
        let item = try outbox.add(file: file(10, name: "notes.xml"), library: roots)
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(outbox.item(item.id)?.state, .refused)
        XCTAssertEqual(outbox.item(item.id)?.reason, "电脑只收 PDF 和参考文献文件。")
        XCTAssertFalse(outbox.hasDue)
        withExtendedLifetime(peer) {}
    }

    @MainActor
    func testItemsDoneWhileTheAppIsAwayAreToldOnceAndOneLeftSendingWaitsAgain() async throws {
        let peer = try peer()
        let outbox = outbox()
        final class Told { var ids: [[String]] = [] }
        let told = Told()
        outbox.told = { told.ids.append($0.map(\.id)) }
        outbox.active = false
        let a = try XCTUnwrap(outbox.add(text: "10.1000/a", library: roots))
        let b = try XCTUnwrap(outbox.add(text: "10.1000/b", library: roots))
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(told.ids, [[a.id, b.id]], "one notification for the items of one run")

        // An item left `sending` by a launch that was killed waits again when read.
        let store = OutboxStore(room: "room-a", root: root)
        var stuck = store.add(text: "10.1000/c", library: roots)
        stuck.state = .sending
        store.save(stuck)
        outbox.reload()
        XCTAssertEqual(outbox.item(stuck.id)?.state, .waiting)
        withExtendedLifetime(peer) {}
    }

    @MainActor
    func testTheDemosOutboxHasTwoItemsDoneAndOneWaitingAndSendsNothing() async {
        let outbox = Outbox()
        outbox.useDemo()
        XCTAssertEqual(outbox.items.map(\.state), [.done, .done, .waiting])
        XCTAssertEqual(outbox.open.count, 1)
        XCTAssertEqual(outbox.items[1].added?.papers.count, 1)
        XCTAssertNotNil(OutboxRow.route(outbox.items[0]))
        let demo = DemoPeer(pace: 0)
        await outbox.deliverNow(peer: demo)
        XCTAssertEqual(outbox.items.map(\.state), [.done, .done, .waiting], "nothing is sent in the demo")
    }

    // MARK: the answers

    /// A 公众号 article waits to be read in the app's web view, then goes with what was read; the computer never reads it.
    @MainActor
    func testAWeChatArticleIsReadOnThePhoneAndGoesWithTheAdd() async throws {
        let peer = try peer()
        let outbox = outbox()
        let shared = try XCTUnwrap(outbox.add(text: "读博第三年 https://mp.weixin.qq.com/s/AbC-123 来自微信", library: roots))
        let doi = try XCTUnwrap(outbox.add(text: "10.1000/x", library: roots))
        XCTAssertTrue(outbox.item(shared.id)?.unread == true)
        XCTAssertEqual(outbox.item(shared.id)?.wechat?.absoluteString, "https://mp.weixin.qq.com/s/AbC-123")
        XCTAssertEqual(outbox.toRead.map(\.id), [shared.id])
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(desk.added.map(\.id), [doi.id], "an article not read yet is not sent")
        XCTAssertEqual(outbox.item(shared.id)?.state, .waiting)

        let article = ReadArticle(title: "读博第三年的一点体会", site: "某某实验室", date: "2024-12-10", text: "第一段\n第二段 doi:10.1/x", links: ["https://doi.org/10.1/x"])
        outbox.read(shared.id, article)
        XCTAssertTrue(outbox.toRead.isEmpty)
        XCTAssertEqual(outbox.item(shared.id)?.title, "读博第三年的一点体会")
        // Kept with the item: read again from its file, as after a launch.
        XCTAssertEqual(OutboxStore(room: "room-a", root: root).item(shared.id)?.article, article)
        await outbox.deliverNow(peer: peer)
        XCTAssertEqual(desk.added.map(\.id), [doi.id, shared.id])
        let head = try XCTUnwrap(relay.heads.last { $0["do"].text == "add" })
        XCTAssertEqual(head["text"].text, "读博第三年 https://mp.weixin.qq.com/s/AbC-123 来自微信")
        XCTAssertEqual(head["article"]["title"].text, "读博第三年的一点体会")
        XCTAssertEqual(head["article"]["site"].text, "某某实验室")
        XCTAssertEqual(head["article"]["date"].text, "2024-12-10")
        XCTAssertEqual(head["article"]["text"].text, "第一段\n第二段 doi:10.1/x")
        XCTAssertEqual(head["article"]["links"], ["https://doi.org/10.1/x"])
        let plain = try XCTUnwrap(relay.heads.first { $0["do"].text == "add" })
        XCTAssertTrue(plain["article"].isNull, "an add that read nothing carries no article")
        withExtendedLifetime(peer) {}
    }

    @MainActor
    func testAnArticleKeptWholeAndATagGoWithTheAddAndAreKeptWithTheItem() async throws {
        let peer = try peer()
        let outbox = outbox()
        let page = try XCTUnwrap(outbox.add(text: "https://blog.example.org/roots", library: roots, keeping: Keeping(whole: true, tag: " 知识库 ")))
        let plain = try XCTUnwrap(outbox.add(text: "10.1000/plain", library: roots, keeping: Keeping()))
        XCTAssertEqual(OutboxStore(room: "room-a", root: root).item(page.id)?.keeping, Keeping(whole: true, tag: "知识库"), "kept with the item, trimmed")
        XCTAssertNil(outbox.item(plain.id)?.keeping, "a choice of nothing is not kept")
        desk.adds = [["ok": ["outcome": "added", "paperId": "P-A", "title": "讲根的文章", "kind": "article", "whole": true, "tag": "知识库",
                             "papers": [["outcome": "added", "paperId": "P-1", "title": "Roots"]], "article": ["title": "讲根的文章", "site": "博客"]]]]
        await outbox.deliverNow(peer: peer)
        let heads = relay.heads.filter { $0["do"].text == "add" }
        XCTAssertEqual(heads.first?["whole"].bool, true)
        XCTAssertEqual(heads.first?["tag"].text, "知识库")
        XCTAssertTrue(heads.last?["whole"].isNull == true && heads.last?["tag"].isNull == true, "an add that asks for neither carries neither")
        let added = try XCTUnwrap(outbox.item(page.id)?.added)
        XCTAssertTrue(added.whole)
        XCTAssertFalse(added.fromArticle, "the row is the article's, not its first paper's")
        XCTAssertEqual(added.tag, "知识库")
        XCTAssertEqual(added.papers.map(\.paper), ["P-1"])
        XCTAssertTrue(KeepingFields.holdsPage("看看 https://blog.example.org/roots"))
        XCTAssertFalse(KeepingFields.holdsPage("https://doi.org/10.1000/x"), "a DOI's link names a paper")
        XCTAssertFalse(KeepingFields.holdsPage("10.1000/x"))
        withExtendedLifetime(peer) {}
    }

    func testWeChatAddressesAreFoundInWhatWasShared() {
        XCTAssertEqual(WeChat.address(in: "https://mp.weixin.qq.com/s/abc")?.absoluteString, "https://mp.weixin.qq.com/s/abc")
        XCTAssertEqual(WeChat.address(in: "【文章】看看这个：https://mp.weixin.qq.com/s?__biz=MzA&mid=1。")?.absoluteString, "https://mp.weixin.qq.com/s?__biz=MzA&mid=1")
        XCTAssertNil(WeChat.address(in: "https://weixin.qq.com.example.com/s/abc"))
        XCTAssertNil(WeChat.address(in: "10.1038/s41586-020-2649-2"))
        XCTAssertNil(WeChat.address(in: "https://www.nature.com/articles/x"), "other addresses the computer reads itself")
    }

    func testWhatThePagesScriptSaidIsReadAndACheckIsNot() {
        let read = ArticleReader.article(from: #"{"title":"标题","site":"号","date":"2024-12-10","text":"  正文\n第二段 ","links":["https://doi.org/10.1/x","javascript:;","https://doi.org/10.1/x"],"check":false}"#)
        XCTAssertEqual(read, ReadArticle(title: "标题", site: "号", date: "2024-12-10", text: "正文\n第二段", links: ["https://doi.org/10.1/x"]))
        XCTAssertNil(ArticleReader.article(from: #"{"title":"","site":"","date":"","text":"环境异常","links":[],"check":true}"#), "a check is shown for the person to pass")
        XCTAssertNil(ArticleReader.article(from: #"{"title":"标题","site":"","date":"","text":"","links":[],"check":false}"#), "no words yet")
        XCTAssertNil(ArticleReader.article(from: "not json"))
        XCTAssertTrue(ArticleReader.script.contains("#js_content") && ArticleReader.script.contains("og:title") && ArticleReader.script.contains("nickname"))
    }

    @MainActor
    func testTheNewAnswersAreRead() throws {
        let article = Added(["outcome": "added", "paperId": "P-1", "title": "Roots", "pdf": "saved", "kind": "article",
                             "papers": [["outcome": "added", "paperId": "P-1", "title": "Roots", "pdf": "saved"], ["outcome": "held", "paperId": "P-2", "title": "Shoots", "pdf": "had"]],
                             "article": ["title": "根尖里的九类细胞", "site": "根尖读书会"]])
        XCTAssertEqual(article.kind, .article)
        XCTAssertEqual(article.papers.map(\.paper), ["P-1", "P-2"])
        XCTAssertEqual(article.papers.map(\.outcome), [.added, .held])
        XCTAssertEqual(article.papersIn, 2)
        XCTAssertEqual(article.articleTitle, "根尖里的九类细胞")
        XCTAssertEqual(article.articleSite, "根尖读书会")
        XCTAssertEqual(Added(["outcome": "added", "article": ["title": "T", "site": "S", "url": "https://mp.weixin.qq.com/s/x"]]).articleURL, "https://mp.weixin.qq.com/s/x")
        XCTAssertEqual(Added(article.json), article, "kept with the item and read again the same")

        let kept = Added(["outcome": "added", "paperId": "P-3", "title": "根尖里的九类细胞", "kind": "article", "article": ["title": "根尖里的九类细胞", "site": "根尖读书会"]])
        XCTAssertTrue(kept.papers.isEmpty)
        XCTAssertTrue(kept.inLibrary)
        var item = OutboxItem(id: "x", library: "L", libraryName: "L", text: "https://mp.weixin.qq.com/s/x", at: Date())
        Outbox.apply(.taken(kept), to: &item, at: Date())
        XCTAssertEqual(item.shownName, "根尖里的九类细胞")

        let references = Added(["outcome": "added", "paperId": "", "kind": "references", "count": 12, "held": 3])
        XCTAssertEqual(references.kind, .references)
        XCTAssertEqual(references.count, 12)
        XCTAssertEqual(references.held, 3)
        XCTAssertTrue(references.taken)
        XCTAssertFalse(references.inLibrary)
        var file = OutboxItem(id: "y", library: "L", libraryName: "根尖", file: "refs.ris", size: 9, at: Date())
        Outbox.apply(.taken(references), to: &file, at: Date())
        XCTAssertEqual(OutboxRow.route(file), .library(id: "L", name: "根尖"), "a file of references opens its library")

        XCTAssertEqual(try RelayPeer.putAnswer(["have": 262144]), .have(262144))
        XCTAssertEqual(try RelayPeer.putAnswer(["outcome": "held", "paperId": "P-9", "kind": "pdf"]), .taken(Added(["outcome": "held", "paperId": "P-9", "kind": "pdf"])))
        XCTAssertThrowsError(try RelayPeer.putAnswer(["later": true]))
        XCTAssertNil(Added(["outcome": "added", "kind": "later"]).kind, "a kind this app does not know is none")
    }
}
