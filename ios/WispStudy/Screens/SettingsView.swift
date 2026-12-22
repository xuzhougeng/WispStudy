import SwiftUI

/// 设置: the computer paired, 取消配对, the caches (PDFs, podcasts) and clearing them, 关于 and privacy.
struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(Router.self) private var router
    @State private var cache: Int?
    @State private var podcastCache: Int?
    @State private var offlineCache: Int?
    @State private var unpairing = false

    /// How the computer is reached, in a word: 只在本机网络 when the pairing knows no relay but the computer's own.
    private func reachWord(_ reach: Reach) -> LocalizedStringKey {
        switch reach {
        case .direct: "直接连接"
        case .relayed: "经中转"
        case .localOnly: "只在本机网络"
        }
    }

    var body: some View {
        NavigationStack {
            Form {
                if model.mode == .demo {
                    Section {
                        Text("现在是演示：文献库是示例，助手的回答是事先写好的。")
                        Button("离开演示") { dismiss(); model.leaveDemo() }
                    } header: { Text("演示") }
                } else if let pairing = model.pairing {
                    Section {
                        LabeledContent("电脑") { Text(verbatim: model.hello?.name ?? pairing.name) }
                        LabeledContent("状态") { PresenceBadge(presence: model.presence, name: "").labelsHidden() }
                        // A pairing whose only relay is the computer's own knows no relay elsewhere: none is named.
                        if model.reach == .localOnly {
                            LabeledContent("中转服务器") { Text("没有") }
                        } else {
                            LabeledContent("中转服务器") { Text(verbatim: pairing.relay.host() ?? pairing.relay.absoluteString).lineLimit(1) }
                        }
                        if let reach = model.reach {
                            LabeledContent("连接") { Text(reachWord(reach)) }
                                .accessibilityIdentifier("reach")
                        }
                        LabeledContent("配对于") { Text(pairing.pairedAt, format: .dateTime.year().month().day()) }
                        if let app = model.hello?.app, !app.isEmpty {
                            LabeledContent("电脑上的版本") { Text(verbatim: app) }
                        }
                        Button("取消配对", role: .destructive) { unpairing = true }
                            .accessibilityIdentifier("unpair")
                    } header: {
                        Text("已配对的电脑")
                    } footer: {
                        Text("取消配对后，这部手机忘掉配对用的密钥，电脑也不再回答它。要再连上，需要在电脑上重新配对。")
                    }
                }
                if model.mode != .welcome {
                    Section {
                        NavigationLink {
                            OutboxView { route in
                                dismiss()
                                router.path = [route]
                            }
                        } label: {
                            LabeledContent("待发箱") {
                                let open = model.outbox.open.count
                                if open > 0 { Text("待发 \(open) 项") }
                            }
                        }
                        .accessibilityIdentifier("settings-outbox")
                    } footer: {
                        Text("电脑连不上时添加的，和从别的应用分享来的，先存在这里，电脑在时自动发过去。")
                    }
                }
                Section {
                    LabeledContent("全文缓存") {
                        Text(verbatim: cache.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) } ?? "…")
                    }
                    LabeledContent("播客缓存") {
                        Text(verbatim: podcastCache.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) } ?? "…")
                    }
                    LabeledContent("上次看到的") {
                        Text(verbatim: offlineCache.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) } ?? "…")
                    }
                    .accessibilityIdentifier("offline-cache")
                    Button("清除缓存") {
                        Task {
                            await PDFCache.shared.clear()
                            // The sound playing is still read: it stays.
                            await PodcastCache.shared.clear(keeping: model.player.inUse)
                            OfflineShelf.clear()
                            await measure()
                        }
                    }
                    .disabled(cache == 0 && podcastCache == 0 && offlineCache == 0)
                } header: {
                    Text("缓存")
                } footer: {
                    Text("读过的 PDF、EPUB 和听过的播客留在这部手机上，下次打开不用再取；全文最多 300 MB，播客最多 500 MB，最早用过的先删掉，长按文献或文献库选「留着离线看」存下的不删。电脑不在时，看到的是上次读到的文献库、文献、笔记和对话（「上次看到的」，最多 50 MB）。清除缓存把这些都删掉；系统空间不够时也可能删掉 PDF 和播客，需要时会从电脑重新取。")
                }
                Section {
                    Text("Wisp Study 不收集任何信息：没有账号，没有统计，没有第三方服务。手机和电脑之间的内容经过中转服务器时是加密的，服务器读不到内容。")
                    Text("相机用于扫码配对和扫描签名。笔迹保存在本机，只有点「发到电脑」才发送笔迹，原照片不发送。")
                } header: {
                    Text("隐私")
                }
                Section {
                    LabeledContent("版本") { Text(verbatim: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "") }
                    Text("手机上看的是电脑上 Wisp Study 里的文献库；文献、全文、助手和模型的 Key 都留在电脑上。")
                    Text("回答用 markdown-it 和 KaTeX 排版，它们随应用一起安装，按 MIT 许可使用。")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                } header: {
                    Text("关于")
                }
            }
            .navigationTitle("设置")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("完成") { dismiss() } } }
            .confirmationDialog("取消和这台电脑的配对？", isPresented: $unpairing, titleVisibility: .visible) {
                Button("取消配对", role: .destructive) {
                    Task {
                        await model.unpair()
                        dismiss()
                    }
                }
            }
            .task { await measure() }
        }
    }

    private func measure() async {
        cache = await PDFCache.shared.size()
        podcastCache = await PodcastCache.shared.size()
        offlineCache = OfflineShelf.size()
    }
}
