import SwiftUI
import PDFKit
import UniformTypeIdentifiers

struct ReadingButton: View {
    @Environment(AppModel.self) private var model
    let compact: Bool

    var body: some View {
        let reading = model.reading
        Button { reading.show = true } label: {
            if compact {
                Image(systemName: reading.items.isEmpty ? "tray" : "tray.full.fill")
                    .accessibilityLabel(Text("待读与签名"))
            } else {
                Label("待读与签名", systemImage: "tray").frame(maxWidth: .infinity)
            }
        }
        .accessibilityIdentifier("reading-list")
    }
}

/// Give the recipient the paper title instead of its cache identifier.
struct SharedPDF: Transferable {
    let url: URL
    let title: String

    var stem: String {
        let name = title.lowercased().hasSuffix(".pdf") ? String(title.dropLast(4)) : title
        return String(OutboxStore.safeName(name).prefix(60))
    }

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(exportedContentType: .pdf) { SentTransferredFile($0.url) }
            .suggestedFileName { $0.stem + ".pdf" }
    }
}

struct ReadingView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(AppModel.self) private var model
    let reading: ReadingList
    @State private var removing: ReadingList.Item?
    @State private var choosing = false
    @State private var manage = false

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Button { choosing = true } label: { Label("打开本机 PDF", systemImage: "doc.badge.plus") }
                    Button { manage = true } label: { Label("手写签名", systemImage: "signature") }
                }
                Section {
                    if reading.receiving { ProgressView("正在接收 PDF") }
                    if let problem = reading.problem { Text(verbatim: problem).foregroundStyle(.red) }
                    if reading.items.isEmpty { Text("从电脑发送 PDF，或在这里打开文件。收到的文件可离线阅读。").foregroundStyle(.secondary) }
                    ForEach(reading.items) { item in
                        NavigationLink { LocalPDF(item: item) } label: {
                            Label { Text(verbatim: item.title).lineLimit(3) } icon: { Image(systemName: "doc.richtext") }
                        }
                        .swipeActions {
                            Button("读完移除", role: .destructive) { removing = item }
                        }
                    }
                } header: { Text("待读") } footer: {
                    Text("这些副本留在本机，取消配对后仍保留。向左滑动可移除。")
                }
            }
            .navigationTitle("待读与签名")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("完成") { dismiss() } }
                if model.hello?.reading == true {
                    ToolbarItem(placement: .topBarLeading) {
                        Button { (model.peer as? RelayPeer)?.checkReading() } label: { Label("收取 PDF", systemImage: "arrow.clockwise") }.disabled(reading.receiving)
                    }
                }
            }
            .alert("从本机待读中删除这份 PDF？", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), presenting: removing) { item in
                Button("删除", role: .destructive) { reading.remove(item) }
                Button("取消", role: .cancel) {}
            } message: { item in Text(verbatim: item.title) }
            .sheet(isPresented: $manage) { SignatureManager() }
            .fileImporter(isPresented: $choosing, allowedContentTypes: [.pdf]) { result in
                if case .success(let url) = result { reading.add(url) }
            }
        }
    }
}

private struct LocalPDF: View {
    let item: ReadingList.Item
    @State private var view = PDFView()

    var body: some View {
        Pages(url: item.url, view: view)
            .navigationTitle(item.title).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ShareLink(item: SharedPDF(url: item.url, title: item.title), preview: SharePreview(item.title)) { Label("分享 PDF", systemImage: "square.and.arrow.up") }
            }
    }

    struct Pages: UIViewRepresentable {
        let url: URL
        let view: PDFView
        func makeUIView(context: Context) -> PDFView {
            view.autoScales = true
            view.document = PDFDocument(url: url)
            return view
        }
        func updateUIView(_ uiView: PDFView, context: Context) {}
    }
}
