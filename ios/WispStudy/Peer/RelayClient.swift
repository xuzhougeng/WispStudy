import Foundation

/// The relay's requests (docs/dev/mobile.md, "The relay's wire"): HTTP with `Wisp-Relay: 1` and
/// the room's bearer token. It reads nothing of what it carries.
struct RelayClient: Sendable {
    enum Failure: Error, Equatable {
        /// 404: the relay does not know the room (it was restarted, or the pairing was ended).
        case gone
        /// 401: another token holds the room.
        case unauthorized
        /// 401 with code `key`: the relay opens a room only for a `PUT` that carries its key (`Wisp-Relay-Key`), which
        /// only the computer holds. The room is not there (the relay was restarted) and waits for the computer to
        /// open it again: the computer away, not the pairing ended.
        case keyed
        /// 429 or 503: too much is waiting, too many rooms were opened or the relay is full; try again after this many seconds.
        case busy(retryAfter: Double)
        /// 413: a frame above `FRAME_MOST`.
        case tooLarge
        /// 426: the relay speaks another version of its wire.
        case otherVersion(String)
        /// Another status, or an answer that is not what the wire says.
        case unexpected(Int)
        /// The request did not reach the relay or its answer did not come back.
        case network(URLError.Code)
    }

    static let wireVersion = "1"
    /// The longest a `GET` waits on the relay for a frame.
    static let longestWait = 25

    let base: URL
    let room: String
    let token: String
    let session: URLSession

    private func url(_ tail: String, query: [URLQueryItem] = []) -> URL {
        var url = base
        for part in ["v1", "rooms", room] + (tail.isEmpty ? [] : [tail]) { url.appendPathComponent(part) }
        guard !query.isEmpty, var components = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return url }
        components.queryItems = query
        return components.url ?? url
    }

    private func send(_ method: String, _ url: URL, body: Data? = nil, timeout: TimeInterval = 30) async throws -> (Int, Data) {
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeout)
        request.httpMethod = method
        request.setValue(Self.wireVersion, forHTTPHeaderField: "Wisp-Relay")
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        if let body {
            request.httpBody = body
            request.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
        }
        let data: Data, response: URLResponse
        do {
            (data, response) = try await session.data(for: request)
        } catch let error as URLError {
            throw Failure.network(error.code)
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            throw Failure.network(.unknown)
        }
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        switch status {
        case 200, 204: return (status, data)
        case 404: throw Failure.gone
        case 401: throw (try? JSON(data: data))?["code"].string == "key" ? Failure.keyed : Failure.unauthorized
        case 413: throw Failure.tooLarge
        case 426: throw Failure.otherVersion(String(data: data, encoding: .utf8) ?? "")
        case 429, 503:
            let after = (try? JSON(data: data))?["retryAfter"].double ?? (response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Retry-After").flatMap(Double.init) ?? 5
            throw Failure.busy(retryAfter: after)
        default: throw Failure.unexpected(status)
        }
    }

    /// `PUT /v1/rooms/<room>`: opens the room, or checks the token of the one there.
    func open() async throws {
        _ = try await send("PUT", url(""))
    }

    /// `POST /v1/rooms/<room>/<side>`: one sealed frame for `side`; answers its seq.
    @discardableResult
    func post(to side: Side, _ sealed: Data) async throws -> UInt64 {
        let (_, data) = try await send("POST", url(side.rawValue), body: sealed)
        return UInt64((try? JSON(data: data))?["seq"].double ?? 0)
    }

    /// `GET /v1/rooms/<room>/<side>?after=&wait=`: forgets the frames up to `after` (they were received)
    /// and answers those after it, waiting up to `wait` seconds for one.
    func receive(for side: Side, after: UInt64, wait: Int = longestWait) async throws -> [(seq: UInt64, bytes: Data)] {
        let (status, data) = try await send("GET", url(side.rawValue, query: [URLQueryItem(name: "after", value: String(after)), URLQueryItem(name: "wait", value: String(wait))]), timeout: TimeInterval(wait + 15))
        if status == 204 { return [] }
        guard let frames = relayFrames(data) else { throw Failure.unexpected(status) }
        return frames
    }

    /// `GET /v1/rooms/<room>`: seconds since each side was seen, nil for a side never seen.
    func seen() async throws -> (desk: Double?, phone: Double?) {
        let (_, data) = try await send("GET", url(""))
        let json = (try? JSON(data: data)) ?? .null
        return (json["desk"].double, json["phone"].double)
    }

    /// `GET /`, which needs no room and no token: whether a relay of Wisp Study answers here within `seconds`
    /// (`relay::greet` on the computer's side). How the phone tells the computer's own relay is in reach.
    func answers(within seconds: Double = 1.5) async -> Bool {
        let root = base.absoluteString.hasSuffix("/") ? base : base.appendingPathComponent("")
        let request = URLRequest(url: root, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: seconds)
        let session = self.session
        return await withTaskGroup(of: Bool.self) { group in
            group.addTask {
                guard let (data, response) = try? await session.data(for: request), (response as? HTTPURLResponse)?.statusCode == 200 else { return false }
                return (try? JSON(data: data))?["relay"].string == "wisp-study"
            }
            group.addTask {
                try? await Task.sleep(for: .seconds(seconds))
                return false
            }
            let first = await group.next() ?? false
            group.cancelAll()
            return first
        }
    }

    /// `DELETE /v1/rooms/<room>`: the room and what waits in it are gone.
    func delete() async throws {
        _ = try await send("DELETE", url(""))
    }
}
