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

/// `wisp-study://pair?relay=…&secret=…&name=…`, the link the computer shows as a QR code.
struct PairingLink: Equatable, Sendable {
    var relay: URL
    var secret: Data
    var name: String

    enum Problem: Error, Equatable {
        /// Not a pairing link at all.
        case notALink
        /// The secret is not 32 bytes of base64url.
        case badSecret
        /// The relay is not an https address (an http one is taken in a debug build, for a relay on this computer).
        case badRelay
    }

    static func parse(_ text: String) -> Result<PairingLink, Problem> {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let query = schemeQuery(trimmed, host: "pair", plusIsSpace: false) else { return .failure(.notALink) }
        guard let secret = query["secret"].flatMap(Base64URL.decode), secret.count == 32 else { return .failure(.badSecret) }
        guard let relay = query["relay"].flatMap(URL.init(string:)), let scheme = relay.scheme?.lowercased(), relay.host != nil else { return .failure(.badRelay) }
        #if DEBUG
        guard scheme == "https" || scheme == "http" else { return .failure(.badRelay) }
        #else
        guard scheme == "https" else { return .failure(.badRelay) }
        #endif
        return .success(PairingLink(relay: relay, secret: secret, name: query["name"] ?? ""))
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
