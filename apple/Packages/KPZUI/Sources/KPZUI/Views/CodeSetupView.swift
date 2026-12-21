// Storing a one-time code from a setup link (CodeSetup.swift): the banner while the link
// waits for an unlocked database, and the sheet that asks which entry gets the code.

import SwiftUI

/// Above a locked database or the welcome view while a link waits; anywhere when a link was
/// refused. Shows nothing otherwise.
public struct CodeSetupBanner: View {
    let app: AppModel
    /// The view below shows an unlocked database: the sheet asks there, not the banner.
    let unlocked: Bool

    public init(app: AppModel, unlocked: Bool) {
        self.app = app
        self.unlocked = unlocked
    }

    public var body: some View {
        if let problem = app.codeSetupProblem {
            StatusBanner(
                symbol: "exclamationmark.triangle.fill", tint: .orange,
                message: Text(
                    problem == .unsupported
                        ? L("This link sets up a kind of one-time code KeePassZero does not support.")
                        : L("This link does not hold a readable one-time code.")),
                dismiss: { app.endCodeSetup() }
            ) {}
        } else if let request = app.codeSetup, !unlocked {
            StatusBanner(symbol: "clock.badge.checkmark", tint: .blue, message: message(request)) {
                Button(L("Cancel")) { app.endCodeSetup() }
                    .accessibilityLabel(Text(L("Cancel setting up the one-time code")))
            }
        }
    }

    private func message(_ request: CodeSetupRequest) -> Text {
        if let name = request.name {
            Text(L("Unlock a database to add the one-time code for \(name)."))
        } else {
            Text(L("Unlock a database to add the one-time code."))
        }
    }
}

/// Asks which entry gets the code. `done` closes the sheet; true when the code was stored.
public struct CodeSetupView: View {
    @Bindable var model: CodeSetupModel
    let done: (Bool) -> Void

    public init(model: CodeSetupModel, done: @escaping (Bool) -> Void) {
        self.model = model
        self.done = done
    }

    public var body: some View {
        #if os(macOS)
            VStack(alignment: .leading, spacing: 12) {
                header
                if model.databases.count > 1 { databasePicker }
                TextField(L("Search entries"), text: $model.query)
                    .textFieldStyle(.roundedBorder)
                List(selection: $model.choice) { rows }
                    .listStyle(.bordered(alternatesRowBackgrounds: false))
                    .accessibilityLabel(Text(L("Entries")))
                notes
                HStack {
                    Spacer()
                    Button(L("Cancel")) { done(false) }
                        .keyboardShortcut(.cancelAction)
                    storeButton
                        .keyboardShortcut(.defaultAction)
                }
            }
            .padding(20)
            .frame(width: 460, height: 520)
        #else
            NavigationStack {
                List {
                    Section {
                        header
                        if model.databases.count > 1 { databasePicker }
                    } footer: {
                        notes
                    }
                    rows
                }
                .searchable(text: $model.query, prompt: Text(L("Search entries")))
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .navigationTitle(Text(L("Set Up Code")))  // the longer title does not fit
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(L("Cancel")) { done(false) }
                    }
                    ToolbarItem(placement: .confirmationAction) { storeButton }
                }
            }
        #endif
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 4) {
            #if os(macOS)
                Label(L("Set Up One-Time Code"), systemImage: "clock.badge.checkmark")
                    .font(.headline)
                    .accessibilityAddTraits(.isHeader)
            #endif
            if let name = model.request.name {
                Text(verbatim: name)
                    .font(.title3.weight(.semibold))
                    .lineLimit(2)
            }
            if model.request.issuer != nil, let account = model.request.account {
                Text(verbatim: account)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            Text(L("Choose the entry you sign in with, or make a new one."))
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var databasePicker: some View {
        Picker(
            L("Database"),
            selection: Binding(
                get: { model.session.id },
                set: { id in
                    if let session = model.databases.first(where: { $0.id == id }) { model.session = session }
                })
        ) {
            ForEach(model.databases, id: \.id) { session in
                Text(verbatim: session.displayName).tag(session.id)
            }
        }
    }

    @ViewBuilder
    private var rows: some View {
        choiceRow(.newEntry) {
            Label(L("New Entry"), systemImage: "plus")
        }
        let suggested = model.suggested
        let others = model.others
        if !suggested.isEmpty {
            Section(L("Suggested")) {
                ForEach(suggested) { row in choiceRow(.entry(row.id)) { CodeSetupRow(row: row) } }
            }
        }
        if !others.isEmpty {
            Section(L("Entries")) {
                ForEach(others) { row in choiceRow(.entry(row.id)) { CodeSetupRow(row: row) } }
            }
        }
    }

    /// The Mac list selects by click and arrow keys; on the phone a tap marks the row.
    @ViewBuilder
    private func choiceRow(_ choice: CodeSetupModel.Choice, @ViewBuilder label: () -> some View) -> some View {
        #if os(macOS)
            label().tag(choice)
        #else
            let chosen = model.choice == choice
            Button {
                model.choice = choice
            } label: {
                HStack {
                    label()
                    Spacer()
                    if chosen {
                        Image(systemName: "checkmark").foregroundStyle(.tint).accessibilityHidden(true)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(chosen ? .isSelected : [])
        #endif
    }

    @ViewBuilder
    private var notes: some View {
        if model.failed {
            AutoFillErrorLine(message: String(localized: L("The code could not be added. Try again.")))
        } else if model.replacesCode {
            Label(
                L("This entry already has a one-time code. The new one replaces it."),
                systemImage: "exclamationmark.triangle.fill"
            )
            .font(.callout)
            .foregroundStyle(.orange)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var storeButton: some View {
        Button(model.replacesCode ? L("Replace Code") : L("Add Code")) {
            if model.store() { done(true) }
        }
        .disabled(!model.canStore)
    }
}

/// One entry in the list: title, user name, and a mark when it has a code already.
private struct CodeSetupRow: View {
    let row: EntryRow

    var body: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                if row.title.isEmpty {
                    Text(L("Untitled")).foregroundStyle(.secondary)
                } else {
                    Text(verbatim: row.title)
                }
                let detail = row.userName.isEmpty ? row.url : row.userName
                if !detail.isEmpty {
                    Text(verbatim: detail).font(.callout).foregroundStyle(.secondary)
                }
            }
            .lineLimit(1)
            Spacer()
            if row.hasOneTimeCode {
                Image(systemName: "clock")
                    .foregroundStyle(.secondary)
                    .help(Text(L("Has a one-time code")))
                    .accessibilityLabel(Text(L("Has a one-time code")))
            }
        }
    }
}
