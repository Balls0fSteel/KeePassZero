// What the window says about saving (M5; UX.md, Editing): banners above the entry table for
// changes kept at an earlier lock, a failed save and a merge from another app or device,
// and the save state in the toolbar. Messages carry no names, paths or values (rule 4).

import KPZCore
import KPZPlatform
import SwiftUI

/// The banners of one unlocked database, newest concern first.
public struct EditorStatusBanners: View {
    let editor: DatabaseEditor
    @State private var choosingFile = false
    @State private var choseOtherFile = false
    /// The file has no header hash (KDBX 3.1): the upgrade question warns about it.
    let missingHeaderHash: Bool
    public init(editor: DatabaseEditor) {
        self.editor = editor
        self.missingHeaderHash = (try? editor.vault.info().missingHeaderHash) ?? false
    }

    public var body: some View {
        VStack(spacing: 0) {
            if let newest = editor.keptChanges.map(\.date).max() {
                KeptChangesBanner(
                    date: newest, isSaving: editor.isSaving,
                    merge: { Task { await editor.mergeKeptChanges() } },
                    discard: editor.discardKeptChanges)
            }
            if editor.isAskingKey {
                StatusBanner(
                    symbol: "key.radiowaves.forward", tint: .blue,
                    message: Text(L("Touch your key if it blinks."))
                ) {
                    Button(L("Cancel")) { editor.cancelKeyWait() }
                        .accessibilityLabel(Text(L("Cancel waiting for the hardware key")))
                }
            }
            if let failure = editor.lastFailure {
                SaveFailureBanner(
                    failure: failure, missingHeaderHash: failure == .needsUpgrade && missingHeaderHash,
                    isSaving: editor.isSaving,
                    retry: { Task { await editor.save() } },
                    upgrade: {
                        editor.allowUpgrade = true
                        Task { await editor.save() }
                    },
                    chooseFile: { choosingFile = true })
            }
            if editor.mergeWasCut {
                StatusBanner(
                    symbol: "arrow.triangle.merge", tint: .orange, message: Text(DatabaseEditor.mergeWasCutMessage),
                    dismiss: editor.dismissMergeWasCut
                ) {
                    EmptyView()
                }
            }
            if let merge = editor.lastMerge {
                MergeBanner(report: merge, wasKept: editor.lastMergeWasKept, dismiss: editor.dismissMergeNotice)
            }
        }
        .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.item]) { result in
            // A cancelled picker changes nothing; another file is refused with a word.
            guard case .success(let url) = result else { return }
            if editor.grantWriteAccess?(url) != true { choseOtherFile = true }
        }
        .fileDialogDefaultDirectory(editor.fileFolder)
        .alert(Text(L("That is another file")), isPresented: $choseOtherFile) {
            Button(L("OK"), role: .cancel) {}
        } message: {
            Text(L("Choose this database's own file to allow saving it."))
        }
        .animation(.default, value: editor.lastFailure)
        .animation(.default, value: editor.lastMerge)
    }
}

/// Changes an earlier lock could not write: merge them in or discard them (asks first).
struct KeptChangesBanner: View {
    let date: Date
    let isSaving: Bool
    let merge: () -> Void
    let discard: () -> Void
    @State private var confirmDiscard = false

    var body: some View {
        StatusBanner(
            symbol: "clock.arrow.circlepath", tint: .orange,
            message: Text(L("Changes from \(date.formatted(date: .abbreviated, time: .shortened)) could not be saved before the database locked."))
        ) {
            Button(L("Merge Them In"), action: merge)
                .disabled(isSaving)
            Button(L("Discard…")) { confirmDiscard = true }
        }
        .confirmationDialog(
            Text(L("Discard the changes kept at the lock?")), isPresented: $confirmDiscard
        ) {
            Button(L("Discard Changes"), role: .destructive, action: discard)
            Button(L("Cancel"), role: .cancel) {}
        } message: {
            Text(L("They were never written to the database file. This cannot be undone."))
        }
    }
}

/// A failed save: what happened in plain words and what to do.
struct SaveFailureBanner: View {
    let failure: SaveFailure
    let missingHeaderHash: Bool
    let isSaving: Bool
    let retry: () -> Void
    let upgrade: () -> Void
    var chooseFile: () -> Void = {}

    var body: some View {
        if failure == .needsUpgrade {
            StatusBanner(
                symbol: "arrow.up.doc", tint: .blue,
                message: Text(upgradeMessage)
            ) {
                Button(L("Save in the Newer Format"), action: upgrade)
                    .disabled(isSaving)
            }
        } else {
            StatusBanner(
                symbol: "exclamationmark.triangle.fill", tint: .red,
                message: Self.text(failure)
            ) {
                if failure == .noWriteAccess {
                    Button(L("Allow Saving…"), action: chooseFile)
                        .disabled(isSaving)
                } else if failure != .readOnly, failure != .keptWithOtherKey {
                    Button(L("Try Again"), action: retry)
                        .disabled(isSaving)
                }
            }
        }
    }

    private var upgradeMessage: LocalizedStringResource {
        missingHeaderHash
            ? L("This database uses an older format (KDBX 3.1). Saving writes the newer KDBX 4.1, which other KeePass apps from recent years open. The file also lacks the check that would have shown tampering with its header, so saving it in the newer format is recommended.")
            : L("This database uses an older format (KDBX 3.1). Saving writes the newer KDBX 4.1, which other KeePass apps from recent years open. Your changes are not saved until you allow it.")
    }

    /// The words for a failure; a hardware-key failure carries its own.
    static func text(_ failure: SaveFailure) -> Text {
        if case .hardwareKey(let problem) = failure {
            return Text(
                verbatim: String(localized: "Changes are not saved.", bundle: .module) + " " + problem.message)
        }
        if case .cloud(let problem) = failure {
            return Text(
                verbatim: String(localized: "Changes are not saved.", bundle: .module) + " " + problem.message)
        }
        return Text(message(failure))
    }

    /// The words for each failure.
    static func message(_ failure: SaveFailure) -> LocalizedStringResource {
        switch failure {
        case .readOnly:
            L("Changes are not saved: the database file is locked or read-only on disk (for example Locked in the Finder's Get Info window). Unlock it there, then edit again.")
        case .noWriteAccess:
            L("VaultBadger may only read this file, because an earlier version opened it, so changes cannot be saved. Choose the file again to allow saving.")
        case .fileMissing:
            L("Changes are not saved: the database file was moved or deleted. Your changes are kept until the database locks.")
        case .otherCredentials:
            L("Changes are not saved: the file was changed elsewhere with a different password or key file, so it cannot be merged.")
        case .cannotMerge:
            L("Could not merge safely. Keep both copies and review them before replacing either one.")
        case .keptWithOtherKey:
            L("Some kept changes are encrypted with another master key, an older or a newer one. Choose Recover a Backup, save a copy and open it with the key you used then.")
        case .writeFailed:
            L("Changes could not be saved. The file on disk is unchanged.")
        case .diskFull:
            L("Changes could not be saved: the disk is full. The file on disk is unchanged. Free some space, then try again.")
        case .needsUpgrade:
            L("This database must be saved in the newer format first.")
        case .hardwareKey:
            L("Changes are not saved: the hardware key did not answer.")
        case .cloud:
            L("Changes are not saved.")
        }
    }
}

extension DatabaseEditor {
    /// What the last merge brought in ("2 entries added and 1 entry updated"); nil when nothing.
    public var lastMergeSummary: String? { lastMerge.map(MergeBanner.summary) }

    /// The words for `mergeWasCut`.
    public static var mergeWasCutMessage: LocalizedStringResource {
        L("The database locked before the other file was merged. Nothing of that file was added. Choose Merge Another File… again.")
    }
    public func dismissMergeWasCut() { mergeWasCut = false }
}

/// What a merge from another app or device brought in.
struct MergeBanner: View {
    let report: MergeReport
    /// The changes are this device's own, kept at an earlier lock.
    var wasKept = false
    let dismiss: () -> Void

    var body: some View {
        StatusBanner(
            symbol: "arrow.triangle.merge", tint: .blue,
            message: Text(wasKept
                ? L("Recovered changes merged: \(Self.summary(report)).")
                : L("Merged changes from another app or device: \(Self.summary(report)).")),
            dismiss: dismiss
        ) {
            EmptyView()
        }
    }

    /// "2 entries added, 1 updated" and the like.
    static func summary(_ report: MergeReport) -> String {
        var parts: [String] = []
        func add(_ count: UInt64, _ text: LocalizedStringResource) {
            if count > 0 { parts.append(String(localized: text)) }
        }
        add(report.entriesAdded, L("\(Int(report.entriesAdded)) entries added"))
        add(report.entriesUpdated, L("\(Int(report.entriesUpdated)) entries updated"))
        add(report.entriesMoved, L("\(Int(report.entriesMoved)) entries moved"))
        add(report.entriesDeleted, L("\(Int(report.entriesDeleted)) entries deleted"))
        let groups = report.groupsAdded + report.groupsUpdated + report.groupsMoved + report.groupsDeleted
        add(groups, L("\(Int(groups)) group changes"))
        if parts.isEmpty { parts.append(String(localized: L("database details updated"))) }
        return parts.formatted(.list(type: .and))
    }
}

/// One banner: a symbol, a message, actions and an optional close button. Opaque surface,
/// high contrast (UX.md, Liquid Glass).
struct StatusBanner<Actions: View>: View {
    let symbol: String
    let tint: Color
    let message: Text
    var dismiss: (() -> Void)?
    @ViewBuilder let actions: () -> Actions

    init(
        symbol: String, tint: Color, message: Text, dismiss: (() -> Void)? = nil,
        @ViewBuilder actions: @escaping () -> Actions
    ) {
        self.symbol = symbol
        self.tint = tint
        self.message = message
        self.dismiss = dismiss
        self.actions = actions
    }

    var body: some View {
        HStack(alignment: .center, spacing: 10) {
            Image(systemName: symbol)
                .foregroundStyle(tint)
                .font(.title3)
                .accessibilityHidden(true)
            // In a narrow column the buttons go under the words, not cut beside them.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) {
                    words.frame(minWidth: 260, idealWidth: 260, maxWidth: .infinity, alignment: .leading)
                    HStack(spacing: 10) { actions() }.fixedSize()
                }
                VStack(alignment: .leading, spacing: 6) {
                    words.frame(maxWidth: .infinity, alignment: .leading)
                    HStack(spacing: 10) { actions() }
                }
            }
            .controlSize(.small)
            if let dismiss {
                Button(action: dismiss) {
                    Image(systemName: "xmark")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text(L("Dismiss")))
                .help(Text(L("Dismiss")))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(tint.opacity(0.12))
        .background(.background)
        .overlay(alignment: .bottom) { Divider() }
        .accessibilityElement(children: .contain)
    }

    private var words: some View {
        message
            .font(.callout)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The toolbar's save state: a Save button whose symbol and help say whether everything is
/// in the file.
public struct SaveStateButton: View {
    let editor: DatabaseEditor

    public init(editor: DatabaseEditor) {
        self.editor = editor
    }

    public var body: some View {
        Button {
            Task { await editor.save() }
        } label: {
            if editor.isSaving {
                Label(L("Saving…"), systemImage: "arrow.triangle.2.circlepath")
            } else if editor.lastFailure != nil {
                Label(L("Not Saved"), systemImage: "exclamationmark.triangle")
            } else if editor.hasUnsavedChanges {
                Label(L("Save"), systemImage: "square.and.arrow.down.badge.clock")
            } else {
                Label(L("Saved"), systemImage: "checkmark.circle")
            }
        }
        .disabled(!editor.hasUnsavedChanges || editor.isSaving)
        .help(Text(helpText))
        .accessibilityLabel(Text(L("Save")))
        .accessibilityValue(Text(helpText))
    }

    private var helpText: LocalizedStringResource {
        if editor.isSaving { return L("Saving…") }
        if let failure = editor.lastFailure, failure != .keptWithOtherKey { return L("The last save failed. See the message above the entries.") }
        if editor.hasUnsavedChanges { return L("Changes not saved yet") }
        return L("Saved to the file. If you use a sync service, check its app for upload status.")
    }
}
