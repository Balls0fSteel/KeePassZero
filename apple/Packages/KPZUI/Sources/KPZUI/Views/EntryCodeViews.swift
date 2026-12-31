// The one-time code and passkey sections of the entry editor, and the passkey in the detail.

import KPZCore
import SwiftUI

extension EnvironmentValues {
    /// Opens the app's QR scanner for a one-time code and hands over the link it reads. Nil
    /// where there is no camera to scan with.
    @Entry public var scanOneTimeCode: (@MainActor (@escaping @MainActor (String) -> Void) -> Void)?
}

/// Add, change or remove the entry's one-time code.
struct OneTimeCodeSection: View {
    @Bindable var model: EntryEditorModel
    @Environment(\.scanOneTimeCode) private var scan
    @State private var showKey = false
    @State private var showDetails = false
    #if os(macOS)
        @State private var readingQR = false
    #endif

    var body: some View {
        Section {
            if let code = model.draft.code {
                if code.isUnreadable {
                    Text(L("The entry has a one-time code that VaultBadger cannot show. It stays as it is until you replace or remove it."))
                        .fixedSize(horizontal: false, vertical: true)
                    Button(L("Replace…")) { model.addOneTimeCode() }
                        .buttonStyle(.borderless)
                } else {
                    fields(code)
                }
                scanButton
                Button(role: .destructive) {
                    showKey = false
                    model.draft.code = nil
                } label: {
                    Label(L("Remove One-Time Code"), systemImage: "minus.circle")
                }
                .buttonStyle(.borderless)
            } else {
                Button {
                    model.addOneTimeCode()
                } label: {
                    Label(L("Add One-Time Code"), systemImage: "plus")
                }
                .buttonStyle(.borderless)
                scanButton
            }
        } header: {
            Text(L("One-Time Code"))
        } footer: {
            if model.removesOneTimeCode {
                Text(L("The one-time code is removed when you save. If the site still asks for codes, turn them off there first."))
                    .foregroundStyle(.secondary)
            }
        }
    }

    @ViewBuilder private var scanButton: some View {
        #if os(macOS)
        Button {
            readingQR = true
        } label: {
            Label(L("Read QR Code…"), systemImage: "qrcode.viewfinder")
        }
        .buttonStyle(.borderless)
        .sheet(isPresented: $readingQR) {
            QRImageSheet(replacing: model.draft.code.map { !$0.isBlank } ?? false) { request in
                showKey = false
                model.enterOneTimeCode(request.uri)
                readingQR = false
            }
        }
        #else
        if let scan {
            Button {
                scan { model.enterOneTimeCode($0) }
            } label: {
                Label(L("Scan QR Code"), systemImage: "qrcode.viewfinder")
            }
            .buttonStyle(.borderless)
        }
        #endif
    }

    @ViewBuilder private func fields(_ code: OneTimeCodeDraft) -> some View {
        LabeledContent {
            HStack(spacing: 6) {
                Group {
                    if showKey {
                        TextField(text: key, prompt: Text(L("Key or otpauth:// link"))) { Text(L("Setup Key")) }
                    } else {
                        SecureField(text: key, prompt: Text(L("Key or otpauth:// link"))) { Text(L("Setup Key")) }
                    }
                }
                .labelsHidden()
                .font(.system(.body, design: .monospaced))
                .autocorrectionDisabled()
                Button {
                    showKey.toggle()
                } label: {
                    Image(systemName: showKey ? "eye.slash" : "eye")
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(Text(showKey ? L("Hide Setup Key") : L("Show Setup Key")))
                .help(Text(showKey ? L("Hide") : L("Show")))
            }
        } label: {
            Text(L("Setup Key"))
        }
        if let problem = code.problem {
            Text(Self.message(problem))
                .font(.caption)
                .foregroundStyle(.red)
        } else if code.isBlank {
            Text(L("Enter the key the site shows next to its QR code."))
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        if code.problem == nil, !code.isBlank {
            // To compare with the site or another device before saving.
            TimelineView(.periodic(from: .now, by: 1)) { context in
                if let now = code.code(at: context.date) {
                    LabeledContent {
                        HStack(spacing: 8) {
                            Text(OneTimeCodeRow.grouped(now.code))
                                .font(.system(.body, design: .monospaced))
                            Text(L("Changes in \(Int(now.remaining)) s"))
                                .font(.callout.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                    } label: {
                        Text(L("Current code"))
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(.updatesFrequently)
                }
            }
        }
        // Links and QR codes bring these along, and a typed key nearly always has the usual ones.
        DisclosureGroup(isExpanded: Binding(
            get: { showDetails || code.problem == .period },
            set: { showDetails = $0 }
        )) {
            Picker(selection: style) {
                ForEach(styles(code), id: \.self) { style in Text(Self.name(style)).tag(style) }
            } label: {
                Text(L("Code"))
            }
            Picker(selection: algorithm) {
                Text(verbatim: "SHA-1").tag(OneTimeCodeAlgorithm.sha1)
                Text(verbatim: "SHA-256").tag(OneTimeCodeAlgorithm.sha256)
                Text(verbatim: "SHA-512").tag(OneTimeCodeAlgorithm.sha512)
            } label: {
                Text(L("Algorithm"))
            }
            LabeledContent {
                HStack(spacing: 4) {
                    TextField(value: period, format: .number.grouping(.never)) { Text(L("Seconds per code")) }
                        .labelsHidden()
                        .multilineTextAlignment(.trailing)
                        .frame(maxWidth: 70)
                        #if os(iOS)
                        .keyboardType(.numberPad)
                        #endif
                    Text(L("s"))
                }
            } label: {
                Text(L("New code every"))
            }
        } label: {
            Text(L("Code Settings"))
        }
    }

    private var key: Binding<String> {
        Binding(get: { model.draft.code?.key ?? "" }, set: { model.enterOneTimeCode($0) })
    }
    private var style: Binding<OneTimeCodeDraft.Style> {
        Binding(get: { model.draft.code?.style ?? .digits(6) }, set: { model.draft.code?.style = $0 })
    }
    private var algorithm: Binding<OneTimeCodeAlgorithm> {
        Binding(get: { model.draft.code?.algorithm ?? .sha1 }, set: { model.draft.code?.algorithm = $0 })
    }
    private var period: Binding<Int> {
        Binding(get: { model.draft.code?.period ?? 30 }, set: { model.draft.code?.period = $0 })
    }

    /// The usual kinds, and the entry's own when it is another one.
    private func styles(_ code: OneTimeCodeDraft) -> [OneTimeCodeDraft.Style] {
        let usual: [OneTimeCodeDraft.Style] = [.digits(6), .digits(7), .digits(8), .steam(5)]
        return usual.contains(code.style) ? usual : usual + [code.style]
    }

    private static func name(_ style: OneTimeCodeDraft.Style) -> LocalizedStringResource {
        switch style {
        case .digits(let count): L("\(Int(count)) digits")
        case .steam(5): L("Steam Guard")
        case .steam(let count): L("Steam Guard, \(Int(count)) characters")
        }
    }

    private static func message(_ problem: OneTimeCodeDraft.Problem) -> LocalizedStringResource {
        switch problem {
        case .unreadable: L("This is not a setup key or an otpauth:// link.")
        case .unsupported: L("VaultBadger makes time-based codes, one per link. It does not support this one.")
        case .noKey: L("Enter a setup key, or remove the one-time code.")
        case .period: L("Codes last 1 to 3600 seconds.")
        }
    }
}

/// The entry's passkey in the editor: what it is for, and removing it. Its key is made by the
/// AutoFill extension and never typed or changed.
struct PasskeySection: View {
    @Bindable var model: EntryEditorModel

    var body: some View {
        if model.hadPasskey {
            Section {
                if let passkey = model.draft.passkey {
                    Label(passkey.text, systemImage: "person.badge.key")
                    Button(role: .destructive) {
                        model.draft.passkey = nil
                    } label: {
                        Label(L("Remove Passkey"), systemImage: "minus.circle")
                    }
                    .buttonStyle(.borderless)
                } else {
                    Text(L("The passkey is removed when you save. Make sure that you can sign in another way, and remove it in your account on the site too."))
                        .fixedSize(horizontal: false, vertical: true)
                    Button(L("Keep Passkey")) { model.keepPasskey() }
                        .buttonStyle(.borderless)
                }
            } header: {
                Text(L("Passkey"))
            }
        }
    }
}

/// The entry's passkey in the detail.
struct PasskeyRow: View {
    let passkey: PasskeySummary
    #if os(macOS)
        @State private var showGuide = false
    #endif

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            VStack(alignment: .leading, spacing: 4) {
                RowCaption(L("Passkey"))
                Label(passkey.text, systemImage: "person.badge.key")
            }
            .accessibilityElement(children: .combine)
            #if os(macOS)
                Button(L("How to Sign In…")) { showGuide = true }
                    .buttonStyle(.link)
                    .popover(isPresented: $showGuide) {
                        PasskeySignInGuide().padding(20).frame(width: 380)
                    }
            #endif
        }
        .padding(.vertical, 10)
    }
}
