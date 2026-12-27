// Help > Licence and Third-Party Notices: the licence and the notices of the bundled
// dependencies as they are in the repository (`LicenceTexts`).

#if os(macOS)
    import SwiftUI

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
