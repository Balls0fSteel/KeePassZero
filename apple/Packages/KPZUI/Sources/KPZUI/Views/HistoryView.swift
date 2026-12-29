// An entry's history (UX.md, Editing): versions newest first; the selected one's fields,
// concealed until revealed and never selectable; Restore and Delete.

import SwiftUI

/// The history sheet of one entry. `done` closes it.
public struct HistoryView: View {
    @Bindable var model: EntryHistoryModel
    var done: () -> Void

    @State private var confirmDelete = false
    /// The iPhone shows one version as a page.
    @State private var showingVersion = false

    public init(model: EntryHistoryModel, done: @escaping () -> Void = {}) {
        self.model = model
        self.done = done
    }

    public var body: some View {
        #if os(macOS)
            columns
        #else
            pages
        #endif
    }

    private var noVersions: some View {
        ContentUnavailableView(
            L("No Earlier Versions"), systemImage: "clock.arrow.circlepath",
            description: Text(L("Each saved edit keeps the previous version here.")))
    }

    #if !os(macOS)
        private var pages: some View {
            NavigationStack {
                Group {
                    if model.versions.isEmpty { noVersions } else { versionPageList }
                }
                .navigationTitle(Text(L("Earlier Versions")))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { Button(L("Done"), action: done) }
                .navigationDestination(isPresented: $showingVersion) {
                    versionDetail
                        .navigationTitle(Text(L("Selected version")))
                        .navigationBarTitleDisplayMode(.inline)
                        .safeAreaInset(edge: .bottom) { versionBar }
                        .onDisappear { for field in model.revealed { model.hide(field) } }
                        .confirmationDialog(
                            Text(L("Delete this version?")), isPresented: $confirmDelete,
                            titleVisibility: .visible
                        ) {
                            Button(L("Delete Version"), role: .destructive) {
                                if model.deleteSelected() { showingVersion = false }
                            }
                        } message: {
                            Text(L("The version is removed from the history. Undo can bring it back."))
                        }
                }
            }
        }

        private var versionPageList: some View {
            List(model.versions) { version in
                Button {
                    model.selection = version.id
                    showingVersion = true
                } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            if let modified = version.modified {
                                Text(modified, format: .dateTime.year().month().day().hour().minute())
                            }
                            Text(version.title.isEmpty ? String(localized: "Untitled", bundle: .module) : version.title)
                                .font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
                        }
                        Spacer()
                        Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                            .accessibilityHidden(true)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }

        private var versionBar: some View {
            VStack(spacing: 8) {
                if model.failed {
                    Label(L("The history could not be changed."), systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.red).font(.callout)
                }
                HStack {
                    Button(L("Delete Version…"), role: .destructive) { confirmDelete = true }
                    Spacer()
                    Button(L("Restore This Version")) { if model.restoreSelected() { done() } }
                        .fontWeight(.semibold)
                }
            }
            .padding()
            .background(.bar)
        }
    #endif

    private var columns: some View {
        VStack(spacing: 0) {
            if model.versions.isEmpty {
                noVersions.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                HStack(spacing: 0) {
                    versionList
                        .frame(width: 240)
                    Divider()
                    versionDetail
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            Divider()
            bottomBar
        }
        .frame(minWidth: 640, minHeight: 420)
        .confirmationDialog(
            Text(L("Delete this version?")), isPresented: $confirmDelete
        ) {
            Button(role: .destructive) {
                model.deleteSelected()
            } label: {
                Text(L("Delete Version"))
            }
        } message: {
            Text(L("The version is removed from the history. Undo can bring it back."))
        }
    }

    private var versionList: some View {
        List(model.versions, selection: $model.selection) { version in
            VStack(alignment: .leading, spacing: 2) {
                Text(version.title.isEmpty ? String(localized: "Untitled", bundle: .module) : version.title)
                    .lineLimit(1)
                if let modified = version.modified {
                    Text(modified, format: .dateTime.year().month().day().hour().minute())
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .tag(version.id)
            .accessibilityElement(children: .combine)
        }
        .accessibilityLabel(Text(L("Versions")))
    }

    @ViewBuilder private var versionDetail: some View {
        if model.selection == nil {
            ContentUnavailableView(L("No Version Selected"), systemImage: "clock")
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    #if os(macOS)  // The phone's page has it as its title.
                        Text(L("Selected version"))
                            .font(.title2.weight(.semibold))
                            .padding(.bottom, 6)
                            .accessibilityAddTraits(.isHeader)
                    #endif
                    ForEach(model.fields) { field in
                        HistoryFieldRow(model: model, field: field)
                        Divider()
                    }
                    ForEach(model.addedFields) { field in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(field.label).font(.caption).foregroundStyle(.secondary)
                            CurrentFieldValue(field: field, added: true)
                        }
                        .padding(.vertical, 10)
                        .accessibilityElement(children: .combine)
                        Divider()
                    }
                    if !model.tags.isEmpty {
                        TagsRow(tags: model.tags)
                        Divider()
                    }
                    if !model.attachments.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(L("Attachments"))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Text(model.attachments.joined(separator: ", "))
                        }
                        .padding(.vertical, 10)
                        .accessibilityElement(children: .combine)
                    }
                }
                .padding(20)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            #if os(macOS)
            .background(Color(nsColor: .textBackgroundColor))
            #else
            .background(Color(uiColor: .systemBackground))
            #endif
        }
    }

    private var bottomBar: some View {
        HStack {
            if !model.versions.isEmpty {
                Button(role: .destructive) {
                    confirmDelete = true
                } label: {
                    Text(L("Delete Version…"))
                }
                .disabled(model.selection == nil)
            }
            if model.failed {
                Label(L("The history could not be changed."), systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.red)
                    .font(.callout)
            }
            Spacer()
            if !model.versions.isEmpty {
                Button {
                    if model.restoreSelected() { done() }
                } label: {
                    Text(L("Restore This Version"))
                }
                .disabled(model.selection == nil)
            }
            Button {
                done()
            } label: {
                Text(L("Done"))
            }
            .keyboardShortcut(.defaultAction)
        }
        .padding(12)
    }
}

private struct CurrentFieldValue: View {
    let field: FieldRow
    let added: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Label(added ? L("Added since this version") : L("Changed since this version"),
                  systemImage: added ? "plus.circle" : "arrow.turn.down.right")
                .font(.caption.weight(.medium))
                .foregroundStyle(.secondary)
            if field.isConcealed {
                Text(L("Hidden"))
            } else {
                Text(verbatim: field.value ?? "")
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// One field of a history version: label, value (concealed until revealed), reveal button.
struct HistoryFieldRow: View {
    let model: EntryHistoryModel
    let field: FieldRow

    private var isRevealed: Bool { model.revealed.contains(field.id) }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(field.label)
                .font(.caption)
                .foregroundStyle(.secondary)
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Group {
                    if field.isConcealed {
                        if isRevealed {
                            // Never selectable (`FieldRow.isSelectable`).
                            Text(field.value ?? "")
                                .font(.system(.body, design: .monospaced))
                                .textSelection(.disabled)
                        } else {
                            Text(verbatim: "••••••••••")
                                .font(.system(.body, design: .monospaced))
                                .accessibilityLabel(Text(L("Hidden")))
                        }
                    } else {
                        Text(field.value ?? "")
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if field.isConcealed {
                    Button {
                        model.reveal(field.id)
                    } label: {
                        Image(systemName: isRevealed ? "eye.slash" : "eye").tapTarget()
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel(
                        Text(isRevealed ? L("Hide \(field.label)") : L("Show \(field.label)")))
                    .help(Text(isRevealed ? L("Hide") : L("Show")))
                }
            }
            switch model.differences[field.id] {
            case .changed(let current):
                CurrentFieldValue(field: current, added: false)
            case .removed:
                Label(L("Removed or cleared since this version"), systemImage: "minus.circle")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            case nil:
                EmptyView()
            }
        }
        .padding(.vertical, 10)
        .accessibilityElement(children: .contain)
    }
}
