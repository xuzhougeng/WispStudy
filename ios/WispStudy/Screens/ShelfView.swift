import SwiftUI

/// The shelf: the computer's libraries, and whether the computer is there.
struct ShelfView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.peer) private var peer
    @State private var settings = false

    var body: some View {
        Loaded(load: model.greeting, retry: model.sayHello) { hello in
            let libraries = hello.libraries.array
            if libraries.isEmpty {
                ContentUnavailableView("电脑上还没有文献库", systemImage: "books.vertical", description: Text("在电脑上的 Wisp Study 里建一个文献库，这里就会出现。"))
            } else {
                List {
                    Section {
                        ForEach(libraries, id: \.self) { library in
                            NavigationLink(value: Route.library(id: library["id"].text, name: library["name"].text)) {
                                LibraryRow(library: library)
                            }
                        }
                    } header: {
                        if !peer.isDemo {
                            PresenceBadge(presence: model.presence, name: model.hello?.name ?? model.pairing?.name ?? "")
                                .textCase(nil)
                                .accessibilityIdentifier("presence")
                        }
                    } footer: {
                        if model.presence == .away || model.presence == .offline {
                            Text("电脑不在时，这里是上次读到的；打开电脑上的 Wisp Study 后下拉刷新。")
                        }
                    }
                }
                .listStyle(.insetGrouped)
            }
        }
        .refreshable { await model.sayHello() }
        .navigationTitle("文献库")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { settings = true } label: { Image(systemName: "gearshape") }
                    .accessibilityLabel(Text("设置"))
                    .accessibilityIdentifier("settings")
            }
        }
        .sheet(isPresented: $settings) { SettingsView() }
    }
}

struct LibraryRow: View {
    let library: JSON
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // At the accessibility sizes the count goes under the name rather than squeezing it.
        let head = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline))
        VStack(alignment: .leading, spacing: 4) {
            head {
                Text(verbatim: library["name"].text)
                    .font(.headline)
                if !typeSize.isAccessibilitySize { Spacer(minLength: 8) }
                if let papers = library["papers"].int {
                    Text("\(papers) 篇")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                }
            }
            if !library["topic"].text.isEmpty {
                Text(verbatim: library["topic"].text)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(typeSize.isAccessibilitySize ? 5 : 2)
            }
        }
        .padding(.vertical, 4)
    }
}
