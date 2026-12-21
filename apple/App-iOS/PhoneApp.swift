import KPZPlatform
import KPZUI
import SwiftUI
import UniformTypeIdentifiers

@main
struct PhoneApp: App {
    var body: some Scene {
        WindowGroup { PhoneRoot() }
    }
}

struct PhoneRoot: View {
    @Environment(\.scenePhase) private var phase
    @Environment(\.colorScheme) private var scheme
    @State private var phone = PhoneModel()
    @State private var picking = false
    @State private var settings = false
    @State private var activity = ContinuousClock.now
    @State private var pendingQuickUnlock = false

    var body: some View {
        NavigationStack {
            if let session = phone.current {
                Group {
                    if let library = session.library, session.state == .unlocked {
                        PhoneLibrary(library: library, session: session, activity: $activity,
                                     remembered: phone.app.recents.contains(id: session.id))
                    } else {
                        ScrollView {
                            UnlockView(session: session)
                        }
                        .defaultScrollAnchor(.center, for: .alignment)
                    }
                }
                .navigationTitle(session.displayName)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button("Databases", systemImage: "chevron.backward") {
                            pendingQuickUnlock = false
                            phone.close()
                        }
                    }
                }
                .id(session.id)
            } else {
                home
            }
        }
        // Remove a pushed detail and any sheets when their library locks.
        .id(phone.current?.library.map(ObjectIdentifier.init))
        .tint(scheme == .dark ? .teal : Color(red: 0.02, green: 0.40, blue: 0.46))
        .sheet(isPresented: $settings) { PhoneSettings(phone: phone).privacyShield() }
        .fileImporter(isPresented: $picking, allowedContentTypes: [UTType(filenameExtension: "kdbx") ?? .data]) {
            switch $0 {
            case .success(let url): open(url)
            case .failure(let error):
                if (error as? CocoaError)?.code != .userCancelled { phone.badFile = true }
            }
        }
        .onOpenURL { open($0) }
        .alert("Cannot open database", isPresented: $phone.badFile) {
            Button("OK") {}
        } message: { Text("Choose a .kdbx file in Files and make sure it is available on this iPhone.") }
        .onChange(of: phase) { _, phase in
            if phase == .background {
                pendingQuickUnlock = true
                phone.lock()
            } else if phase == .active {
                offerIfReady()
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.protectedDataWillBecomeUnavailableNotification)) { _ in
            phone.lock()
        }
        .privacyShield()
        // The root stays mounted while a detail is pushed or a sheet is open.
        .task(id: phone.current?.library.map(ObjectIdentifier.init)) {
            guard let session = phone.current, let library = session.library else { return }
            activity = .now
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(5)) } catch { return }
                guard session.library === library else { return }
                if activity.duration(to: .now) >= .seconds(300) {
                    session.lock()
                    return
                }
            }
        }
    }

    private func open(_ url: URL) {
        settings = false
        phone.open(url)
        requestOffer()
    }

    private func requestOffer() {
        pendingQuickUnlock = true
        offerIfReady()
    }

    // Consume this request before prompting. Face ID itself can make the scene
    // inactive and active again, including when the user cancels.
    private func offerIfReady() {
        guard pendingQuickUnlock, phase == .active else { return }
        pendingQuickUnlock = false
        guard let session = phone.current, session.state == .locked else { return }
        session.refreshQuickUnlockButton()
        if session.unlockForm.canQuickUnlock {
            Task { @MainActor in
                guard phase == .active, phone.current === session else { return }
                await session.quickUnlock()
            }
        }
    }

    private var home: some View {
        List {
            Section {
                Button { picking = true } label: {
                    HStack(spacing: 16) {
                        Image(systemName: "folder.badge.plus")
                            .font(.title2).foregroundStyle(.white)
                            .frame(width: 48, height: 48)
                            .background(.teal.gradient, in: .rect(cornerRadius: 14))
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Open Database").font(.headline)
                            Text("Choose a KeePass file in Files").font(.subheadline).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Image(systemName: "chevron.right").foregroundStyle(.tertiary)
                    }
                    .padding(.vertical, 8)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            } footer: {
                Text("Choose On My iPhone, iCloud Drive or a provider such as OneDrive. Databases open read-only.")
            }
            if !phone.app.recents.items.isEmpty {
                Section("Recent Databases") {
                    ForEach(phone.app.recents.items) { recent in
                        Button {
                            phone.open(recent)
                            requestOffer()
                        } label: {
                            Label(recent.displayName, systemImage: "lock.rectangle.stack")
                        }
                        .swipeActions {
                            Button("Forget", role: .destructive) { phone.forget(recent) }
                        }
                    }
                }
            }
            Section {
                Label("Password AutoFill", systemImage: "key.viewfinder").font(.headline)
                Text("Open a database here, then enable KeePassZero in Settings → General → AutoFill & Passwords.")
                    .foregroundStyle(.secondary)
            }
        }
        .navigationTitle("KeePassZero")
        .toolbar {
            Button("Settings", systemImage: "gearshape") { settings = true }
        }
    }
}

private struct PhoneSettings: View {
    let phone: PhoneModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        @Bindable var settings = phone.app.settings
        NavigationStack {
            Form {
                Section("Quick Unlock") {
                    Picker("Require password after", selection: $settings.quickUnlockDays) {
                        ForEach([1, 3, 7, 14, 30], id: \.self) { days in
                            Text(days == 1 ? "1 day" : "\(days) days").tag(days)
                        }
                    }
                    Text("To enable Face ID or Touch ID, unlock a database and open its options menu.")
                        .foregroundStyle(.secondary)
                }
                Section("AutoFill") {
                    Toggle("Suggest matching logins", isOn: $settings.identityStoreEnabled)
                    Text("When enabled, site names and usernames are shared with iOS for suggestions the next time you unlock. You can also choose KeePassZero manually.")
                        .foregroundStyle(.secondary)
                }
                Section("Privacy") {
                    Toggle("Remember databases", isOn: Binding(
                        get: { settings.recentListEnabled },
                        set: phone.setRemembered))
                    Text("Turning this off clears recent databases and Quick Unlock. AutoFill needs remembered databases.")
                        .foregroundStyle(.secondary)
                }
            }
            .navigationTitle("Settings")
            .toolbar { Button("Done") { dismiss() } }
        }
    }
}

extension View {
    func privacyShield() -> some View { modifier(PrivacyShield()) }
}

private struct PrivacyShield: ViewModifier {
    @Environment(\.scenePhase) private var phase

    func body(content: Content) -> some View {
        content.overlay {
            if phase != .active {
                ZStack {
                    Color(uiColor: .systemBackground).ignoresSafeArea()
                    Image(systemName: "lock.fill").font(.largeTitle).foregroundStyle(.secondary)
                }
                .accessibilityHidden(true)
            }
        }
    }
}
