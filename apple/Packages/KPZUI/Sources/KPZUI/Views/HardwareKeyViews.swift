// The "Use a hardware key" control shared by the unlock, new-database and change-key forms
// (M7, D27). Off by default; turning it on lists the attached YubiKeys and the slot.

import SwiftUI

/// A toggle; when on, the attached keys (a picker when there are several) and the slot.
struct HardwareKeyControl: View {
    @Bindable var choice: HardwareKeyChoice
    /// Disables the controls (an unlock is running).
    var isLocked = false

    var body: some View {
        Toggle(L("Use a hardware key"), isOn: $choice.isOn)
            .disabled(isLocked)
            .accessibilityLabel(Text(L("Use a hardware key")))
            .accessibilityHint(Text(L("Adds a YubiKey challenge-response slot to the password and key file.")))
        if choice.isOn {
            HardwareKeyPicker(choice: choice, isLocked: isLocked)
        }
    }
}

/// The key list and the slot, without the toggle.
struct HardwareKeyPicker: View {
    @Bindable var choice: HardwareKeyChoice
    var isLocked = false

    var body: some View {
        Group {
            if choice.keys.isEmpty {
                Label {
                    Text(L("No YubiKey found. Plug it in."))
                } icon: {
                    Image(systemName: "exclamationmark.circle").accessibilityHidden(true)
                }
                .foregroundStyle(.secondary)
                .font(.callout)
            } else if choice.keys.count == 1, let key = choice.keys.first {
                Label {
                    Text(verbatim: key.name)
                } icon: {
                    Image(systemName: "key.horizontal").accessibilityHidden(true)
                }
                .accessibilityLabel(Text(L("Hardware key: \(key.name)")))
            } else {
                Picker(
                    selection: Binding(
                        get: { choice.effectiveKeyID ?? 0 }, set: { choice.selectedKeyID = $0 })
                ) {
                    ForEach(choice.keys) { key in
                        Text(verbatim: key.serial.map { "\(key.name) (\($0))" } ?? key.name)
                            .tag(key.id)
                    }
                } label: {
                    Text(L("Hardware key"))
                }
                .accessibilityLabel(Text(L("Hardware key")))
            }
            Picker(selection: $choice.slot) {
                Text(L("Slot 1")).tag(1)
                Text(L("Slot 2")).tag(2)
            } label: {
                Text(L("Slot"))
            }
            .pickerStyle(.segmented)
            .accessibilityLabel(Text(L("Hardware key slot")))
            .accessibilityHint(Text(L("The slot that holds the challenge-response secret. KeePassXC setups use slot 2.")))
        }
        .disabled(isLocked)
    }
}

/// "Touch your key if it blinks." with a Cancel, for the sheets.
struct TouchPrompt: View {
    let cancel: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "key.radiowaves.forward")
                .foregroundStyle(.blue)
                .accessibilityHidden(true)
            Text(L("Touch your key if it blinks."))
            Spacer()
            Button(L("Cancel"), action: cancel)
                .accessibilityLabel(Text(L("Cancel waiting for the hardware key")))
        }
        .padding(.horizontal)
        .accessibilityElement(children: .contain)
    }
}
