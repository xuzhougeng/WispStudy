import SwiftUI
import UIKit

/// The share extension (分享到 Wisp Study): what another app shares (a web address, a text, a PDF, a file of
/// references) written into the outbox of the pairing in use, in the App Group's container, for a library chosen here.
/// It sends nothing: the app does, when it is next opened or woken. docs/dev/mobile.md, "待发箱 and what is shared in".
final class ShareViewController: UIViewController {
    private var model: ShareModel?

    override func viewDidLoad() {
        super.viewDidLoad()
        let model = ShareModel(context: extensionContext)
        self.model = model
        let host = UIHostingController(rootView: ShareSheet(model: model))
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
        Task { await model.load() }
    }
}
