// Browser support views (M8, D16): the question sheet (pairing, consent per request) and the
// Browser tab of the settings. Nothing is allowed by default: the safe button is the default
// one, closing the sheet refuses, and the longest answer lasts until the database locks (D44).

#if os(macOS)
    import AppKit
    import KPZPlatform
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
                Text(L("Pair only a browser extension you started just now. A paired browser can ask for logins; you still decide which it gets."))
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

    /// The Browser tab of the Settings window.
    struct BrowserSettings: View {
        @Bindable var settings: AppSettings
        let bridge: BrowserBridge

        var body: some View {
            Form {
                Section {
                    Toggle(L("Allow browser extensions (KeePassXC-Browser)"), isOn: $settings.browserSupportEnabled)
                        .accessibilityHint(Text(L("Lets the KeePassXC-Browser extension ask the unlocked database for logins through a small helper program. Nothing leaves your Mac, and you decide what it gets.")))
                    Text(L("Lets the KeePassXC-Browser extension ask the unlocked database for logins through a small helper program. Nothing leaves your Mac, and you decide what it gets."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)  // the toggle's hint
                    statusLine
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
                    Text(L("The browser finds KeePassZero through a small file in its own folder. Choose the folder once; KeePassZero then writes the file. This replaces the same file written by KeePassXC, so use one of the two apps per browser."))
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
                    if !NativeMessagingManifest.extensionIDsVerified {
                        Label(
                            L("The extension identifiers in the file are not verified yet. If the browser says the helper is forbidden, they are wrong."),
                            systemImage: "exclamationmark.triangle"
                        )
                        .font(.callout)
                        .foregroundStyle(.orange)
                    }
                    installLine
                }
            }
            .formStyle(.grouped)
            .onAppear { bridge.refreshAssociations() }
            .onChange(of: bridge.prompts) { bridge.refreshAssociations() }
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
