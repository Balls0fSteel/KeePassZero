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
        VStack(spacing: 28) {
            VStack(spacing: 6) {
                AppLogo(size: 88)
                    .padding(.bottom, 8)
                Text(verbatim: "VaultBadger")
                    .font(.largeTitle.weight(.semibold))
                    .accessibilityAddTraits(.isHeader)
                Text(L("Your passwords in a KeePass file that stays yours."))
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }

            HStack(spacing: 12) {
                Button {
                    isImporting = true
                } label: {
                    Text(L("Open Database…")).frame(minWidth: 130)
                }
                .keyboardShortcut("o")
                .buttonStyle(.borderedProminent)
                Button {
                    onNewDatabase?()
                } label: {
                    Text(L("New Database…")).frame(minWidth: 130)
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
                    remove: { app.removeRecent(id: $0.id) })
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
                .font(.subheadline.weight(.medium))
                .foregroundStyle(.secondary)
                .padding(.leading, 10)
                .accessibilityAddTraits(.isHeader)
            // The window scrolls: no list of its own height inside it.
            VStack(spacing: 0) {
                let folders = items.foldersOfRepeatedNames
                ForEach(items) { item in
                    if item.id != items.first?.id { Divider().padding(.leading, 38) }
                    Button {
                        open(item)
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: "lock.doc")
                                .foregroundStyle(.secondary)
                                .frame(width: 18)
                                .accessibilityHidden(true)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(verbatim: item.displayName)
                                if let folder = folders[item.id] {
                                    Text(verbatim: folder).font(.callout).foregroundStyle(.secondary)
                                }
                            }
                            .lineLimit(1)
                            .truncationMode(.middle)
                            Spacer(minLength: 12)
                            Text(item.lastOpened, format: .relative(presentation: .named))
                                .font(.callout)
                                .foregroundStyle(.secondary)
                                .fixedSize()
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 9)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(RecentRowStyle())
                    .accessibilityHint(Text(L("Opens this database.")))
                    .accessibilityAction(named: Text(L("Remove from Recent Databases"))) {
                        remove(item)
                    }
                    .contextMenu {
                        Button(L("Remove from Recent Databases")) { remove(item) }
                    }
                }
            }
            .background(.quaternary.opacity(0.4), in: .rect(cornerRadius: 10))
            .clipShape(.rect(cornerRadius: 10))
        }
        .frame(maxWidth: 420)
    }
}

/// A plain row that shows the pointer and the press.
private struct RecentRowStyle: ButtonStyle {
    @State private var isHovered = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(.primary.opacity(configuration.isPressed ? 0.12 : isHovered ? 0.06 : 0))
            .onHover { isHovered = $0 }
    }
}
