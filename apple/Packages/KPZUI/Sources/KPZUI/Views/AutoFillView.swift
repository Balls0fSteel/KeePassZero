// The AutoFill extension's sheet (M6): databases, unlock, entries and passkeys, or the page
// that saves a new passkey. Hosted by the extension's ASCredentialProviderViewController;
// all state is in `AutoFillModel`.

import KPZCore
import KPZPlatform
import SwiftUI

/// The whole sheet: one of three pages, with Cancel always there (also while a new passkey
/// is being saved: the request then fails and nothing reaches the site).
public struct AutoFillView: View {
    @Bindable var model: AutoFillModel

    public init(model: AutoFillModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            page
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            Divider()
            HStack {
                if model.showsOtherDatabase {
                    Button(L("Other Database")) { model.showDatabases() }
                        .disabled(model.isSaving)
                }
                Spacer()
                Button(model.failure == nil ? L("Cancel") : L("Close"), role: .cancel) {
                    model.cancel()
                }
                .keyboardShortcut(.cancelAction)
            }
            .padding(12)
        }
        #if os(macOS)
        .frame(minWidth: 420, idealWidth: 480, minHeight: 360, idealHeight: 440)
        #else
        .tint(.brand)
        #endif
    }

    @ViewBuilder private var page: some View {
        switch model.phase {
        case .choosing:
            AutoFillDatabaseList(model: model)
        case .locked, .unlocking:
            ScrollView {
                AutoFillUnlockForm(model: model)
            }
            .defaultScrollAnchor(.center, for: .alignment)
        case .unlocked:
            if model.mode == .passkeyRegistration {
                AutoFillRegistrationForm(model: model)
            } else if model.mode == .passwordSaving {
                AutoFillLoginForm(model: model)
            } else {
                AutoFillEntryList(model: model)
            }
        case .refused:
            AutoFillRefusal(model: model)
        }
    }
}

/// What the request asks for ("Sign in to example.com"), under a page's title.
struct AutoFillRequestLine: View {
    var model: AutoFillModel

    var body: some View {
        if let summary = model.requestSummary {
            Text(summary)
                .font(.callout)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }
}

/// An error line: an icon and the text, read as "Error" and the text by VoiceOver.
struct AutoFillErrorLine: View {
    var message: String

    var body: some View {
        Label {
            Text(message)
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill")
                .accessibilityLabel(Text(L("Error")))
        }
        .foregroundStyle(.red)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

/// The shared recent list. Arrow keys move the selection; Return opens the selected
/// database (the first one is selected when the list appears); a click opens the row.
struct AutoFillDatabaseList: View {
    var model: AutoFillModel
    @State private var selection: UUID?
    @FocusState private var listFocused: Bool

    var body: some View {
        if model.choosableDatabases.isEmpty {
            ContentUnavailableView {
                Label(L("No Databases"), systemImage: "lock.rectangle.stack")
            } description: {
                if model.recentListOff {
                    Text(L("Turn on “Remember recently opened databases” in VaultBadger’s settings. AutoFill offers the databases in that list."))
                } else {
                    Text(L("Open a database in VaultBadger first. AutoFill offers the databases in its recent list."))
                }
            }
        } else {
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(L("Choose a Database"))
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    AutoFillRequestLine(model: model)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                let folders = model.choosableDatabases.foldersOfRepeatedNames
                List(selection: $selection) {
                    ForEach(model.choosableDatabases) { database in
                        Button {
                            model.select(database)
                        } label: {
                            Label {
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(verbatim: database.displayName)
                                    if let folder = folders[database.id] {
                                        Text(verbatim: folder).font(.callout).foregroundStyle(.secondary)
                                    }
                                }
                            } icon: {
                                Image(systemName: "lock.rectangle")
                            }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .tag(database.id)
                    }
                }
                .focused($listFocused)
                .accessibilityLabel(Text(L("Databases")))
                .onKeyPress(.return) {
                    open(selection)
                    return .handled
                }
            }
            .onAppear {
                if selection == nil { selection = model.choosableDatabases.first?.id }
                listFocused = true
            }
        }
    }

    /// Opens `id`'s database, or the first one when none is selected.
    private func open(_ id: UUID?) {
        guard let database = model.choosableDatabases.first(where: { $0.id == id }) ?? model.choosableDatabases.first
        else { return }
        model.select(database)
    }
}

/// Password and Touch ID for the selected database. No key-file picker: a remembered key
/// file comes from the app. Touch ID is offered by itself once when the form appears.
struct AutoFillUnlockForm: View {
    @Bindable var model: AutoFillModel
    @FocusState private var passwordFocused: Bool

    var body: some View {
        @Bindable var form = model.unlockForm
        VStack(spacing: 16) {
            VStack(spacing: 6) {
                AppLogo(size: 52)
                Text(model.selected?.displayName ?? "")
                    .font(.title3.weight(.semibold))
                    .accessibilityAddTraits(.isHeader)
                AutoFillRequestLine(model: model)
            }
            if !model.selectedNeedsHardwareKey {
                SecureField(L("Password"), text: $form.password)
                    .focused($passwordFocused)
                    .disabled(form.isBusy)
                    .onSubmit { Task { await model.unlock() } }
                    #if os(macOS)
                        .textFieldStyle(.roundedBorder)
                        .controlSize(.large)
                    #else
                        .padding(.horizontal, 16)
                        .frame(minHeight: 50)
                        .background(Color(uiColor: .secondarySystemBackground), in: .rect(cornerRadius: 14))
                    #endif
            }
            HStack {
                if form.isBusy {
                    ProgressView().controlSize(.small).accessibilityHidden(true)
                    Text(L("Unlocking…")).foregroundStyle(.secondary)
                    Spacer()
                    Button(L("Stop")) { model.cancelUnlock() }
                } else {
                    Button { Task { await model.unlock() } } label: {
                        Text(L("Unlock")).fontWeight(.semibold).frame(maxWidth: .infinity)
                            #if os(iOS)
                                .foregroundStyle(Color.onBrand)
                            #endif
                    }
                        .keyboardShortcut(.defaultAction)
                        .buttonStyle(.borderedProminent)
                        .controlSize(.large)
                        .disabled(model.selectedNeedsHardwareKey)
                }
            }
            if let message = form.errorMessage {
                AutoFillErrorLine(message: message)
            }
            if form.canQuickUnlock {
                Button {
                    Task { await model.quickUnlock() }
                } label: {
                    Label(BiometricLabel.unlock, systemImage: BiometricLabel.icon)
                }
                .disabled(form.isBusy)
            }
        }
        .frame(maxWidth: 320)
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear {
            passwordFocused = !form.canQuickUnlock
            Task { await model.unlockFormAppeared() }
        }
        // Back to the password after a failed unlock (or a stopped one).
        .onChange(of: form.isBusy) { _, busy in
            if !busy { passwordFocused = true }
        }
    }
}

/// Entries that can fill the request, the matching ones first. The search field has the
/// focus; Return there picks the first row, Down moves into the list, where the arrow keys
/// select and Return picks.
struct AutoFillEntryList: View {
    @Bindable var model: AutoFillModel
    @State private var selection: String?
    @FocusState private var focus: Focus?

    private enum Focus: Hashable { case search, list }

    // Letters and standard icons only: an extension has little memory for pictures.
    #if os(macOS)
        private static let tileSize: CGFloat = 28
    #else
        private static let tileSize: CGFloat = 36
    #endif
    private static let tileGap: CGFloat = 10

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 8) {
                AutoFillRequestLine(model: model)
                TextField(L("Search"), text: $model.searchText)
                    .textFieldStyle(.roundedBorder)
                    .focused($focus, equals: .search)
                    .onSubmit { model.chooseFirst() }
                    .onKeyPress(.downArrow) {
                        guard !rowKeys.isEmpty else { return .ignored }
                        if selection == nil { selection = rowKeys.first }
                        focus = .list
                        return .handled
                    }
            }
            .padding(12)
            if let error = model.fillError {
                AutoFillErrorLine(message: error)
                    .padding(.horizontal, 12)
                    .padding(.bottom, 8)
            }
            if model.hasOnlyUnacceptedPasskeys {
                Label {
                    Text(L("This site does not accept the passkey saved in this database. Sign in another way, delete the saved passkey, then create a new one in your account settings on the site."))
                        .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: "person.badge.key").accessibilityHidden(true)
                }
                .font(.callout)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12)
                .padding(.bottom, 10)
            }
            if model.suggested.isEmpty && model.others.isEmpty && model.passkeys.isEmpty {
                if model.searchText.isEmpty {
                    ContentUnavailableView {
                        Label(emptyTitle, systemImage: emptyImage)
                    } description: {
                        Text(emptyDescription)
                    }
                } else {
                    ContentUnavailableView.search(text: model.searchText)
                }
            } else {
                List(selection: $selection) {
                    if !model.passkeys.isEmpty {
                        Section(L("Passkeys")) {
                            ForEach(model.passkeys) { passkeyRow($0).tag(Self.key(passkey: $0)) }
                        }
                    }
                    if model.mode == .passkey, !model.suggested.isEmpty {
                        Section(L("Passwords")) {
                            ForEach(model.suggested) { row($0).tag(Self.key(entry: $0)) }
                        }
                    } else if !model.suggested.isEmpty {
                        Section(L("Suggested")) {
                            ForEach(model.suggested) { row($0).tag(Self.key(entry: $0)) }
                        }
                    }
                    if !model.others.isEmpty {
                        Section(model.suggested.isEmpty ? L("All Entries") : L("Other Entries")) {
                            ForEach(model.others) { row($0).tag(Self.key(entry: $0)) }
                        }
                    }
                }
                .focused($focus, equals: .list)
                .accessibilityLabel(Text(L("Logins")))
                .onKeyPress(.return) {
                    pick(selection)
                    return .handled
                }
                if model.mode == .passkey, model.searchText.isEmpty {
                    Text(L("Search to see other logins in this database."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                }
            }
        }
        #if os(macOS)
        .onAppear { focus = .search }
        #else
        .autocorrectionDisabled()
        .textInputAutocapitalization(.never)
        #endif
    }

    /// Selection keys: passkeys and entries can share an entry id.
    private static func key(passkey: AutoFillPasskey) -> String { "passkey:" + passkey.id }
    private static func key(entry: AutoFillEntry) -> String { "entry:" + entry.id }

    /// Every row's key, in list order.
    private var rowKeys: [String] {
        model.passkeys.map(Self.key(passkey:)) + model.suggested.map(Self.key(entry:))
            + model.others.map(Self.key(entry:))
    }

    /// Picks the row with `key`, or the first row when none is selected.
    private func pick(_ key: String?) {
        if let passkey = model.passkeys.first(where: { Self.key(passkey: $0) == key }) {
            model.choose(passkey)
        } else if let entry = (model.suggested + model.others).first(where: {
            Self.key(entry: $0) == key
        }) {
            model.choose(entry)
        } else {
            model.chooseFirst()
        }
    }

    private var emptyTitle: LocalizedStringResource {
        switch model.mode {
        case .oneTimeCode: L("No One-Time Codes")
        case .passkey:
            model.hasOnlyUnacceptedPasskeys ? L("No Other Logins") : L("No Passkeys for This Site")
        default: L("No Entries")
        }
    }

    private var emptyImage: String {
        switch model.mode {
        case .oneTimeCode: "clock.badge.questionmark"
        case .passkey: "person.badge.key"
        default: "key"
        }
    }

    private var emptyDescription: LocalizedStringResource {
        switch model.mode {
        case .oneTimeCode: L("No entry in this database has a one-time code. Choose another database, or add a code in VaultBadger.")
        case .passkey:
            model.hasOnlyUnacceptedPasskeys
                ? L("Search to find another login, or choose another database.")
                : L("This database has no passkey or password for this site. Search to find another login, or choose another database.")
        default: L("No entry in this database has a password to fill. Choose another database, or add the login in VaultBadger.")
        }
    }

    private func passkeyRow(_ passkey: AutoFillPasskey) -> some View {
        let user = passkey.userName.isEmpty ? String(localized: "(no user name)", bundle: .module) : passkey.userName
        let detail = passkey.title.isEmpty ? passkey.relyingParty : passkey.title
        return Button {
            model.choose(passkey)
        } label: {
            HStack(spacing: Self.tileGap) {
                Image(systemName: "person.badge.key.fill")
                    .foregroundStyle(.tint)
                    .frame(width: Self.tileSize, height: Self.tileSize)
                    .background(.tint.opacity(0.14), in: .rect(cornerRadius: Self.tileSize * 0.22))
                    .accessibilityHidden(true)
                EntryRowText(title: user, userName: detail, url: "")
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(String(localized: "Passkey, \(user), \(detail)", bundle: .module)))
        .accessibilityAddTraits(.isButton)
    }

    private func row(_ entry: AutoFillEntry) -> some View {
        Button {
            model.choose(entry)
        } label: {
            HStack(spacing: Self.tileGap) {
                EntryIcon(
                    iconID: entry.iconID, customIconID: nil, title: entry.title, images: nil,
                    size: Self.tileSize)
                EntryRowText(title: entry.title, userName: entry.userName, url: entry.url)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
    }
}

/// Saves a new passkey: where it goes, then Save. A failed save shows why and can be tried
/// again; nothing reaches the site until the file holds the passkey. Once the passkey's
/// entry exists (a failed save), the group is fixed: a retry saves that same entry.
struct AutoFillRegistrationForm: View {
    @Bindable var model: AutoFillModel

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label(L("Save a Passkey"), systemImage: "person.badge.key")
                .font(.title3.weight(.semibold))
                .accessibilityAddTraits(.isHeader)
            if let request = model.registration {
                Grid(alignment: .leading, horizontalSpacing: 12, verticalSpacing: 6) {
                    GridRow {
                        Text(L("Site")).foregroundStyle(.secondary)
                        Text(request.relyingParty).lineLimit(1).textSelection(.enabled)
                    }
                    .accessibilityElement(children: .combine)
                    GridRow {
                        Text(L("User Name")).foregroundStyle(.secondary)
                        Group {
                            if request.userName.isEmpty {
                                Text(L("(no user name)")).foregroundStyle(.secondary)
                            } else {
                                Text(request.userName).textSelection(.enabled)
                            }
                        }
                        .lineLimit(1)
                    }
                    .accessibilityElement(children: .combine)
                    if let database = model.selected {
                        GridRow {
                            Text(L("Database")).foregroundStyle(.secondary)
                            Text(database.displayName).lineLimit(1)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            Group {
                if !model.updatable.isEmpty {
                    Picker(L("Save in"), selection: $model.updateID) {
                        ForEach(model.updatable) { entry in
                            Text(verbatim: label(entry)).tag(Optional(entry.id))
                        }
                        Text(L("A new entry")).tag(String?.none)
                    }
                }
                if model.updateID == nil {
                    Picker(L("Group"), selection: $model.groupID) {
                        ForEach(model.groups) { group in
                            Text(group.path).tag(Optional(group.id))
                        }
                    }
                }
            }
            .disabled(model.isSaving || model.createdEntryID != nil)
            if let failure = model.failure {
                AutoFillErrorLine(message: failure.message)
            }
            Spacer(minLength: 0)
            HStack {
                if model.isSaving {
                    ProgressView().controlSize(.small).accessibilityHidden(true)
                    Text(L("Saving…")).foregroundStyle(.secondary)
                }
                Spacer()
                Button(model.failure == nil ? L("Save Passkey") : L("Try Again")) {
                    Task { await model.registerPasskey() }
                }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(model.isSaving || (model.updateID == nil && model.groups.isEmpty))
            }
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func label(_ entry: AutoFillEntry) -> String {
        let title = entry.title.isEmpty ? entry.url : entry.title
        return entry.userName.isEmpty ? title : "\(title) (\(entry.userName))"
    }
}

/// The request cannot be served here; Close tells the system it failed.
struct AutoFillRefusal: View {
    var model: AutoFillModel

    var body: some View {
        ContentUnavailableView {
            Label(
                model.mode == .passkeyRegistration ? L("Cannot Save Passkey")
                    : model.mode == .passwordSaving ? L("Cannot Save Login") : L("Cannot Continue"),
                systemImage: "exclamationmark.triangle")
        } description: {
            Text((model.mode == .passwordSaving ? model.failure?.loginMessage : model.failure?.message) ?? "")
        }
    }
}
