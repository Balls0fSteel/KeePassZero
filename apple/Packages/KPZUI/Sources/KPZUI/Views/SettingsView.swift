// The Settings window (UX.md, Settings): General and Security for M4.

import KPZPlatform
import SwiftUI

/// Settings scene content.
public struct SettingsView: View {
    @Bindable var settings: AppSettings
    #if os(macOS)
        let browser: BrowserBridge?
    #endif
    let support: SupportModel?

    public init(settings: AppSettings, support: SupportModel? = nil) {
        self.settings = settings
        self.support = support
        #if os(macOS)
            self.browser = nil
        #endif
    }

    #if os(macOS)
        /// With the Browser tab (M8): `browser` is the app's browser support.
        public init(settings: AppSettings, browser: BrowserBridge, support: SupportModel? = nil) {
            self.settings = settings
            self.support = support
            self.browser = browser
        }
    #endif

    public var body: some View {
        TabView {
            Tab(L("General"), systemImage: "gearshape") {
                Form {
                    Toggle(L("Remember recently opened databases"), isOn: $settings.recentListEnabled)
                        .accessibilityHint(Text(L("Shown on the welcome screen and offered by AutoFill; open tabs come back at launch. Turning this off clears the list.")))
                    Text(L("Shown on the welcome screen and offered by AutoFill; open tabs come back at launch. Turning this off clears the list."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .accessibilityHidden(true)  // the toggle's hint
                    Section(L("Saving")) {
                        BackupRecoveryButton()
                        Toggle(L("Save changes automatically"), isOn: $settings.autoSave)
                        Picker(L("Backups to keep"), selection: $settings.backupCount) {
                            Text(L("None")).tag(0)
                            ForEach([3, 5, 10, 20, 50], id: \.self) { count in
                                Text(verbatim: "\(count)").tag(count)
                            }
                        }
                        Text(L("Each save first keeps the previous version of the file, encrypted as it is, in the app's own folder."))
                            .font(.callout)
                            .foregroundStyle(.secondary)
                    }
                    Section(L("AutoFill")) {
                        Toggle(L("Show logins in AutoFill suggestions before unlocking"), isOn: $settings.identityStoreEnabled)
                            .accessibilityHint(Text(L("Shares website names, user names and which passkeys you have with macOS, so it can suggest them before you unlock. Passwords, one-time codes and passkey keys are never shared. Turning this off removes them.")))
                        Text(L("Shares website names, user names and which passkeys you have with macOS, so it can suggest them before you unlock. Passwords, one-time codes and passkey keys are never shared. Turning this off removes them."))
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .accessibilityHidden(true)  // the toggle's hint
                    }
                }
                .formStyle(.grouped)
            }
            Tab(L("Security"), systemImage: "lock.shield") {
                SecuritySettings(settings: settings)
            }
            #if os(macOS)
                if let browser {
                    Tab(L("Browser"), systemImage: "globe") {
                        BrowserSettings(settings: settings, bridge: browser)
                    }
                }
            #endif
            if let support, support.isAvailable {
                Tab(L("Support"), systemImage: "heart") {
                    SupportSettings(model: support)
                }
            }
        }
        .frame(width: 480, height: 580)
    }
}

struct SecuritySettings: View {
    @Bindable var settings: AppSettings

    var body: some View {
        Form {
            Section(L("Locking")) {
                IdleLockPicker(settings: settings)
                Toggle(L("Lock when the Mac sleeps"), isOn: $settings.lockOnSleep)
                Toggle(L("Lock when the screen locks"), isOn: $settings.lockOnScreenLock)
                Toggle(L("Lock when another user logs in"), isOn: $settings.lockOnUserSwitch)
            }
            Section(L("Clipboard")) {
                ClipboardPicker(settings: settings)
            }
            Section(L("Quick Unlock")) {
                Picker(L("Require the password again after"), selection: $settings.quickUnlockDays) {
                    ForEach(options([1, 3, 7, 14, 30], including: settings.quickUnlockDays), id: \.self) { days in
                        Text(LocalizedStringResource("\(days) days", bundle: packageBundle))
                    }
                }
            }
            Section(L("Privacy")) {
                Toggle(isOn: $settings.searchProtected) {
                    Text(L("Search protected fields"))
                    Text(L("Includes passwords and other protected values when searching."))
                }
                Toggle(L("Hide windows from screenshots and screen sharing"), isOn: $settings.blockScreenCapture)
            }
        }
        .formStyle(.grouped)
    }
}

/// The fixed choices, plus the stored value if it is not among them.
private func options(_ base: [Int], including current: Int) -> [Int] {
    base.contains(current) ? base : (base + [current]).sorted()
}

/// "Lock after inactivity", for the Mac's and the iPhone's settings.
public struct IdleLockPicker: View {
    @Bindable var settings: AppSettings

    public init(settings: AppSettings) { self.settings = settings }

    public var body: some View {
        Picker(L("Lock after inactivity"), selection: $settings.idleLockMinutes) {
            ForEach(options([0, 1, 2, 5, 10, 15, 30, 60], including: settings.idleLockMinutes), id: \.self) { minutes in
                if minutes == 0 {
                    Text(L("Never"))
                } else {
                    Text(LocalizedStringResource("\(minutes) min", bundle: packageBundle))
                }
            }
        }
    }
}

/// "Clear copied passwords after", for the Mac's and the iPhone's settings.
public struct ClipboardPicker: View {
    @Bindable var settings: AppSettings

    public init(settings: AppSettings) { self.settings = settings }

    public var body: some View {
        Picker(L("Clear copied passwords after"), selection: $settings.clipboardSeconds) {
            ForEach(options([0, 10, 20, 30, 60, 90, 120], including: settings.clipboardSeconds), id: \.self) { seconds in
                if seconds == 0 {
                    Text(L("Never"))
                } else {
                    Text(LocalizedStringResource("\(seconds) s", bundle: packageBundle))
                }
            }
        }
    }
}
