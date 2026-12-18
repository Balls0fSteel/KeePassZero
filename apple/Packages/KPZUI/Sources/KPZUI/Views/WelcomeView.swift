// Shown with no database open (UX.md, Windows and tabs): Open, Create, recent databases.

import KPZPlatform
import SwiftUI

/// The welcome view.
public struct WelcomeView: View {
    @Bindable var app: AppModel
    /// Opens picked files; the app passes its controller so an open database's tab comes
    /// forward. Nil opens through the model alone (previews).
    var onOpen: (([URL]) -> Void)?
    /// Opens a recent database; nil opens through the model alone.
    var onOpenRecent: ((RecentDatabase) -> Void)?
    /// Shows the New Database sheet (the window owns it, so File > New Database… shows the
    /// same one); nil disables the button (previews).
    var onNewDatabase: (() -> Void)?
    @State private var isImporting = false

    public init(
        app: AppModel, onOpen: (([URL]) -> Void)? = nil,
        onOpenRecent: ((RecentDatabase) -> Void)? = nil, onNewDatabase: (() -> Void)? = nil
    ) {
        self.app = app
        self.onOpen = onOpen
        self.onOpenRecent = onOpenRecent
        self.onNewDatabase = onNewDatabase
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
                    .accessibilityAddTraits(.isHeader)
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
                .buttonStyle(.borderedProminent)
                Button {
                    onNewDatabase?()
                } label: {
                    Label(L("New Database…"), systemImage: "plus.rectangle.on.folder")
                }
                .help(Text(L("Create an empty KeePass database")))
            }
            .controlSize(.large)

            if app.settings.recentListEnabled && !app.recents.items.isEmpty {
                RecentDatabasesList(
                    items: app.recents.items,
                    open: { recent in
                        if let onOpenRecent { onOpenRecent(recent) } else { app.open(recent: recent) }
                    },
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
            if let onOpen { onOpen(urls) } else { for url in urls { app.open(url: url) } }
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
                    .accessibilityAction(named: Text(L("Remove from Recent Databases"))) {
                        remove(item)
                    }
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
