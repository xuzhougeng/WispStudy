import Foundation

/// `wisp-study://open?library=…&paper=…&page=…&file=…&quote=…`: where a citation in an answer points
/// (`remote::shown`), or `&figure=…` for a figure of the 图片库. Read as `openlink::parse` reads it:
/// `%XX` and `+` undone, a library and a paper or a figure required.
struct OpenLink: Hashable, Sendable {
    var library: String
    var paper: String = ""
    /// From 1; 0 when the link names no page.
    var page: Int = 0
    /// The PDF's id, as `get_paper` gives a file; empty for the paper's first PDF.
    var file: String = ""
    var quote: String = ""
    var figure: String = ""

    init(library: String, paper: String = "", page: Int = 0, file: String = "", quote: String = "", figure: String = "") {
        self.library = library; self.paper = paper; self.page = page; self.file = file; self.quote = quote; self.figure = figure
    }

    init?(_ address: String) {
        guard let query = schemeQuery(address, host: "open", plusIsSpace: true) else { return nil }
        library = query["library"] ?? ""
        paper = query["paper"] ?? ""
        page = Int(query["page"]?.trimmingCharacters(in: .whitespaces) ?? "") ?? 0
        file = query["file"] ?? ""
        quote = query["quote"] ?? ""
        figure = query["figure"] ?? ""
        let named = { (text: String) in !text.trimmingCharacters(in: .whitespaces).isEmpty }
        guard named(library), named(paper) || named(figure) else { return nil }
    }

    var address: String {
        var parts = ["library=\(encode(library))"]
        if !paper.isEmpty { parts.append("paper=\(encode(paper))") }
        if page > 0 { parts.append("page=\(page)") }
        if !file.isEmpty { parts.append("file=\(encode(file))") }
        if !quote.isEmpty { parts.append("quote=\(encode(quote))") }
        if !figure.isEmpty { parts.append("figure=\(encode(figure))") }
        return "wisp-study://open?" + parts.joined(separator: "&")
    }
}

/// `wisp-study://pair?relay=…&secret=…&name=…[&near=…]`, the link the computer shows as a QR code. `near` is the
/// computer's own relay on the local network beside a far one (step 5); a computer with no far relay puts its own
/// in `relay` and sends no `near`.
struct PairingLink: Equatable, Sendable {
    var relay: URL
    var secret: Data
    var name: String
    var near: URL? = nil

    enum Problem: Error, Equatable {
        /// Not a pairing link at all.
        case notALink
        /// The secret is not 32 bytes of base64url.
        case badSecret
        /// The relay is not one the app may use (`RelayAddress.usable`).
        case badRelay
    }

    static func parse(_ text: String) -> Result<PairingLink, Problem> {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let query = schemeQuery(trimmed, host: "pair", plusIsSpace: false) else { return .failure(.notALink) }
        guard let secret = query["secret"].flatMap(Base64URL.decode), secret.count == 32 else { return .failure(.badSecret) }
        guard let relay = query["relay"].flatMap(URL.init(string:)), RelayAddress.usable(relay) else { return .failure(.badRelay) }
        // A near relay the app may not use is passed over, not a reason to refuse the link: the far one is enough.
        let near = query["near"].flatMap(URL.init(string:)).flatMap { RelayAddress.usable($0) && $0 != relay ? $0 : nil }
        return .success(PairingLink(relay: relay, secret: secret, name: query["name"] ?? "", near: near))
    }
}

/// Which relays the app takes (docs/dev/mobile.md, step 5): `https` anywhere; plain `http` only when the host is on
/// the local network (a private or link-local address, or a `.local` name), and this phone itself in a debug build
/// (a relay on the Mac the simulator runs on). The frames are sealed either way; what `http` would give away is
/// only that the phone and the computer talk.
enum RelayAddress {
    static func usable(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased(), let host = url.host(percentEncoded: false), !host.isEmpty else { return false }
        if scheme == "https" { return true }
        return scheme == "http" && isLocal(host)
    }

    /// Whether `host` is on the local network as `usable` counts it.
    static func isLocal(_ host: String) -> Bool {
        var name = host.lowercased()
        if name.hasPrefix("["), name.hasSuffix("]") { name = String(name.dropFirst().dropLast()) }
        if name.hasSuffix(".") { name.removeLast() }
        if let zone = name.firstIndex(of: "%") { name = String(name[..<zone]) }
        if name.hasSuffix(".local") && name.count > ".local".count { return true }
        #if DEBUG
        if name == "localhost" { return true }
        #endif
        let octets = name.split(separator: ".", omittingEmptySubsequences: false).map { UInt8($0) }
        if octets.count == 4, !octets.contains(nil) {
            let a = octets.map { $0! }
            if a[0] == 10 || (a[0] == 172 && (16...31).contains(a[1])) || (a[0] == 192 && a[1] == 168) || (a[0] == 169 && a[1] == 254) { return true }
            #if DEBUG
            if a[0] == 127 { return true }
            #endif
            return false
        }
        var bytes = [UInt8](repeating: 0, count: 16)
        guard name.contains(":"), inet_pton(AF_INET6, name, &bytes) == 1 else { return false }
        if bytes[0] & 0xfe == 0xfc { return true }                   // fc00::/7, unique local
        if bytes[0] == 0xfe && bytes[1] & 0xc0 == 0x80 { return true } // fe80::/10, link-local
        #if DEBUG
        if bytes == [UInt8](repeating: 0, count: 15) + [1] { return true }
        #endif
        return false
    }
}

/// The query of `wisp-study://<host>?…` as names and values, or nil for another address. An `open` link's `+` is
/// a space, as the desktop's `openlink::decode` reads it; a pairing link's is itself (docs/dev/mobile.md, "Pairing
/// and keys"). Neither side writes a bare `+`.
private func schemeQuery(_ address: String, host: String, plusIsSpace: Bool) -> [String: String]? {
    let prefix = "wisp-study:"
    guard address.count > prefix.count, address.prefix(prefix.count).lowercased() == prefix else { return nil }
    var rest = Substring(address.dropFirst(prefix.count))
    while rest.hasPrefix("/") { rest = rest.dropFirst() }
    let (head, query) = rest.firstIndex(of: "?").map { (rest[..<$0], rest[rest.index(after: $0)...]) } ?? (rest, "")
    guard head.trimmingCharacters(in: CharacterSet(charactersIn: "/")).lowercased() == host else { return nil }
    var values: [String: String] = [:]
    for pair in query.split(separator: "#", maxSplits: 1).first.map({ $0.split(separator: "&") }) ?? [] {
        let parts = pair.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
        let key = String(parts[0])
        let raw = parts.count > 1 ? String(parts[1]) : ""
        guard let value = (plusIsSpace ? raw.replacingOccurrences(of: "+", with: " ") : raw).removingPercentEncoding else { continue }
        values[key] = value
    }
    return values
}

/// Percent-encodes everything but the unreserved characters of RFC 3986.
func encode(_ text: String) -> String {
    let unreserved = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
    return text.addingPercentEncoding(withAllowedCharacters: unreserved) ?? text
}

enum Base64URL {
    static func encode(_ data: Data) -> String {
        data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }
    static func decode(_ text: String) -> Data? {
        guard !text.contains("+"), !text.contains("/"), !text.contains("=") else { return nil }
        var s = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while s.count % 4 != 0 { s += "=" }
        return Data(base64Encoded: s)
    }
}
