// Password Health: weak, reused and expired passwords of the open database. The Mac shows
// it as a sheet, the iPhone as a page.

import KPZCore
import SwiftUI

/// The lists of the report. `openEntry` shows an entry the user picked; `changed` runs after
/// one was left out or taken back (the iPhone saves then).
public struct HealthView: View {
    let model: HealthModel
    let changed: () -> Void
    let openEntry: (String) -> Void

    public init(
        model: HealthModel, changed: @escaping () -> Void = {},
        openEntry: @escaping (String) -> Void
    ) {
        self.model = model
        self.changed = changed
        self.openEntry = openEntry
    }

    public var body: some View {
        List {
            Section {
                if model.failed {
                    Label(L("The passwords could not be checked."), systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.orange)
                } else if let report = model.report {
                    summary(report)
                } else {
                    HStack(spacing: 10) {
                        ProgressView().controlSize(.small)
                        Text(L("Checking…"))
                    }
                }
            } footer: {
                Text(L("This check runs on this device and nothing is sent."))
            }
            if !model.reused.isEmpty {
                Section(L("Reused Passwords")) {
                    ForEach(model.reused, id: \.first?.reuseGroup) { group in
                        Text(L("\(group.count) entries with the same password"))
                            .font(.callout).foregroundStyle(.secondary)
                        ForEach(group, id: \.entry.id) { row($0.entry) }
                    }
                }
            }
            section(L("Weak Passwords"), model.weak) { Text(Self.reason($0)) }
            section(L("Expired"), model.expired) { date($0) }
            section(L("Expires Soon"), model.expiring) { date($0) }
            if !model.excluded.isEmpty {
                Section(L("Not Checked")) {
                    ForEach(model.excluded) { row($0, checked: false) }
                }
            }
        }
        .task { await model.refresh() }
    }

    @ViewBuilder private func summary(_ report: HealthReport) -> some View {
        if model.isFine {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text(L("No problems found")).font(.headline)
                    Text(L("\(Int(report.checked)) passwords checked")).foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: "checkmark.shield.fill").foregroundStyle(.green)
            }
        } else {
            Label(L("\(Int(report.checked)) passwords checked"), systemImage: "checkmark.shield")
        }
    }

    @ViewBuilder private func section(
        _ title: LocalizedStringResource, _ items: [HealthItem],
        @ViewBuilder note: @escaping (HealthItem) -> some View
    ) -> some View {
        if !items.isEmpty {
            Section(title) {
                ForEach(items, id: \.entry.id) { item in row(item.entry) { note(item) } }
            }
        }
    }

    private func row(
        _ entry: EntrySummary, checked: Bool = true,
        @ViewBuilder note: () -> some View = { EmptyView() }
    ) -> some View {
        HStack(spacing: 12) {
            Button { openEntry(entry.id) } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        if let title = entry.title, !title.isEmpty {
                            Text(verbatim: title)
                        } else {
                            Text(L("Untitled"))
                        }
                        if let user = entry.userName, !user.isEmpty {
                            Text(verbatim: user).font(.callout).foregroundStyle(.secondary)
                        }
                    }
                    .lineLimit(1)
                    Spacer()
                    note().font(.callout).foregroundStyle(.secondary)
                        .multilineTextAlignment(.trailing)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint(Text(L("Shows the entry")))
            Menu {
                actions(entry, checked: checked)
            } label: {
                Label(L("More"), systemImage: "ellipsis.circle").labelStyle(.iconOnly)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
        }
        .contextMenu { actions(entry, checked: checked) }
    }

    @ViewBuilder private func actions(_ entry: EntrySummary, checked: Bool) -> some View {
        Button(L("Show Entry"), systemImage: "arrow.forward.circle") { openEntry(entry.id) }
        Button(
            checked ? L("Don’t Check This Password") : L("Check This Password Again"),
            systemImage: checked ? "eye.slash" : "checkmark.shield"
        ) {
            Task {
                await model.setChecked(!checked, entry: entry.id)
                changed()
            }
        }
    }

    @ViewBuilder private func date(_ item: HealthItem) -> some View {
        if let expires = item.entry.expiresAt {
            Text(Date(unixSeconds: expires), format: .dateTime.year().month().day())
        }
    }

    /// Why a password is weak, in a few words: its first weakness, else its rating.
    static func reason(_ item: HealthItem) -> LocalizedStringResource {
        switch item.weaknesses.first {
        case .short: L("Too short")
        case .commonPassword: L("A common password")
        case .dictionaryWord: L("Contains a common word")
        case .repeats: L("Repeats characters")
        case .sequence: L("Contains a sequence")
        case .keyboardWalk: L("Follows the keyboard")
        case .date: L("Contains a date")
        case .fewCharacterClasses: L("Few kinds of characters")
        case nil: StrengthMeter.name(item.weak ?? .weak)
        }
    }
}

/// The report as a sheet over a database window.
struct HealthSheet: View {
    @State private var model: HealthModel
    let openEntry: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    init(editor: DatabaseEditor, openEntry: @escaping (String) -> Void) {
        _model = State(initialValue: HealthModel(editor: editor))
        self.openEntry = openEntry
    }

    var body: some View {
        HealthSheetContent(model: model, close: { dismiss() }) { id in
            dismiss()
            openEntry(id)
        }
    }
}

struct HealthSheetContent: View {
    let model: HealthModel
    let close: () -> Void
    let openEntry: (String) -> Void

    var body: some View {
        VStack(spacing: 0) {
            Text(L("Password Health")).font(.headline).padding()
            Divider()
            HealthView(model: model, openEntry: openEntry)
            Divider()
            HStack {
                Spacer()
                Button(L("Done"), action: close).keyboardShortcut(.defaultAction)
            }
            .padding()
        }
        .frame(minWidth: 480, minHeight: 480)
    }
}
