import SwiftUI
import VisionKit

/// 欢迎: what the app is, and the three ways in: 扫码配对, 粘贴配对链接, 看看演示.
struct WelcomeView: View {
    @Environment(AppModel.self) private var model
    @State private var scanning = false
    @State private var pasting = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                Spacer(minLength: 40)
                Image("Mark")
                    .resizable()
                    .frame(width: 72, height: 72)
                    .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 10) {
                    Text("Wisp Study")
                        .font(.largeTitle.weight(.semibold))
                    Text("电脑上的文献库，带在身边：查一篇文献、读它的 PDF、翻以前的对话，或者向电脑上的助手提问。")
                        .font(.body)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Text("文献、全文和助手都在电脑上，手机只是一扇窗：先在电脑上打开 Wisp Study 的「设置 › 手机 › 配对新手机」。")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let notice = model.notice {
                    Label { Text(verbatim: notice) } icon: { Image(systemName: "info.circle") }
                        .font(.callout)
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(RoundedRectangle(cornerRadius: 10).fill(Palette.bubble))
                }
                VStack(spacing: 12) {
                    Button { scanning = true } label: {
                        Label("扫码配对", systemImage: "qrcode.viewfinder").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .accessibilityIdentifier("scan")
                    Button { pasting = true } label: {
                        Label("粘贴配对链接", systemImage: "link").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .accessibilityIdentifier("paste")
                    Button { model.notice = nil; model.startDemo() } label: {
                        Label("看看演示", systemImage: "play.rectangle").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .accessibilityIdentifier("demo")
                }
                .controlSize(.large)
                Text("演示里有一个示例文献库和一个会回答几个问题的助手，不用电脑也能看看。")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 24)
            .padding(.bottom, 32)
            .frame(maxWidth: 520, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .sheet(isPresented: $pasting) { PasteLinkSheet() }
        .fullScreenCover(isPresented: $scanning) { ScanSheet() }
    }
}

/// 粘贴配对链接: the link the computer offers as text, which is how a simulator without a camera pairs.
struct PasteLinkSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var problem: LocalizedStringKey?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("wisp-study://pair?…", text: $text, axis: .vertical)
                        .lineLimit(3...6)
                        .font(.callout.monospaced())
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("pair-link")
                    PasteButton(payloadType: String.self) { strings in
                        if let first = strings.first { text = first }
                    }
                } footer: {
                    Text("在电脑上的「配对新手机」里点「复制链接」，再粘贴到这里。链接里有配对用的密钥，请不要发给别人。")
                }
                if let problem {
                    Section { Text(problem).foregroundStyle(.red) }
                }
            }
            .navigationTitle("粘贴配对链接")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("配对") { take() }.disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }

    private func take() {
        switch PairingLink.parse(text) {
        case .success(let link):
            model.notice = nil
            model.pair(link)
            dismiss()
        case .failure(let failure):
            problem = PairingProblem.words(failure)
        }
    }
}

enum PairingProblem {
    static func words(_ problem: PairingLink.Problem) -> LocalizedStringKey {
        switch problem {
        case .notALink: "这不是 Wisp Study 的配对链接。"
        case .badSecret: "链接里的密钥不完整，请重新复制。"
        case .badRelay: "链接里的中转服务器用不了：要用 https，只有同一个网络里的电脑可以用 http。"
        }
    }
}

/// 扫码配对: the camera reads the QR code the computer shows; nothing it sees is kept or sent.
struct ScanSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var problem: LocalizedStringKey?

    var body: some View {
        NavigationStack {
            Group {
                if DataScannerViewController.isSupported && DataScannerViewController.isAvailable {
                    // The camera runs to the edges, the hint keeps inside the safe area: laid over the camera after
                    // `ignoresSafeArea`, it went under the home indicator and the bars a folding phone has at its side.
                    ZStack(alignment: .bottom) {
                        QRScanner { text in
                            switch PairingLink.parse(text) {
                            case .success(let link):
                                model.notice = nil
                                model.pair(link)
                                dismiss()
                            case .failure(let failure):
                                problem = PairingProblem.words(failure)
                            }
                        }
                        .ignoresSafeArea()
                        Text(problem ?? "对准电脑上「配对新手机」里的二维码。")
                            .font(.callout)
                            .padding(12)
                            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
                            .padding(24)
                    }
                } else {
                    ContentUnavailableView {
                        Label("这里不能扫码", systemImage: "camera")
                    } description: {
                        Text("这台设备没有能用的相机，或者没有允许 Wisp Study 使用相机。可以改用「粘贴配对链接」。")
                    }
                }
            }
            .navigationTitle("扫码配对")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("取消") { dismiss() } } }
        }
    }
}

struct QRScanner: UIViewControllerRepresentable {
    let found: (String) -> Void

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])], qualityLevel: .balanced, recognizesMultipleItems: false, isHighFrameRateTrackingEnabled: false, isHighlightingEnabled: true)
        scanner.delegate = context.coordinator
        try? scanner.startScanning()
        return scanner
    }

    func updateUIViewController(_ controller: DataScannerViewController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(found: found) }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        let found: (String) -> Void
        init(found: @escaping (String) -> Void) { self.found = found }

        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            for item in items {
                if case .barcode(let code) = item, let text = code.payloadStringValue { found(text); return }
            }
        }
    }
}
