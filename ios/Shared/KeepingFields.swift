import SwiftUI

/// 整篇收进来 and a tag, under a text to add (the app's sheet and the share extension): the switch for a web page only,
/// the tag for any text. docs/dev/mobile.md, "整篇收进来 and a tag".
struct KeepingFields: View {
    @Binding var whole: Bool
    @Binding var tag: String
    /// The library's tags, the most used first; none when not known.
    let tags: [String]
    /// Whether the text is (or holds) the address of a page: only a page can be kept whole.
    let page: Bool

    var body: some View {
        Section {
            if page {
                Toggle("整篇文章也收进来", isOn: $whole)
                    .accessibilityIdentifier("add-whole")
            }
            HStack {
                TextField("标签（可不填）", text: $tag)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityIdentifier("add-tag")
                if !tags.isEmpty {
                    Menu {
                        ForEach(tags, id: \.self) { known in
                            Button { tag = known } label: { Text(verbatim: known) }
                        }
                    } label: {
                        Image(systemName: "tag")
                    }
                    .accessibilityLabel(Text("选一个已有的标签"))
                }
            }
        } footer: {
            if page {
                Text("打开时，文章本身也存成一条「网页文章」，正文作它的全文，能搜、能问；文中提到的文献照常加入。")
            }
        }
    }

    /// Whether `text` is or holds the address of a page that may be an article: a doi.org or PubMed link names a paper.
    static func holdsPage(_ text: String) -> Bool {
        text.split(whereSeparator: { $0.isWhitespace || "，。；、“”「」<>\"'".contains($0) }).contains { word in
            guard let start = word.range(of: "http", options: .caseInsensitive),
                  let url = URL(string: String(word[start.lowerBound...])), url.scheme?.lowercased().hasPrefix("http") == true,
                  let host = url.host()?.lowercased() else { return false }
            return !(host.hasSuffix("doi.org") || host.hasSuffix("pubmed.ncbi.nlm.nih.gov") || host.hasSuffix("ncbi.nlm.nih.gov"))
        }
    }
}
