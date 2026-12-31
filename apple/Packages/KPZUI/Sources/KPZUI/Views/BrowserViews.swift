// Browser support views (M8, D16): the question sheet (pairing, consent per request) and the
// Browser tab of the settings. Nothing is allowed by default: the safe button is the default
// one, closing the sheet refuses, and the longest answer lasts until the database locks (D44).

#if os(macOS)
    import AppKit
    import KPZCore
    import KPZPlatform
    import LocalAuthentication
    import SwiftUI

    /// A pairing or consent question from a browser extension.
    struct BrowserPromptSheet: View {
        let bridge: BrowserBridge
        let prompt: BrowserPrompt
        @State private var name = "Browser"

        var body: some View {
            VStack(alignment: .leading, spacing: 14) {
                VStack(alignment: .leading, spacing: 2) {
                    Label(
                        LocalizedStringResource("Asked by \(prompt.process)", bundle: packageBundle),
                        systemImage: "app.dashed"
                    )
                    if let detail = prompt.processDetail {
                        Text(detail).font(.caption)
                    }
                }
                .font(.callout)
                .foregroundStyle(.secondary)
                switch prompt.kind {
                case .pairing(let fingerprint):
                    pairing(fingerprint)
                case .consent(let kind, let site, let association):
                    consent(kind, site: site, association: association)
                case .passkey(let request):
                    BrowserPasskeyPicker(bridge: bridge, prompt: prompt, request: request)
                        .id(prompt.id)
                }
            }
            .padding(20)
            .frame(width: 420)
            .interactiveDismissDisabled(false)
        }

        private func pairing(_ fingerprint: String) -> some View {
            VStack(alignment: .leading, spacing: 14) {
                Label(L("A browser wants to pair"), systemImage: "link")
                    .font(.headline)
                Text(L("Pair only an extension you just connected. You choose which logins it can use and approve each passkey request."))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                LabeledContent(L("Key fingerprint")) {
                    Text(verbatim: fingerprint)
                        .font(.system(.callout, design: .monospaced))
                        .textSelection(.enabled)
                }
                TextField(L("Name for this browser"), text: $name)
                HStack {
                    Spacer()
                    Button(L("Refuse")) { bridge.answer(prompt, allow: false) }
                        .keyboardShortcut(.cancelAction)
                    Button(L("Pair")) {
                        bridge.answer(prompt, allow: true, name: name.trimmingCharacters(in: .whitespaces))
                    }
                    .disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }

        private func consent(_ kind: BrowserRequestKind, site: String, association: String) -> some View {
            VStack(alignment: .leading, spacing: 14) {
                Label(Self.title(kind), systemImage: "globe")
                    .font(.headline)
                Text(verbatim: site)
                    .font(.system(.body, design: .monospaced))
                    .textSelection(.enabled)
                Text(Self.detail(kind, association: association))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Spacer()
                    Button(L("Deny")) { bridge.answer(prompt, allow: false) }
                        .keyboardShortcut(.defaultAction)
                    if kind != .save {
                        Button(L("Allow Until Locked")) {
                            bridge.answer(prompt, allow: true, untilLocked: true)
                        }
                        .help(Text(L("Stop asking for this site and browser until the database locks")))
                    }
                    Button(L("Allow Once")) { bridge.answer(prompt, allow: true) }
                }
            }
        }

        static func title(_ kind: BrowserRequestKind) -> LocalizedStringResource {
            switch kind {
            case .fill: L("Fill logins in the browser?")
            case .save: L("Save a login from the browser?")
            case .totp: L("Give a one-time code to the browser?")
            }
        }

        static func detail(_ kind: BrowserRequestKind, association: String) -> LocalizedStringResource {
            switch kind {
            case .fill:
                LocalizedStringResource(
                    "The browser “\(association)” asks for the logins that match this site.",
                    bundle: packageBundle)
            case .save:
                LocalizedStringResource(
                    "The browser “\(association)” wants to add or change a login for this site.",
                    bundle: packageBundle)
            case .totp:
                LocalizedStringResource(
                    "The browser “\(association)” asks for the current code of an entry.",
                    bundle: packageBundle)
            }
        }
    }

    /// Ask once for this registration or sign-in, with a fresh device-owner check.
    private struct BrowserPasskeyPicker: View {
        let bridge: BrowserBridge
        let prompt: BrowserPrompt
        let request: BrowserPasskeyRequest
        @State private var selection = -1
        @State private var context: (id: UUID, check: LAContext)?
        @State private var failed = false

        private var creating: Bool { request.createFor != nil }

        private var account: Int {
            if request.accounts.count == 1 { return 0 }
            if creating && selection < 0 { return Int(request.suggestedIndex ?? 0) }
            return selection
        }

        var body: some View {
            VStack(alignment: .leading, spacing: 14) {
                Label(creating ? L("Create a Passkey") : L("Sign In with a Passkey"),
                    systemImage: "person.badge.key")
                    .font(.headline)
                Text(verbatim: request.origin)
                    .font(.system(.body, design: .monospaced))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                LabeledContent(L("Passkey for")) {
                    Text(verbatim: request.rpId).fixedSize(horizontal: false, vertical: true)
                }
                LabeledContent(L("Paired browser")) {
                    Text(verbatim: request.association)
                }
                if let name = request.createFor {
                    LabeledContent(L("Account")) {
                        Text(verbatim: name).fixedSize(horizontal: false, vertical: true)
                    }
                    if request.accounts.count > 1 {
                        Picker(L("Save to"), selection: Binding(get: { account }, set: { selection = $0 })) {
                            ForEach(request.accounts.indices, id: \.self) { i in
                                Text(verbatim: request.accounts[i]).tag(i)
                            }
                        }
                        .disabled(context != nil)
                        if account > 0 {
                            Text(L("Your password stays in this entry."))
                                .foregroundStyle(.secondary)
                        }
                    } else {
                        Text(L("VaultBadger will save a new entry in “Browser Passwords”."))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } else if request.accounts.count == 1, let name = request.accounts.first {
                    LabeledContent(L("Account")) {
                        Text(verbatim: name).fixedSize(horizontal: false, vertical: true)
                    }
                } else {
                    Picker(L("Account"), selection: $selection) {
                        Text(L("Choose an account…")).tag(-1)
                        ForEach(request.accounts.indices, id: \.self) { i in
                            Text(verbatim: request.accounts[i]).tag(i)
                        }
                    }
                    .disabled(context != nil)
                }
                if failed {
                    Text(L("Your Mac couldn’t verify you. Try again or deny the request."))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                } else if request.verification != .discouraged {
                    Text(L("Your Mac will ask you to verify your identity."))
                        .foregroundStyle(.secondary)
                }
                HStack {
                    if context != nil { ProgressView().controlSize(.small) }
                    Spacer()
                    Button(L("Deny")) {
                        cancel()
                        bridge.answer(prompt, allow: false)
                    }
                    .keyboardShortcut(.defaultAction)
                    Button(creating ? L("Create Passkey") : L("Sign In")) { approve() }
                        .disabled(context != nil || !request.accounts.indices.contains(account))
                }
            }
            .onDisappear { cancel() }
        }

        private func cancel() {
            context?.check.invalidate()
            context = nil
        }

        private func approve() {
            let selected = account
            guard context == nil, request.accounts.indices.contains(selected) else { return }
            let check = LAContext()
            if request.verification == .discouraged
                || (request.verification == .preferred
                    && !check.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil))
            {
                bridge.approvePasskey(prompt, account: selected, verified: false)
                return
            }
            let id = UUID()
            context = (id, check)
            failed = false
            let reason = creating
                ? String(localized: "Create a passkey for \(request.rpId)", bundle: .module)
                : String(localized: "Use your saved passkey to sign in to \(request.rpId)", bundle: .module)
            check.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { success, _ in
                Task { @MainActor in
                    guard context?.id == id else { return }
                    cancel()
                    if success {
                        bridge.approvePasskey(prompt, account: selected, verified: true)
                    } else {
                        failed = true
                    }
                }
            }
        }
    }

    /// The Browser & Passkeys tab of the Settings window.
    struct BrowserSettings: View {
        @Bindable var settings: AppSettings
        let bridge: BrowserBridge

        var body: some View {
            Form {
                Section(L("Passkeys on this Mac")) {
                    Text(L("Choose Add passkey in the website’s security settings. Select VaultBadger in AutoFill or use the paired browser extension below. No phone needed."))
                        .fixedSize(horizontal: false, vertical: true)
                    AutoFillSettingsButton()
                }
                Section {
                    Toggle(L("Allow browser extensions (KeePassXC-Browser)"), isOn: $settings.browserSupportEnabled)
                        .accessibilityHint(Text(L("A paired extension can request logins and codes, create passkeys and use them to sign in. You approve each passkey request on this Mac.")))
                    Text(L("A paired extension can request logins and codes, create passkeys and use them to sign in. You approve each passkey request on this Mac."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)  // the toggle's hint
                    statusLine
                    Text(L("In KeePassXC-Browser settings, choose General → Enable passkeys."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
                Section(L("Paired browsers")) {
                    if let name = bridge.targetName {
                        Text(LocalizedStringResource("In “\(name)”", bundle: packageBundle))
                            .font(.callout)
                            .foregroundStyle(.secondary)
                        if bridge.associations.isEmpty {
                            Text(L("No browser is paired with this database."))
                                .foregroundStyle(.secondary)
                        }
                        ForEach(bridge.associations, id: \.self) { name in
                            HStack {
                                Text(verbatim: name)
                                Spacer()
                                Button(L("Revoke"), role: .destructive) { bridge.revoke(name) }
                                    .accessibilityLabel(Text(LocalizedStringResource("Revoke \(name)", bundle: packageBundle)))
                            }
                        }
                    } else {
                        Text(L("Unlock a database to see its paired browsers."))
                            .foregroundStyle(.secondary)
                    }
                }
                Section(L("Connect a browser")) {
                    Text(L("The browser finds VaultBadger through a small file in its own folder. Choose the folder once; VaultBadger then writes the file. This replaces the same file written by KeePassXC, so use one of the two apps per browser."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    ForEach(NativeMessagingBrowser.allCases) { browser in
                        HStack {
                            Text(verbatim: browser.title)
                            if bridge.installedBrowsers.contains(browser) {
                                Image(systemName: "checkmark.circle.fill")
                                    .foregroundStyle(.green)
                                    .accessibilityLabel(Text(L("Installed")))
                            }
                            Spacer()
                            Button(L("Install…")) { choose(browser) }
                        }
                    }
                    installLine
                }
            }
            .formStyle(.grouped)
            .onAppear { bridge.refreshAssociations() }
            .onChange(of: bridge.prompts) { bridge.refreshAssociations() }
            .onChange(of: bridge.targetSession()?.id) { bridge.refreshAssociations() }
        }

        @ViewBuilder
        private var statusLine: some View {
            switch bridge.status {
            case .off: EmptyView()
            case .listening:
                Label(L("Listening for browsers"), systemImage: "checkmark.circle")
                    .foregroundStyle(.secondary)
            case .unavailable(let why):
                Label(Self.reason(why), systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.orange)
            }
        }

        static func reason(_ why: BrowserBridge.Unavailable) -> LocalizedStringResource {
            switch why {
            case .noSharedContainer:
                L("Browser support needs a build signed with a developer team (it uses the app group).")
            case .pathTooLong:
                L("The folder name is too long for the local socket this needs.")
            case .listenFailed:
                L("The local socket could not be created.")
            }
        }

        @ViewBuilder
        private var installLine: some View {
            switch bridge.installMessage {
            case .installed(let browser):
                Text(LocalizedStringResource("Installed for \(browser.title). Restart the browser.", bundle: packageBundle))
                    .foregroundStyle(.secondary)
            case .failed(let browser, let error):
                Text(Self.failure(error, browser: browser))
                    .foregroundStyle(.orange)
            case nil: EmptyView()
            }
        }

        static func failure(_ error: NativeMessagingError, browser: NativeMessagingBrowser) -> LocalizedStringResource {
            switch error {
            case .wrongFolder:
                LocalizedStringResource(
                    "That is not the folder \(browser.title) reads. Choose its NativeMessagingHosts folder or the folder that contains it.",
                    bundle: packageBundle)
            case .noProxy: L("The helper program is missing from the app.")
            case .writeFailed: L("The file could not be written to that folder.")
            }
        }

        /// The open panel, pointed at the browser's folder (in the user's real Library: a
        /// sandboxed app does not see it without this choice).
        private func choose(_ browser: NativeMessagingBrowser) {
            let panel = NSOpenPanel()
            panel.canChooseDirectories = true
            panel.canChooseFiles = false
            panel.canCreateDirectories = true
            panel.allowsMultipleSelection = false
            panel.showsHiddenFiles = false
            panel.directoryURL = NativeMessagingInstaller.panelStart(for: browser)
            panel.message = String(
                localized: "Choose the NativeMessagingHosts folder of \(browser.title), or the folder that contains it.",
                bundle: .module)
            panel.prompt = String(localized: "Choose", bundle: .module)
            guard panel.runModal() == .OK, let url = panel.url else { return }
            bridge.install(browser, into: url)
        }
    }
#endif
