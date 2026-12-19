// Help > Licence and Third-Party Notices: the licence and the notices of the bundled
// dependencies, read from the two files the app bundle carries in its resources (copied
// from the repository root at build time; `tools/check-mac-bundle.sh` checks they are there).

#if os(macOS)
    import Foundation
    import SwiftUI

    /// The texts of the licence window.
    public enum LicenceTexts {
        /// The bundled file names, as in the repository root.
        public static let fileNames = ["LICENSE.md", "THIRD-PARTY-NOTICES.md"]

        /// One section: a heading and the file's text, or a plain note when it is missing.
        public struct Section: Equatable, Sendable {
            public var title: String
            public var text: String
        }

        /// Reads both files from `resources` (the app's resource folder); a file that is
        /// missing or unreadable gives a short note instead of an empty window.
        public static func load(resources: URL?) -> [Section] {
            fileNames.map { name in
                let text =
                    resources.flatMap { try? String(contentsOf: $0.appending(path: name), encoding: .utf8) }
                    ?? String(localized: "This file is not part of this build.", bundle: .module)
                return Section(title: name, text: text)
            }
        }
    }

    /// A scrollable, selectable text of the licence and the third-party notices.
    public struct LicenceWindow: View {
        @State private var sections: [LicenceTexts.Section]

        public init(resources: URL? = Bundle.main.resourceURL) {
            _sections = State(initialValue: LicenceTexts.load(resources: resources))
        }

        public var body: some View {
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    ForEach(sections, id: \.title) { section in
                        VStack(alignment: .leading, spacing: 8) {
                            Text(section.title)
                                .font(.headline)
                                .accessibilityAddTraits(.isHeader)
                            Text(section.text)
                                .font(.system(.callout, design: .monospaced))
                                .textSelection(.enabled)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(20)
            }
            .frame(minWidth: 480, idealWidth: 640, minHeight: 360, idealHeight: 560)
        }

        /// The window's id and title, for the app's `Window` scene.
        public static let windowID = "licence-notices"
        public static var title: Text { Text(L("Licence and Third-Party Notices")) }
    }
#endif
