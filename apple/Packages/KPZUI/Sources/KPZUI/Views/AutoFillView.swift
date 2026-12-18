// The AutoFill extension's sheet (M6): databases, unlock, entries. Hosted by the
// extension's ASCredentialProviderViewController; all state is in `AutoFillModel`.

import KPZCore
import KPZPlatform
import SwiftUI

/// The whole sheet: one of three pages, with Cancel always there.
public struct AutoFillView: View {
    @Bindable var model: AutoFillModel

    public init(model: AutoFillModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            switch model.phase {
            case .choosing:
                AutoFillDatabaseList(model: model)
            case .locked, .unlocking:
                AutoFillUnlockForm(model: model)
            case .unlocked:
                AutoFillEntryList(model: model)
            }
            Divider()
            HStack {
                if model.phase != .choosing, model.databases.count > 1 {
                    Button(L("Other Database")) { model.showDatabases() }
                }
                Spacer()
                Button(L("Cancel"), role: .cancel) { model.cancel() }
                    .keyboardShortcut(.cancelAction)
            }
            .padding(12)
        }
        .frame(minWidth: 420, idealWidth: 480, minHeight: 360, idealHeight: 440)
    }
}

/// The shared recent list.
struct AutoFillDatabaseList: View {
    var model: AutoFillModel

    var body: some View {
        if model.databases.isEmpty {
            ContentUnavailableView {
                Label(L("No Databases"), systemImage: "lock.rectangle.stack")
            } description: {
                Text(L("Open a database in KeePassZero first. AutoFill offers the databases in its recent list."))
            }
        } else {
            List(model.databases) { database in
                Button {
                    model.select(database)
                } label: {
                    Label(database.displayName, systemImage: "lock.rectangle")
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .accessibilityLabel(Text(L("Databases")))
        }
    }
}

/// Password and Touch ID for the selected database. No key-file picker: a remembered key
/// file comes from the app.
struct AutoFillUnlockForm: View {
    @Bindable var model: AutoFillModel
    @FocusState private var passwordFocused: Bool

    var body: some View {
        @Bindable var form = model.unlockForm
        VStack(spacing: 16) {
            VStack(spacing: 6) {
                Image(systemName: "lock.fill")
                    .font(.system(size: 32))
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
                Text(model.selected?.displayName ?? "")
                    .font(.title3.weight(.semibold))
                    .accessibilityAddTraits(.isHeader)
            }
            SecureField(L("Password"), text: $form.password)
                .textFieldStyle(.roundedBorder)
                .focused($passwordFocused)
                .disabled(form.isBusy)
                .onSubmit { Task { await model.unlock() } }
            if form.canQuickUnlock {
                Button {
                    Task { await model.quickUnlock() }
                } label: {
                    Label(L("Unlock with Touch ID"), systemImage: "touchid")
                }
                .disabled(form.isBusy)
            }
            if let message = form.errorMessage {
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
            HStack {
                if form.isBusy {
                    ProgressView().controlSize(.small).accessibilityHidden(true)
                    Text(L("Unlocking…")).foregroundStyle(.secondary)
                    Spacer()
                    Button(L("Stop")) { model.cancelUnlock() }
                } else {
                    Spacer()
                    Button(L("Unlock")) { Task { await model.unlock() } }
                        .keyboardShortcut(.defaultAction)
                        .buttonStyle(.borderedProminent)
                }
            }
        }
        .frame(width: 320)
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear { passwordFocused = true }
    }
}

/// Entries that can fill the request, the matching ones first.
struct AutoFillEntryList: View {
    @Bindable var model: AutoFillModel

    var body: some View {
        VStack(spacing: 0) {
            TextField(L("Search"), text: $model.searchText)
                .textFieldStyle(.roundedBorder)
                .padding(12)
            if let error = model.fillError {
                Text(error).foregroundStyle(.red).padding(.horizontal, 12)
            }
            if model.suggested.isEmpty && model.others.isEmpty {
                ContentUnavailableView(
                    model.mode == .oneTimeCode ? L("No One-Time Codes") : L("No Entries"),
                    systemImage: "magnifyingglass")
            } else {
                List {
                    if !model.suggested.isEmpty {
                        Section(L("Suggested")) {
                            ForEach(model.suggested) { row($0) }
                        }
                    }
                    if !model.others.isEmpty {
                        Section(model.suggested.isEmpty ? L("All Entries") : L("Other Entries")) {
                            ForEach(model.others) { row($0) }
                        }
                    }
                }
            }
        }
    }

    private func row(_ entry: AutoFillEntry) -> some View {
        Button {
            model.choose(entry)
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Group {
                    if entry.title.isEmpty { Text(L("(no title)")) } else { Text(entry.title) }
                }
                .lineLimit(1)
                Text(entry.userName.isEmpty ? entry.url : entry.userName)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}
