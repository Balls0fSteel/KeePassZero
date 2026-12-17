// The Settings window (UX.md, Settings): General and Security for M4.

import KPZPlatform
import SwiftUI

/// Settings scene content.
public struct SettingsView: View {
    @Bindable var settings: AppSettings

    public init(settings: AppSettings) {
        self.settings = settings
    }

    public var body: some View {
        // TODO(wave1): TabView General / Security with every AppSettings value.
        Form {
            Toggle("Lock when the Mac sleeps", isOn: $settings.lockOnSleep)
        }
        .padding(20)
        .frame(width: 420)
    }
}
