// Settings > Licences on the iPhone: the two files the Mac shows in a
// window (`LicenceTexts`), laid out for a narrow screen.

#if os(iOS)
    import SwiftUI

    /// The choice between KeePassZero's own licence and the notices of what it is built from.
    public struct LicencePages: View {
        private let resources: URL?

        public init(resources: URL? = Bundle.main.resourceURL) { self.resources = resources }

        public var body: some View {
            List {
                ForEach(LicenceTexts.fileNames, id: \.self) { name in
                    let title = name == LicenceTexts.fileNames[0] ? L("KeePassZero Licence") : L("Third-Party Notices")
                    NavigationLink {
                        LicencePage(name: name, resources: resources).navigationTitle(Text(title))
                    } label: {
                        Text(title)
                    }
                }
            }
            .navigationTitle(Text(L("Licences")))
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private struct LicencePage: View {
        let name: String
        let resources: URL?
        @State private var blocks: [LicenceTexts.Block] = []

        var body: some View {
            ScrollView {
                // Lazy: the notices are over a thousand lines.
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                        switch block {
                        case .heading(let title):
                            Text(verbatim: title).font(.headline).padding(.top, 8).accessibilityAddTraits(.isHeader)
                        case .text(let text):
                            Text(Self.formatted(text))
                        case .licence(let text):
                            Text(verbatim: text).font(.footnote).foregroundStyle(.secondary)
                        case .row(let name, let details):
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: name).font(.subheadline.weight(.semibold))
                                Text(verbatim: details.joined(separator: "\n")).font(.footnote).foregroundStyle(.secondary)
                            }
                            .accessibilityElement(children: .combine)
                        }
                    }
                }
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
            }
            .navigationBarTitleDisplayMode(.inline)
            // Not in `init`, which runs whenever a link to this page is drawn.
            .onAppear {
                guard blocks.isEmpty else { return }
                blocks = LicenceTexts.blocks(LicenceTexts.text(name, resources: resources))
            }
        }

        /// Bold, code and web links. A link to another heading of the file would lead nowhere.
        static func formatted(_ text: String) -> AttributedString {
            guard var result = try? AttributedString(
                markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))
            else { return AttributedString(text) }
            for run in result.runs where run.link != nil && run.link?.scheme != "https" { result[run.range].link = nil }
            return result
        }
    }
#endif
