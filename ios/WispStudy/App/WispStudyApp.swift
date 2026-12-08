import SwiftUI

@main
struct WispStudyApp: App {
    @State private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .onOpenURL { model.open($0) }
                .tint(Palette.accent)
        }
    }
}

/// What the app is showing: the welcome screen, the demo, or a paired computer.
@MainActor
@Observable
final class AppModel {
    enum Mode: Equatable {
        case welcome
        case demo
        case paired
    }

    private(set) var mode: Mode = .welcome
    private(set) var peer: (any Peer)?
    private(set) var pairing: Pairing?
    /// The computer's name and libraries, from its `hello`.
    var hello: Hello?
    var presence: Presence = .connecting
    /// A pairing link opened from outside (a QR code read by the Camera app, a tapped link) waiting for a yes.
    var offeredLink: PairingLink?
    /// A sentence the welcome screen shows once: why a link was not taken, or that the pairing ended.
    var notice: String?
    private var presenceTask: Task<Void, Never>?

    init() {
        let arguments = ProcessInfo.processInfo.arguments
        if arguments.contains("-demo") {
            startDemo(pace: arguments.contains("-fast") ? 0.15 : 1)
        } else if let pairing = Keychain.pairing, let peer = RelayPeer(pairing: pairing, deviceName: UIDevice.current.name) {
            self.pairing = pairing
            start(peer, mode: .paired)
        }
    }

    func startDemo(pace: Double = 1) {
        start(DemoPeer(pace: pace), mode: .demo)
    }

    func leaveDemo() {
        stop()
        mode = .welcome
    }

    /// Pairs with the computer of a link: keeps the secret in the Keychain and says `hello`.
    func pair(_ link: PairingLink) {
        let pairing = Pairing(relay: link.relay, secret: Base64URL.encode(link.secret), name: link.name, pairedAt: Date())
        guard let peer = RelayPeer(pairing: pairing, deviceName: UIDevice.current.name) else { return }
        stop()
        Keychain.pairing = pairing
        self.pairing = pairing
        start(peer, mode: .paired)
    }

    func unpair() async {
        await peer?.unpair()
        Keychain.pairing = nil
        pairing = nil
        stop()
        mode = .welcome
    }

    private func start(_ peer: any Peer, mode: Mode) {
        self.peer = peer
        self.mode = mode
        hello = nil
        presence = .connecting
        presenceTask = Task { [weak self] in
            for await presence in peer.presence() {
                guard let self, self.peer === peer else { return }
                self.presence = presence
                if presence == .unpaired { self.ended() }
            }
        }
        Task { await self.sayHello() }
    }

    /// Asks the computer for its name and libraries; called again when the shelf is pulled.
    func sayHello() async {
        guard let peer else { return }
        do {
            let hello = try await peer.hello()
            guard self.peer === peer else { return }
            self.hello = hello
            if mode == .paired, var pairing, !hello.name.isEmpty, pairing.name != hello.name {
                pairing.name = hello.name
                self.pairing = pairing
                Keychain.pairing = pairing
            }
        } catch let error as PeerError where error.code == .unpaired {
            ended()
        } catch {}
    }

    /// The computer ended the pairing: the secret is forgotten and the welcome screen says so.
    private func ended() {
        Keychain.pairing = nil
        pairing = nil
        stop()
        mode = .welcome
        notice = String(localized: "电脑上取消了配对。要再连上，请在电脑上重新配对。")
    }

    private func stop() {
        presenceTask?.cancel()
        presenceTask = nil
        peer = nil
        hello = nil
    }

    /// A `wisp-study://` address opened from outside: a pairing link is offered, an open link is ignored
    /// outside the app's own answers.
    func open(_ url: URL) {
        switch PairingLink.parse(url.absoluteString) {
        case .success(let link): offeredLink = link
        case .failure(.notALink): break
        case .failure: notice = String(localized: "这个配对链接不完整，请在电脑上重新生成。")
        }
    }
}
