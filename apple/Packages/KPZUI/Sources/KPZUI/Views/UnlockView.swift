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

    @State private var showPassword = false

    public var body: some View {
        @Bindable var form = session.unlockForm
        VStack(spacing: 0) {
            AppLogo(size: 72)
            Text(verbatim: session.displayName)
                .font(.title2.weight(.semibold))
                .lineLimit(2)
                .truncationMode(.middle)
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
                .padding(.top, 12)
                .padding(.bottom, 20)

            passwordField(form: form)
            unlockRow(form: form)
                .padding(.top, 12)
            message(form: form)
            if form.canQuickUnlock, !form.hardwareKey.isOn {
                quickUnlockButton(form: form)
                    .padding(.bottom, 14)
            }
            others(form: form)
        }
        #if os(macOS)
        .frame(width: 320)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        #else
        .frame(maxWidth: 420)
        .padding(.horizontal, 20)
        .padding(.top, 24)
        .padding(.bottom, 20)
        .frame(maxWidth: .infinity)
        #endif
        // The field with the text is another view than the one with the dots.
        .onChange(of: showPassword) { passwordFocused = true }
        .onChange(of: form.isBusy) { _, busy in
            if busy { showPassword = false } else if form.failure != nil { Task { await focusPassword() } }
        }
        .task {
            guard !form.canQuickUnlock else { return }
            await focusPassword()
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

    private func passwordField(form: UnlockModel) -> some View {
        @Bindable var form = form
        return HStack(spacing: 6) {
            PasswordInput(title: L("Password"), text: $form.password, isShown: showPassword)
                .textFieldStyle(.plain)
                .focused($passwordFocused)
                .onSubmit(unlock)
                .submitLabel(.go)
                .accessibilityLabel(Text(L("Password")))
            RevealButton(isShown: $showPassword)
                .foregroundStyle(.secondary)
        }
        .disabled(form.isBusy)
        #if os(macOS)
        .padding(.leading, 10)
        .padding(.trailing, 8)
        .frame(height: 32)
        .background(Color(nsColor: .textBackgroundColor), in: .rect(cornerRadius: 8))
        .overlay {
            RoundedRectangle(cornerRadius: 8)
                .strokeBorder(
                    passwordFocused ? AnyShapeStyle(.tint) : AnyShapeStyle(.separator),
                    lineWidth: passwordFocused ? 2 : 1)
        }
        #else
        .padding(.leading, 16)
        .padding(.trailing, 4)
        .frame(minHeight: 52)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: .rect(cornerRadius: 16))
        #endif
    }

    /// A window that has just opened gives the focus away once more. On the iPhone a field that is
    /// still coming in, or was off until now, does not take it at all.
    private func focusPassword() async {
        #if os(iOS)
            let pauses = [50, 250, 400, 600]
        #else
            let pauses = [0, 150]
        #endif
        for pause in pauses {
            try? await Task.sleep(for: .milliseconds(pause))
            // Once it has the focus, where that goes next is up to the user.
            guard !Task.isCancelled, !session.unlockForm.isBusy, !isPickingKeyFile, !passwordFocused else { return }
            passwordFocused = true
        }
    }

    /// The wide button; while the key is derived, what happens and Cancel in the same room.
    private func unlockRow(form: UnlockModel) -> some View {
        Group {
            if form.isBusy {
                HStack(spacing: 10) {
                    // One element for VoiceOver: the text says what the spinner shows.
                    if form.isWaitingForKey {
                        Image(systemName: "key.radiowaves.forward")
                            .foregroundStyle(.blue)
                            .accessibilityHidden(true)
                        Text(L("Touch your key if it blinks."))
                            .accessibilityAddTraits(.updatesFrequently)
                    } else {
                        ProgressView()
                            .controlSize(.small)
                            .accessibilityHidden(true)
                        Text(L("Unlocking…"))
                    }
                    Spacer()
                    Button(L("Cancel")) { session.cancelUnlock() }
                        .keyboardShortcut(.cancelAction)
                }
                .foregroundStyle(.secondary)
            } else {
                Button(action: unlock) {
                    Text(L("Unlock"))
                        .fontWeight(.semibold)
                        .frame(maxWidth: .infinity)
                        #if os(iOS)
                            .foregroundStyle(Color.onBrand)
                            .frame(minHeight: 36)
                        #endif
                }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
            }
        }
        #if os(macOS)
        .frame(height: 32)
        #else
        .frame(minHeight: 50)
        #endif
    }

    /// Two lines are kept free, so that nothing moves when an error comes.
    private func message(form: UnlockModel) -> some View {
        ZStack(alignment: .top) {
            Text(verbatim: " \n ").hidden().accessibilityHidden(true)
            if let message = form.errorMessage {
                Label {
                    Text(verbatim: message)
                        .fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .accessibilityLabel(Text(L("Error")))
                }
                .foregroundStyle(.red)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement(children: .combine)
            }
        }
        .font(.callout)
        .padding(.top, 10)
        .padding(.bottom, 6)
    }

    private func quickUnlockButton(form: UnlockModel) -> some View {
        Button {
            if let onQuickUnlock {
                onQuickUnlock()
            } else {
                Task { await session.quickUnlock() }
            }
        } label: {
            Label(BiometricLabel.unlock, systemImage: BiometricLabel.icon)
                .frame(maxWidth: .infinity)
                #if os(iOS)
                    .frame(minHeight: 36)
                #endif
        }
        .buttonStyle(.bordered)
        .controlSize(.large)
        .disabled(form.isBusy)
        .help(Text(BiometricLabel.unlock))
    }

    /// Key file and hardware key: most databases need neither.
    private func others(form: UnlockModel) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            keyFileRow(form: form)
            #if os(macOS)
                Divider()
                HardwareKeyControl(choice: form.hardwareKey, isLocked: form.isBusy)
                if form.hardwareKey.isOn {
                    Text(L("Touch ID is not used with a hardware key: the key is asked at every unlock."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            #endif
        }
        #if os(macOS)
        .padding(12)
        .background(.quaternary.opacity(0.35), in: .rect(cornerRadius: 10))
        #else
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(Color(uiColor: .secondarySystemGroupedBackground), in: .rect(cornerRadius: 16))
        #endif
    }

    @ViewBuilder
    private func keyFileRow(form: UnlockModel) -> some View {
        @Bindable var form = form
        HStack(spacing: 8) {
            Label {
                Text(L("Key File"))
            } icon: {
                Image(systemName: "key").foregroundStyle(.secondary)
            }
            .accessibilityHidden(true)
            Spacer(minLength: 8)
            if let url = form.keyFileURL {
                Text(verbatim: url.lastPathComponent)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .accessibilityLabel(Text(L("Key file: \(url.lastPathComponent)")))
                Button {
                    form.keyFileURL = nil
                } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                }
                .buttonStyle(.borderless)
                .disabled(form.isBusy)
                .accessibilityLabel(Text(L("Remove key file")))
                .help(Text(L("Remove key file")))
            } else {
                Button(L("Choose…")) { isPickingKeyFile = true }
                    .disabled(form.isBusy)
                    .accessibilityLabel(Text(L("Choose Key File…")))
                    .accessibilityHint(Text(L("Optional. Picks a key file to unlock with.")))
            }
        }
        #if os(iOS)
        .frame(minHeight: 34)
        #endif
        if form.keyFileURL != nil {
            Toggle(L("Remember this key file"), isOn: $form.rememberKeyFile)
                .disabled(form.isBusy)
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
