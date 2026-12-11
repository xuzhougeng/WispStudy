import XCTest
@testable import WispStudy

/// A pairing with two relays (docs/dev/mobile.md, step 5): the far one and the computer's own on the local network,
/// both played by `FakeRelay` with one desk behind them (`FakeDesk`).
final class NearRelayTests: XCTestCase {
    let secret = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
    let farURL = URL(string: "https://relay.test/base")!
    let nearURL = URL(string: "http://192.168.1.20:4880")!
    var far: FakeRelay!
    var near: FakeRelay!
    var desk: FakeDesk!
    /// What the desk's `hello` says of the near relay: nil leaves the field out.
    let said = Box<JSON?>(nil)
    /// What the desk's `hello` says of the far relay it goes through now: nil leaves the field out.
    let relaySaid = Box<JSON?>(nil)

    override func setUp() {
        desk = FakeDesk()
        let said = self.said
        let relaySaid = self.relaySaid
        let answer: (Frame) -> [Frame] = { frame in
            let head = frame.head
            let id = head["id"]
            switch head["do"].text {
            case "hello":
                var ok: [String: JSON] = ["name": "书房的 Mac", "app": "0.34.0", "contract": 1, "libraries": []]
                if let near = said.value { ok["near"] = near }
                if let relay = relaySaid.value { ok["relay"] = relay }
                return [Frame(head: ["v": 1, "re": id, "ok": .object(ok)])]
            case "call":
                return [Frame(head: ["v": 1, "re": id, "ok": ["tool": head["tool"]]])]
            case "ask":
                // The beginning of the answer on the relay the question came by; the rest is said by the test.
                return [
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "started", "conversation": "C-1", "model": "m"]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "text", "add": "九"]]),
                ]
            default:
                return []
            }
        }
        far = FakeRelay(secret: secret, desk: answer)
        near = FakeRelay(secret: secret, desk: answer)
        far.shared = desk
        near.shared = desk
        FakeRelay.byHost = ["relay.test": far, "192.168.1.20": near]
    }

    override func tearDown() {
        far.down = true
        near.down = true
        FakeRelay.byHost = [:]
    }

    private func peer(near: URL? = nil, local: Bool = true, learnt: Box<[URL?]>? = nil) throws -> RelayPeer {
        let pairing = Pairing(relay: farURL, secret: Base64URL.encode(secret), name: "Mac", pairedAt: Date(), near: near)
        return try XCTUnwrap(RelayPeer(pairing: pairing, session: FakeRelayProtocol.session(), deviceId: String(repeating: "b", count: 32), deviceName: "Test", watchNetwork: false, localNetwork: local) { url in
            learnt?.change { $0.append(url) }
        })
    }

    private func calls(_ relay: FakeRelay) -> [String] {
        relay.heads.filter { $0["do"].text == "call" }.map { $0["tool"].text }
    }

    /// The reach as it changes, read in the background.
    private func reaches(_ peer: RelayPeer) -> Box<[Reach]> {
        let seen = Box<[Reach]>([])
        let stream = peer.reach()
        Task { for await reach in stream { seen.change { $0.append(reach) } } }
        return seen
    }

    func testTheNearRelayIsChosenOnTheLocalNetwork() async throws {
        let peer = try peer(near: nearURL)
        let reach = reaches(peer)
        let answer = try await peer.call("one", [:])
        XCTAssertEqual(answer.json["tool"].text, "one")
        XCTAssertEqual(calls(near), ["one"])
        XCTAssertTrue(far.requests.isEmpty, "the far relay is not used: \(far.requests)")
        XCTAssertEqual(near.probes, 1)
        try await eventually { reach.value.last == .direct }
    }

    func testTheFarRelayWhenThereIsNoNearOne() async throws {
        let alone = try peer()
        let reach = reaches(alone)
        _ = try await alone.call("alone", [:])
        XCTAssertEqual(calls(far), ["alone"])
        XCTAssertEqual(near.probes, 0)
        try await eventually { reach.value.last == .relayed }
    }

    func testTheFarRelayOffTheLocalNetworkAndTheNearOneBackOnIt() async throws {
        let cellular = try peer(near: nearURL, local: false)
        _ = try await cellular.call("cellular", [:])
        XCTAssertEqual(calls(far), ["cellular"])
        XCTAssertEqual(near.probes, 0, "off Wi-Fi the near relay is not even asked")
        XCTAssertTrue(near.requests.isEmpty)

        // On Wi-Fi again: chosen again, the near relay answers.
        await cellular.network(local: true)
        _ = try await cellular.call("home", [:])
        XCTAssertEqual(calls(near), ["home"])
    }

    func testANearRelayThatDoesNotAnswerIsLeftForTheFarOne() async throws {
        near.down = true
        let peer = try peer(near: nearURL)
        _ = try await peer.call("far", [:])
        XCTAssertEqual(calls(far), ["far"])
    }

    func testARequestTheNearRelayLostIsSentAgainOnTheFarOne() async throws {
        let peer = try peer(near: nearURL)
        let reach = reaches(peer)
        _ = try await peer.hello()
        XCTAssertEqual(near.heads.count, 1)
        // The near relay takes the request and dies with it before the desk read it.
        near.swallowPosts = true
        let posts = near.requests.filter { $0.hasPrefix("POST") }.count
        let call = Task { try await peer.call("again", [:]) }
        try await eventually { self.near.requests.filter { $0.hasPrefix("POST") }.count > posts }
        near.down = true
        let answer = try await call.value
        XCTAssertEqual(answer.json["tool"].text, "again")
        XCTAssertEqual(calls(far), ["again"], "sent again once, on the far relay")
        XCTAssertTrue(far.heads.contains { $0["do"].text == "hello" }, "hello said on the relay moved to")
        try await eventually { reach.value.last == .relayed }
    }

    /// Rule 8: the desk read the request on the near relay and answered there, and the relay died before the phone
    /// heard back. Sent again with its id by the far one, it is answered again there, not passed over.
    func testARequestAnsweredOnADeadRelayIsAnsweredAgainOnTheOtherOne() async throws {
        let peer = try peer(near: nearURL)
        _ = try await peer.hello()
        near.dieAfterNextPost = true
        let answer = try await peer.call("twice", [:])
        XCTAssertEqual(answer.json["tool"].text, "twice")
        XCTAssertEqual(calls(near), ["twice"], "the desk read it on the near relay")
        XCTAssertEqual(calls(far), ["twice"], "and again on the far one")
        XCTAssertEqual(near.heads.last { $0["do"].text == "call" }?["id"], far.heads.last { $0["do"].text == "call" }?["id"], "with the same id")
    }

    func testAPostLostOnTheNearRelayGoesToTheFarOne() async throws {
        let peer = try peer(near: nearURL)
        _ = try await peer.hello()
        near.down = true
        let answer = try await peer.call("moved", [:])
        XCTAssertEqual(answer.json["tool"].text, "moved")
        XCTAssertEqual(calls(far), ["moved"])
        XCTAssertEqual(far.heads.filter { $0["do"].text == "call" }.map { $0["id"].text }.count, 1)
    }

    /// The near relay goes silent with requests in flight (Wi-Fi dropped without a word): nothing fails until their
    /// timeouts. When the phone moves, they are not left to those timeouts: each is sent again on the far relay
    /// at once and answered there.
    func testRequestsHangingOnASilentNearRelayGoToTheFarOneOnAChange() async throws {
        let peer = try peer(near: nearURL)
        _ = try await peer.hello()
        near.hangs = true
        let tools = ["one", "two", "three", "four", "five"]
        let answers = Box<[String]>([])
        let calls = tools.map { tool in Task { let answer = try await peer.call(tool, [:]); answers.change { $0.append(answer.json["tool"].text) } } }
        try await eventually { self.near.requests.filter { $0.hasPrefix("POST") }.count >= 4 }
        let started = Date()
        await peer.network(local: false)
        try await eventually(seconds: 5) { answers.value.count == tools.count }
        XCTAssertLessThan(Date().timeIntervalSince(started), 5)
        XCTAssertEqual(Set(answers.value), Set(tools))
        XCTAssertEqual(self.calls(far).sorted(), tools.sorted(), "each sent once on the far relay")
        for call in calls { try await call.value }
    }

    func testTheNearRelayIsLearntFromHelloAndForgottenOnNull() async throws {
        let learnt = Box<[URL?]>([])
        let peer = try peer(learnt: learnt)
        let reach = reaches(peer)
        said.value = .string(nearURL.absoluteString)
        let hello = try await peer.hello()
        XCTAssertEqual(hello.near, .at(nearURL))
        XCTAssertEqual(learnt.value, [nearURL])
        try await eventually { reach.value.last == .direct }
        _ = try await peer.call("near", [:])
        XCTAssertEqual(calls(near), ["near"])

        said.value = .null
        _ = try await peer.hello()
        XCTAssertEqual(learnt.value, [nearURL, nil])
        try await eventually { reach.value.last == .relayed }
        _ = try await peer.call("far", [:])
        XCTAssertEqual(calls(far), ["far"])

        // A computer that does not say leaves what the phone knows.
        said.value = nil
        _ = try await peer.hello()
        XCTAssertEqual(learnt.value, [nearURL, nil])
    }

    func testAnAskEndsFromDoneAfterAChange() async throws {
        let peer = try peer(near: nearURL)
        let asking = peer.ask(Question(library: "L-1", paper: nil, conversation: nil, text: "几类？"))
        let events = Box<[AskEvent]>([])
        let reading = Task { for await event in asking.events { events.change { $0.append(event) } } }
        try await eventually { events.value.count == 2 }
        // The near relay goes; what the desk sent there meanwhile is lost.
        near.down = true
        near.deskSays(Frame(head: ["v": 1, "re": .string(asking.id), "event": ["kind": "text", "add": "类"]]))
        // The phone moves to the far relay and says hello there; the desk sends the rest that way.
        try await eventually(seconds: 15) { self.desk.lastRelay === self.far }
        desk.says(Frame(head: ["v": 1, "re": .string(asking.id), "event": ["kind": "done", "conversation": "C-1", "stopped": false, "shown": "九类细胞"]]))
        await reading.value
        XCTAssertEqual(events.value, [
            .started(conversation: "C-1", model: "m"),
            .text("九"),
            .done(conversation: "C-1", stopped: false, shown: "九类细胞"),
        ])
    }

    /// The answer ended while the near relay was gone, its `done` lost there: the ask, sent again by the far relay,
    /// brings its last frame (rule 8), and the answer ends from it.
    func testAnAskThatEndedWhileMovingEndsFromItsLastFrameSentAgain() async throws {
        let peer = try peer(near: nearURL)
        let asking = peer.ask(Question(library: "L-1", paper: nil, conversation: nil, text: "几类？"))
        let events = Box<[AskEvent]>([])
        let reading = Task { for await event in asking.events { events.change { $0.append(event) } } }
        try await eventually { events.value.count == 2 }
        near.down = true
        let done = Frame(head: ["v": 1, "re": .string(asking.id), "event": ["kind": "done", "conversation": "C-1", "stopped": false, "shown": "九类细胞"]])
        near.deskSays(done)
        desk.end(asking.id, with: done)
        await reading.value
        XCTAssertEqual(events.value.last, .done(conversation: "C-1", stopped: false, shown: "九类细胞"))
        XCTAssertEqual(far.heads.filter { $0["do"].text == "ask" }.map { $0["id"].text }, [asking.id], "the ask sent again, with its id, by the far relay")
    }

    func testTheOnlyRelayOnTheLocalNetworkSaysHowToAllowIt() async throws {
        let pairing = Pairing(relay: nearURL, secret: Base64URL.encode(secret), name: "Mac", pairedAt: Date())
        let peer = try XCTUnwrap(RelayPeer(pairing: pairing, session: FakeRelayProtocol.session(), deviceId: String(repeating: "b", count: 32), watchNetwork: false))
        let reach = reaches(peer)
        _ = try await peer.call("own", [:])
        XCTAssertEqual(calls(near), ["own"])
        try await eventually { reach.value.last == .localOnly }
        near.down = true
        do { _ = try await peer.call("gone", [:]); XCTFail() } catch let error as PeerError {
            XCTAssertEqual(error.code, .offline)
            // The message of the near relay, in whatever language the phone speaks: not the far relay's.
            XCTAssertEqual(error.message, PeerError.offlineNear().message)
            XCTAssertNotEqual(error.message, PeerError.offline().message)
        }
    }

    /// A pairing made while the computer ran its own relay alone, told by `hello` of the far relay the computer goes
    /// through now: it takes it as its far relay, keeps it with the pairing, and when the computer's own is out of reach
    /// goes on through it.
    func testAPairingOnTheLocalNetworkAloneLearnsTheFarRelayFromHello() async throws {
        let pairing = Pairing(relay: nearURL, secret: Base64URL.encode(secret), name: "Mac", pairedAt: Date())
        let kept = Box<[URL]>([])
        let peer = try XCTUnwrap(RelayPeer(pairing: pairing, session: FakeRelayProtocol.session(), deviceId: String(repeating: "b", count: 32), watchNetwork: false, onRelay: { url in kept.change { $0.append(url) } }))
        let reach = reaches(peer)
        // An older computer, or one with no relay elsewhere: nothing changes.
        _ = try await peer.hello()
        try await eventually { reach.value.last == .localOnly }
        XCTAssertTrue(kept.value.isEmpty)

        relaySaid.value = .string(farURL.absoluteString)
        said.value = .string(nearURL.absoluteString)
        let hello = try await peer.hello()
        XCTAssertEqual(hello.relay, farURL)
        XCTAssertEqual(kept.value, [farURL])
        // On the local network the computer's own relay is still the one used, now as the near one.
        try await eventually { reach.value.last == .direct }
        _ = try await peer.call("home", [:])
        XCTAssertEqual(calls(near), ["home"])

        // Away from it: the far relay.
        near.down = true
        let answer = try await peer.call("away", [:])
        XCTAssertEqual(answer.json["tool"].text, "away")
        XCTAssertEqual(calls(far), ["away"])
        try await eventually { reach.value.last == .relayed }
        // Told again, nothing more is kept.
        _ = try await peer.hello()
        XCTAssertEqual(kept.value, [farURL])
    }

    /// The computer's relays gone, and back: the requests and the poll that find them gone, and the network changing,
    /// choose the relay again all at once. Each waits for the choice before it, and none holds the link while it waits
    /// (one spun on a choice already made, and every request and the presence stood still until the app was opened
    /// again); the presence is seen to come back by itself, and a request is answered.
    func testTheComputerGoneAndBackIsSeenAgainAfterChoicesThatOverlap() async throws {
        let peer = try peer(near: nearURL)
        let states = Box<[Presence]>([])
        let stream = peer.presence()
        Task { for await state in stream { states.change { $0.append(state) } } }
        _ = try await peer.call("before", [:])
        near.down = true
        far.down = true
        for n in 0..<6 { Task { _ = try? await peer.call("away-\(n)", [:]) } }
        for _ in 0..<24 { Task { await peer.network(local: true) } }
        try await eventually { states.value.last == .offline }
        try await Task.sleep(for: .seconds(3))
        near.down = false
        far.down = false
        try await eventually(seconds: 25) { states.value.last == .here }
        let answered = Box(false)
        Task { if (try? await peer.call("after", [:])) != nil { answered.value = true } }
        try await eventually { answered.value }
    }

    private func eventually(seconds: Double = 10, _ condition: @escaping () -> Bool) async throws {
        let end = Date().addingTimeInterval(seconds)
        while !condition() {
            if Date() > end { XCTFail("not within \(seconds) s"); throw CancellationError() }
            try await Task.sleep(for: .milliseconds(50))
        }
    }
}

/// A value read and changed from any thread.
final class Box<T>: @unchecked Sendable {
    private let lock = NSLock()
    private var held: T
    init(_ value: T) { held = value }
    var value: T {
        get { lock.withLock { held } }
        set { lock.withLock { held = newValue } }
    }
    func change(_ body: (inout T) -> Void) { lock.withLock { body(&held) } }
}
