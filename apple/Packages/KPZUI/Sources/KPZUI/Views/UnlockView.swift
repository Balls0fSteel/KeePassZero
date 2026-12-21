// The unlock form shown in a locked tab (UX.md, Unlock form).

import SwiftUI

/// Password, key file, Touch ID, error, progress.
public struct UnlockView: View {
    @Bindable var session: DatabaseSession
    /// Replaces what the Touch ID button does (previews); nil runs the session's quick
    /// unlock. The button shows only when the form's `canQuickUnlock` is true.
    var onQuickUnlock: (() -> Void)?

    @FocusState private var passwordFocused: Bool
    @State private var isPickingKeyFile = false

    public init(session: DatabaseSession, onQuickUnlock: (() -> Void)? = nil) {
        self.session = session
        self.onQuickUnlock = onQuickUnlock
    }

    public var body: some View {
        @Bindable var form = session.unlockForm
        VStack(spacing: 20) {
            VStack(spacing: 6) {
                Image(systemName: "lock.fill")
                    .font(.system(size: 40))
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
                Text(session.displayName)
                    .font(.title2.weight(.semibold))
                    .accessibilityAddTraits(.isHeader)
                Text(L("This database is locked."))
                    .foregroundStyle(.secondary)
            }

            VStack(alignment: .leading, spacing: 12) {
                SecureField(L("Password"), text: $form.password)
                    .textFieldStyle(.roundedBorder)
                    .focused($passwordFocused)
                    .disabled(form.isBusy)
                    .onSubmit(unlock)
                    .accessibilityLabel(Text(L("Password")))

                keyFileRow(form: form)

                #if os(macOS)
                HardwareKeyControl(choice: form.hardwareKey, isLocked: form.isBusy)
                if form.hardwareKey.isOn {
                    Text(L("Touch ID is not used with a hardware key: the key is asked at every unlock."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                #endif

                if form.canQuickUnlock, !form.hardwareKey.isOn {
                    Button {
                        if let onQuickUnlock {
                            onQuickUnlock()
                        } else {
                            Task { await session.quickUnlock() }
                        }
                    } label: {
                        Label(BiometricLabel.unlock, systemImage: BiometricLabel.icon)
                    }
                    .disabled(form.isBusy)
                    .help(Text(BiometricLabel.unlock))
                }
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

            HStack(spacing: 12) {
                if form.isBusy {
                    // One element for VoiceOver: the text says what the spinner shows.
                    if form.isWaitingForKey {
                        Image(systemName: "key.radiowaves.forward")
                            .foregroundStyle(.blue)
                            .accessibilityHidden(true)
                        Text(L("Touch your key if it blinks."))
                            .foregroundStyle(.secondary)
                            .accessibilityAddTraits(.updatesFrequently)
                    } else {
                        ProgressView()
                            .controlSize(.small)
                            .accessibilityHidden(true)
                        Text(L("Unlocking…"))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(L("Cancel")) {
                        session.cancelUnlock()
                    }
                    .keyboardShortcut(.cancelAction)
                } else {
                    Spacer()
                    Button(L("Unlock"), action: unlock)
                        .keyboardShortcut(.defaultAction)
                        .buttonStyle(.borderedProminent)
                        .controlSize(.large)
                }
            }
        }
        #if os(macOS)
        .frame(width: 340)
        .padding(40)
        #else
        .frame(maxWidth: 380)
        .padding(22)
        #endif
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear {
            passwordFocused = !form.canQuickUnlock
        }
        .alert(
            Text(L("Unlock with an unusual key derivation?")),
            isPresented: Binding(
                get: { session.unlockForm.unusualCost != nil },
                set: { if !$0, session.unlockForm.unusualCost != nil { session.declineUnusualCost() } }),
            presenting: session.unlockForm.unusualCost
        ) { _ in
            Button(L("Cancel"), role: .cancel) { session.declineUnusualCost() }
            Button(L("Unlock Anyway")) { Task { await session.approveUnusualCost() } }
        } message: { cost in
            Text(cost.message)
        }
        .fileImporter(
            isPresented: $isPickingKeyFile, allowedContentTypes: [.item],
            allowsMultipleSelection: false
        ) { result in
            if case .success(let urls) = result, let url = urls.first {
                session.unlockForm.keyFileURL = url
            }
        }
    }

    @ViewBuilder
    private func keyFileRow(form: UnlockModel) -> some View {
        @Bindable var form = form
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                if let url = form.keyFileURL {
                    Label(url.lastPathComponent, systemImage: "key")
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .accessibilityLabel(Text(L("Key file: \(url.lastPathComponent)")))
                    Spacer()
                    Button(L("Remove")) { form.keyFileURL = nil }
                        .disabled(form.isBusy)
                        .accessibilityLabel(Text(L("Remove key file")))
                } else {
                    Button(L("Choose Key File…")) { isPickingKeyFile = true }
                        .disabled(form.isBusy)
                        .accessibilityHint(Text(L("Optional. Picks a key file to unlock with.")))
                    Spacer()
                    Text(L("Optional"))
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)  // in the button's hint
                }
            }
            if form.keyFileURL != nil {
                Toggle(L("Remember this key file"), isOn: $form.rememberKeyFile)
                    .disabled(form.isBusy)
            }
        }
    }

    private func unlock() {
        let form = session.unlockForm
        guard !form.isBusy, session.state != .unlocking else { return }
        let password = form.password
        let keyFile = form.keyFileURL
        Task { await session.unlock(password: password, keyFile: keyFile) }
    }
}
