// Shown with no database open (UX.md, Windows and tabs): Open, Create, recent databases.

import KPZPlatform
import SwiftUI

/// The welcome view.
public struct WelcomeView: View {
    @Bindable var app: AppModel
    @State private var isImporting = false

    public init(app: AppModel) {
        self.app = app
    }

    public var body: some View {
        VStack(spacing: 24) {
            VStack(spacing: 8) {
                Image(systemName: "lock.shield")
                    .font(.system(size: 56))
                    .foregroundStyle(.tint)
                    .accessibilityHidden(true)
                Text(verbatim: "KeePassZero")
                    .font(.largeTitle.weight(.semibold))
                Text(L("Open a KeePass database to begin."))
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 12) {
                Button {
                    isImporting = true
                } label: {
                    Label(L("Open Database…"), systemImage: "folder")
                }
                .keyboardShortcut("o")
                .controlSize(.large)
                .buttonStyle(.borderedProminent)

                // Creating a database arrives with editing (M5).
                Button {
                } label: {
                    Label(L("New Database…"), systemImage: "plus")
                }
                .controlSize(.large)
                .disabled(true)
                .help(Text(L("Creating a database is not available yet.")))
            }

            if app.settings.recentListEnabled && !app.recents.items.isEmpty {
                RecentDatabasesList(
                    items: app.recents.items,
                    open: { app.open(recent: $0) },
                    remove: { app.recents.remove(id: $0.id) })
            }
        }
        .padding(40)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .frame(minWidth: 480, minHeight: 320)
        .fileImporter(
            isPresented: $isImporting, allowedContentTypes: [.item], allowsMultipleSelection: true
        ) { result in
            // A cancelled or failed picker needs no message: nothing was opened.
            guard case .success(let urls) = result else { return }
            for url in urls { app.open(url: url) }
        }
    }
}

/// The recent list: name and last-opened date, click to open.
struct RecentDatabasesList: View {
    let items: [RecentDatabase]
    let open: (RecentDatabase) -> Void
    let remove: (RecentDatabase) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(L("Recent Databases"))
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
            List {
                ForEach(items) { item in
                    Button {
                        open(item)
                    } label: {
                        HStack {
                            Image(systemName: "lock.doc")
                                .foregroundStyle(.secondary)
                                .accessibilityHidden(true)
                            Text(item.displayName)
                            Spacer()
                            Text(item.lastOpened, format: .relative(presentation: .named))
                                .foregroundStyle(.secondary)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityHint(Text(L("Opens this database.")))
                    .contextMenu {
                        Button(L("Remove from Recent Databases")) { remove(item) }
                    }
                }
            }
            .frame(maxWidth: 420, minHeight: 80, maxHeight: 220)
            .scrollContentBackground(.visible)
        }
        .frame(maxWidth: 420)
    }
}
