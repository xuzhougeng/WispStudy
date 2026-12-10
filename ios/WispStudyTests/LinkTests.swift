import XCTest
@testable import WispStudy

final class LinkTests: XCTestCase {
    func testAPairingLinkIsRead() throws {
        let secret = Data((0..<32).map { UInt8($0) })
        let link = "wisp-study://pair?relay=https%3A%2F%2Frelay.example.org%2Fwisp&secret=\(Base64URL.encode(secret))&name=%E5%8A%9E%E5%85%AC%E5%AE%A4%E7%9A%84%20Mac"
        let pairing = try PairingLink.parse(link).get()
        XCTAssertEqual(pairing.relay.absoluteString, "https://relay.example.org/wisp")
        XCTAssertEqual(pairing.secret, secret)
        XCTAssertEqual(pairing.name, "办公室的 Mac")
    }

    /// As the computer writes one (`remote::Link::url`): all but `A-Za-z0-9-._~` percent-encoded, an `http` relay
    /// on this computer allowed in a debug build; a bare `+` is itself.
    func testAPairingLinkAsTheComputerWritesIt() throws {
        let secret = Base64URL.encode(Data(repeating: 9, count: 32))
        let pairing = try PairingLink.parse("wisp-study://pair?relay=http%3A%2F%2F127.0.0.1%3A4879&secret=\(secret)&name=C%2B%2B%20%E4%B9%A6%E6%88%BF").get()
        XCTAssertEqual(pairing.relay.absoluteString, "http://127.0.0.1:4879")
        XCTAssertEqual(pairing.name, "C++ 书房")
        XCTAssertEqual(try PairingLink.parse("wisp-study://pair?relay=https%3A%2F%2Fr.org&secret=\(secret)&name=a+b").get().name, "a+b")
    }

    func testABadPairingLinkSaysWhy() {
        XCTAssertEqual(PairingLink.parse("https://example.org").failure, .notALink)
        XCTAssertEqual(PairingLink.parse("wisp-study://open?library=L&paper=P").failure, .notALink)
        XCTAssertEqual(PairingLink.parse("wisp-study://pair?relay=https%3A%2F%2Fr.org&secret=AAEC").failure, .badSecret)
        let secret = Base64URL.encode(Data(repeating: 7, count: 32))
        XCTAssertEqual(PairingLink.parse("wisp-study://pair?relay=ftp%3A%2F%2Fr.org&secret=\(secret)").failure, .badRelay)
        XCTAssertEqual(PairingLink.parse("wisp-study://pair?secret=\(secret)").failure, .badRelay)
    }

    func testAnOpenLinkIsReadAsTheDesktopReadsIt() throws {
        let link = try XCTUnwrap(OpenLink("wisp-study://open?library=%E6%A0%B9+%E5%B0%96&paper=P-2&page=5&file=R-9&quote=nine+groups%20of%20cells"))
        XCTAssertEqual(link.library, "根 尖")
        XCTAssertEqual(link.paper, "P-2")
        XCTAssertEqual(link.page, 5)
        XCTAssertEqual(link.file, "R-9")
        XCTAssertEqual(link.quote, "nine groups of cells")
        XCTAssertNil(OpenLink("wisp-study://open?paper=P"))
        XCTAssertNil(OpenLink("wisp-study://open?library=L"))
        XCTAssertNotNil(OpenLink("WISP-STUDY://open?library=L&figure=F"))
    }

    func testAnOpenLinkGoesThereAndBack() throws {
        let link = OpenLink(library: "L-1", paper: "P-2", page: 3, file: "R-4", quote: "a + b = c, 50% & more")
        XCTAssertEqual(OpenLink(link.address), link)
    }

    func testBase64URLWithoutPadding() {
        XCTAssertEqual(Base64URL.encode(Data([0xfb, 0xff])), "-_8")
        XCTAssertEqual(Base64URL.decode("-_8"), Data([0xfb, 0xff]))
        XCTAssertNil(Base64URL.decode("+/8"), "plain base64 is not base64url")
    }

    func testRelayFramesAreReadAndATruncatedOneIsNot() throws {
        var data = Data()
        for (seq, body) in [(UInt64(1), Data("ab".utf8)), (UInt64(2), Data())] {
            withUnsafeBytes(of: seq.bigEndian) { data.append(contentsOf: $0) }
            withUnsafeBytes(of: UInt32(body.count).bigEndian) { data.append(contentsOf: $0) }
            data.append(body)
        }
        let frames = try XCTUnwrap(relayFrames(data))
        XCTAssertEqual(frames.map(\.seq), [1, 2])
        XCTAssertEqual(frames[0].bytes, Data("ab".utf8))
        XCTAssertNil(relayFrames(data.dropLast(1)), "a frame that ends early")
        XCTAssertNil(relayFrames(Data([0, 0, 0])))
    }
}

extension Result {
    var failure: Failure? { if case .failure(let f) = self { f } else { nil } }
}

/// Step 5: the near relay in the pairing link and in `hello`, and which relays the app takes.
final class NearLinkTests: XCTestCase {
    func testAPairingLinkMayNameANearRelay() throws {
        let secret = Base64URL.encode(Data(repeating: 3, count: 32))
        let both = try PairingLink.parse("wisp-study://pair?relay=https%3A%2F%2Frelay.example.org&secret=\(secret)&name=Mac&near=http%3A%2F%2Fstudy-mac.local%3A4880").get()
        XCTAssertEqual(both.relay.absoluteString, "https://relay.example.org")
        XCTAssertEqual(both.near?.absoluteString, "http://study-mac.local:4880")
        XCTAssertNil(try PairingLink.parse("wisp-study://pair?relay=https%3A%2F%2Fr.org&secret=\(secret)").get().near)
        // A near relay the app may not use is passed over; the link is taken for its far one.
        XCTAssertNil(try PairingLink.parse("wisp-study://pair?relay=https%3A%2F%2Fr.org&secret=\(secret)&near=http%3A%2F%2Fexample.org").get().near)
        // The computer's own relay as the only one: plain http on the local network, in every build.
        XCTAssertEqual(try PairingLink.parse("wisp-study://pair?relay=http%3A%2F%2F192.168.1.20%3A4880&secret=\(secret)").get().relay.host(), "192.168.1.20")
        XCTAssertEqual(PairingLink.parse("wisp-study://pair?relay=http%3A%2F%2Frelay.example.org&secret=\(secret)").failure, .badRelay)
    }

    func testPlainHttpOnlyOnTheLocalNetwork() {
        let takes = { (text: String) in RelayAddress.usable(URL(string: text)!) }
        for local in ["http://10.0.0.5:4880", "http://172.16.0.1", "http://172.31.255.1", "http://192.168.1.20:4880", "http://169.254.3.4", "http://mac.local", "http://Mac.Local.:4880", "http://[fe80::1]:4880", "http://[fd12:3456::1]", "https://anything.example.org"] {
            XCTAssertTrue(takes(local), local)
        }
        for remote in ["http://172.32.0.1", "http://8.8.8.8", "http://example.org", "http://local", "http://[2001:db8::1]", "http://192.168.1", "ftp://192.168.1.20"] {
            XCTAssertFalse(takes(remote), remote)
        }
        // This Mac, for the simulator: a debug build only (the tests are one).
        XCTAssertTrue(takes("http://127.0.0.1:4879"))
        XCTAssertTrue(takes("http://localhost:4879"))
        XCTAssertTrue(takes("http://[::1]:4879"))
    }

    func testHelloSaysTheNearRelayInThreeWays() {
        XCTAssertEqual(Hello(["name": "Mac"]).near, .unsaid)
        XCTAssertEqual(Hello(["name": "Mac", "near": .null]).near, .none)
        XCTAssertEqual(Hello(["name": "Mac", "near": "http://192.168.1.20:4880"]).near, .at(URL(string: "http://192.168.1.20:4880")!))
        XCTAssertEqual(Hello(["name": "Mac", "near": "http://example.org"]).near, .unsaid, "a relay the app may not use")
        // The far relay the computer goes through now: taken when the app may use it; null, none or another not.
        XCTAssertEqual(Hello(["name": "Mac", "relay": "https://relay.example.org"]).relay, URL(string: "https://relay.example.org"))
        XCTAssertNil(Hello(["name": "Mac"]).relay)
        XCTAssertNil(Hello(["name": "Mac", "relay": .null]).relay)
        XCTAssertNil(Hello(["name": "Mac", "relay": "http://example.org"]).relay, "a relay the app may not use")
    }

    func testAPairingKeptByAnEarlierBuildHasNoNearRelay() throws {
        let old = Data(#"{"relay":"https:\/\/r.org","secret":"abc","name":"Mac","pairedAt":0}"#.utf8)
        let pairing = try JSONDecoder().decode(Pairing.self, from: old)
        XCTAssertNil(pairing.near)
        var kept = pairing
        kept.near = URL(string: "http://mac.local:4880")
        XCTAssertEqual(try JSONDecoder().decode(Pairing.self, from: JSONEncoder().encode(kept)).near, kept.near)
    }
}
