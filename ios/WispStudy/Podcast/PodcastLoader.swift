import AVFoundation
import UniformTypeIdentifiers

/// What AVPlayer reads a podcast through while its sound is still coming: an address of its own scheme, every byte
/// range asked for answered from the `GrowingFile` as soon as those bytes are there, and the rest of it when more
/// arrives (`arrived`). The size is the whole file's, so the player knows the length and seeks anywhere at once; a
/// place not yet fetched waits there until it comes.
final class PodcastLoader: NSObject, AVAssetResourceLoaderDelegate, @unchecked Sendable {
    static let scheme = "wisp-podcast"
    /// The most given to a request at once.
    static let most = 256 * 1024

    /// The queue the loader's calls come on; everything of `pending` happens on it.
    let queue = DispatchQueue(label: "com.wisp.study.podcast-loader")
    let file: GrowingFile
    private var pending: [AVAssetResourceLoadingRequest] = []

    init(file: GrowingFile) {
        self.file = file
    }

    /// The address a player asks for the sound by.
    static func address(_ name: String) -> URL {
        URL(string: "\(scheme)://sound/\(name).wav")!
    }

    /// An asset that reads through this loader.
    func asset(_ name: String) -> AVURLAsset {
        let asset = AVURLAsset(url: Self.address(name))
        asset.resourceLoader.setDelegate(self, queue: queue)
        return asset
    }

    /// More of the file arrived (or its size became known): what waited for it is answered.
    func arrived() {
        queue.async { self.serve() }
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader, shouldWaitForLoadingOfRequestedResource loadingRequest: AVAssetResourceLoadingRequest) -> Bool {
        guard loadingRequest.request.url?.scheme == Self.scheme else { return false }
        pending.append(loadingRequest)
        serve()
        return true
    }

    func resourceLoader(_ resourceLoader: AVAssetResourceLoader, didCancel loadingRequest: AVAssetResourceLoadingRequest) {
        pending.removeAll { $0 === loadingRequest }
    }

    private func serve() {
        pending.removeAll { answer($0) }
    }

    /// Gives `request` what is there for it; true when it is answered whole (or gone).
    private func answer(_ request: AVAssetResourceLoadingRequest) -> Bool {
        if request.isCancelled || request.isFinished { return true }
        guard let total = file.total else { return false }
        if let info = request.contentInformationRequest {
            info.contentType = UTType.wav.identifier
            info.contentLength = Int64(total)
            info.isByteRangeAccessSupported = true
        }
        guard let data = request.dataRequest else {
            request.finishLoading()
            return true
        }
        let end = Self.end(offset: Int(data.requestedOffset), length: data.requestedLength, toEnd: data.requestsAllDataToEndOfResource, total: total)
        while let range = Self.next(current: Int(data.currentOffset), end: end, held: file.end(from: Int(data.currentOffset)) ?? 0), let bytes = file.read(range), !bytes.isEmpty {
            data.respond(with: bytes)
        }
        if Int(data.currentOffset) >= end {
            request.finishLoading()
            return true
        }
        return false
    }

    /// Where a request ends: the whole file's end when it asks to the end, else its range, cut at the end.
    static func end(offset: Int, length: Int, toEnd: Bool, total: Int) -> Int {
        toEnd ? total : min(offset + length, total)
    }

    /// The bytes to give next to a request at `current` that wants up to `end`, with what is there from `current` on
    /// ending at `held`: as many as are, up to `most`; nil when none are there yet (or it has all it wanted).
    static func next(current: Int, end: Int, held: Int, most: Int = PodcastLoader.most) -> Range<Int>? {
        let upper = min(end, held, current + most)
        return current < upper ? current..<upper : nil
    }
}
