import KPZUI
import SwiftUI

struct PhoneSaveStatus: View {
    let editor: DatabaseEditor
    let phone: PhoneModel
    @State private var upgrade = false
    @State private var merging = false
    @State private var discard = false

    @ViewBuilder var body: some View {
        if editor.isSaving || merging {
            ProgressView(merging ? "Merging…" : "Saving…")
        } else if editor.hasUnsavedChanges || editor.lastFailure != nil ||
                    !editor.keptChanges.isEmpty || editor.lastMerge != nil || editor.mergeWasCut {
            VStack(alignment: .leading, spacing: 8) {
                if let failure = editor.lastFailure {
                    WarningLabel(Text(message(failure)))
                }
                if editor.hasUnsavedChanges {
                    if editor.lastFailure == .needsUpgrade || !editor.allowUpgrade {
                        Button("Upgrade and Save…") { upgrade = true }
                    } else {
                        Button("Save Changes") { phone.save() }
                    }
                    Text("Unsaved changes go to encrypted recovery if the file cannot be saved on lock.")
                        .foregroundStyle(.secondary)
                }
                if !editor.keptChanges.isEmpty {
                    Label("Encrypted changes are available on this iPhone.", systemImage: "clock.arrow.circlepath")
                    Button("Merge Recovered Changes") {
                        merging = true
                        Task {
                            await editor.mergeKeptChanges()
                            merging = false
                        }
                    }
                    Button("Discard Recovered Changes…", role: .destructive) { discard = true }
                }
                if editor.mergeWasCut {
                    Label { Text(DatabaseEditor.mergeWasCutMessage) } icon: { Image(systemName: "arrow.triangle.merge") }
                    Button("Dismiss") { editor.dismissMergeWasCut() }
                }
                if let summary = editor.lastMergeSummary {
                    Label(
                        editor.lastMergeWasKept
                            ? "Recovered changes merged: \(summary)."
                            : "Merged changes from another app or device: \(summary).",
                        systemImage: "arrow.triangle.merge")
                    Button("Dismiss") { editor.dismissMergeNotice() }
                }
            }
            .font(.subheadline)
            .buttonStyle(.borderless)
            .padding(.vertical, 6)
            .confirmationDialog("Save as KDBX 4.1?", isPresented: $upgrade, titleVisibility: .visible) {
                Button("Upgrade and Save") {
                    editor.allowUpgrade = true
                    phone.save()
                }
            } message: {
                Text("Older readers may no longer open this file. The previous version will be backed up.")
            }
            .background {  // One view cannot show two of these.
                Color.clear.confirmationDialog(
                    "Discard the recovered changes?", isPresented: $discard, titleVisibility: .visible
                ) {
                    Button("Discard Changes", role: .destructive) { editor.discardKeptChanges() }
                } message: {
                    Text("They were never written to the database file. This cannot be undone.")
                }
            }
        }
    }

    private func message(_ failure: SaveFailure) -> String {
        switch failure {
        case .readOnly, .noWriteAccess: "Files has not granted write access. Check permissions and reopen the database."
        case .fileMissing: "The original file is unavailable. Check its location in Files."
        case .otherCredentials: "The other copy uses different credentials. Keep both versions."
        case .cannotMerge: "The copies could not be merged safely. Keep both versions."
        case .keptWithOtherKey: "Some kept changes are encrypted with another master key, an older or a newer one. Use Recover a Backup, save a copy and open it with the key you used then."
        case .writeFailed: "Save failed. Check free space and provider access."
        case .diskFull: "Save failed: there is no free space. The file is unchanged. Free some space, then try again."
        case .needsUpgrade: "This database needs an upgrade before saving."
        case .hardwareKey: "The database needs a hardware key."
        case .cloud(let problem): problem.message
        }
    }
}
