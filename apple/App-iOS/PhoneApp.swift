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
    @State private var phone: PhoneModel
    @State private var browsing = false
    @State private var recovering = false
    @State private var picking = false
    @State private var scanning = false
    @State private var settings = false
    @State private var creating = false
    @State private var activity = ContinuousClock.now
    @State private var pendingQuickUnlock = false

    init(phone: PhoneModel? = nil) { _phone = State(wrappedValue: phone ?? PhoneModel()) }

    var body: some View {
        NavigationStack {
            if phone.securing || phone.blocked {
                VStack(spacing: 18) {
                    Image(systemName: "lock.fill").font(.largeTitle)
                    if phone.securing {
                        ProgressView("Securing changes…")
                    } else {
                        Text("Changes need attention").font(.headline)
                        Text("An unfinished edit or a storage error prevented a safe lock. Your changes are still in memory. Keep the app open.")
                        Button("Retry Lock") { phone.lock() }.buttonStyle(.borderedProminent)
                        if phone.current?.editor?.recoveryOnly != true {
                            Button("Authenticate to Review") { Task { await phone.resumeEditing() } }
                        }
                    }
                }.padding().multilineTextAlignment(.center)
            } else if let session = phone.current {
                Group {
                    if let library = session.library, session.state == .unlocked {
                        PhoneLibrary(library: library, session: session, phone: phone, activity: $activity,
                                     remembered: phone.app.recents.contains(id: session.id))
                    } else {
                        ScrollView {
                            PhoneCloudNotice(session: session, phone: phone).padding(.horizontal)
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
        .safeAreaInset(edge: .top, spacing: 0) {
            if !phone.securing, !phone.blocked {
                CodeSetupBanner(app: phone.app, unlocked: phone.current?.state == .unlocked)
            }
        }
        // Remove a pushed detail and any sheets when their library locks.
        .id(phone.visibleLibraryID)
        .tint(scheme == .dark ? .teal : Color(red: 0.02, green: 0.40, blue: 0.46))
        .sheet(isPresented: $recovering) {
            BackupRecoveryView(recents: phone.app.recents.items).privacyShield()
        }
        .alert("KeePassZero", isPresented: Binding(get: { phone.notice != nil }, set: {
            if !$0 { phone.notice = nil }
        })) { Button("OK") { phone.notice = nil } } message: { Text(phone.notice ?? "") }
        .onChange(of: phone.blocked) { _, blocked in
            if !blocked { activity = .now }
        }
        .onChange(of: phone.securing) { _, working in
            if !working && !phone.blocked && phone.notice == nil { offerIfReady() }
        }
        .sheet(isPresented: $scanning) {
            PhoneScanner(purpose: .anyCode(suggestionsOn: phone.app.settings.identityStoreEnabled)) { code in
                scanning = false
                phone.handle(code)
            }
            .privacyShield()
        }
        .sheet(isPresented: $browsing) {
            if let cloud = phone.cloud {
                PhoneCloudBrowser(cloud: cloud) { url, name in
                    browsing = false
                    phone.open(cloud: url, fileName: name)
                    requestOffer()
                }
                .privacyShield()
            }
        }
        .sheet(isPresented: Binding(get: { phone.generator != nil }, set: { if !$0 { phone.generator = nil } })) {
            if let generator = phone.generator {
                PhoneGenerator(model: generator) { phone.generator = nil }
                    .onChange(of: generator.password) { activity = .now }
                    .simultaneousGesture(DragGesture(minimumDistance: 0).onEnded { _ in activity = .now })
                    .privacyShield()
            }
        }
        .sheet(isPresented: $creating) { PhoneNewDatabase(phone: phone).privacyShield() }
        .sheet(isPresented: $settings) { PhoneSettings(phone: phone).privacyShield() }
        .fileImporter(isPresented: $picking, allowedContentTypes: [UTType(filenameExtension: "kdbx") ?? .data]) {
            switch $0 {
            case .success(let url): open(url)
            case .failure(let error):
                if (error as? CocoaError)?.code != .userCancelled { phone.badFile = true }
            }
        }
        .onOpenURL { url in
            // A one-time-code setup link waits for a database; anything else is a file.
            if phone.app.receiveCodeSetup(url) { settings = false; creating = false; phone.generator = nil } else { open(url) }
        }
        .alert("Cannot open database", isPresented: $phone.badFile) {
            Button("OK") {}
        } message: { Text("Choose a .kdbx file in Files and make sure it is available on this iPhone.") }
        .onChange(of: phase) { _, phase in
            if phase == .background {
                pendingQuickUnlock = true
                phone.lock(leaving: true)
            } else if phase == .active {
                offerIfReady()
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.protectedDataWillBecomeUnavailableNotification)) { _ in
            phone.lock()
        }
        .privacyShield()
        // The root stays mounted while a detail is pushed or a sheet is open.
        .task(id: phone.visibleLibraryID) {
            guard phone.visibleLibraryID != nil, let session = phone.current, let library = session.library else { return }
            activity = .now
            while !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(5)) } catch { return }
                guard session.library === library else { return }
                if phone.shouldLock(idle: activity.duration(to: .now)) {
                    phone.lock()
                    return
                }
            }
        }
    }

    private func open(_ url: URL) {
        settings = false
        creating = false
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
        guard pendingQuickUnlock, phase == .active, !phone.securing, !phone.blocked else { return }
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
                Text("Choose On My iPhone, iCloud Drive or a provider such as OneDrive. Saves keep encrypted backups on this iPhone.")
            }
            Section {
                Button("New Database", systemImage: "plus.square.on.square") { creating = true }
            } footer: {
                Text("Make an empty KeePass database and choose where to keep it in Files.")
            }
            if let cloud = phone.cloud {
                Section {
                    Button("Open from Cloud Storage", systemImage: "cloud") { browsing = true }
                } footer: {
                    Text("Sign in to \(cloud.serviceNames) here. KeePassZero then opens and saves there directly, without the service’s app.")
                }
            }
            Section {
                Button("Scan QR Code", systemImage: "qrcode.viewfinder") { scanning = true }
            } footer: {
                Text("Save a passkey that another device offers as a QR code, or set up a one-time code.")
            }
            Section {
                Button("Password Generator", systemImage: "dice") { phone.generator = GeneratorModel(app: phone.app) }
            }
            Section {
                Button("Recover a Backup", systemImage: "clock.arrow.circlepath") { recovering = true }
            }
            if phone.indexFailed {
                Text("AutoFill could not update its database list. Reopen KeePassZero after unlocking your phone.")
                    .foregroundStyle(.orange)
            }
            if !phone.app.recents.items.isEmpty {
                Section("Recent Databases") {
                    ForEach(phone.app.recents.items) { recent in
                        Button {
                            phone.open(recent)
                            requestOffer()
                        } label: {
                            Label {
                                Text(recent.displayName)
                                if let service = PhoneCloud.service(of: recent) {
                                    Text(service.name).font(.subheadline).foregroundStyle(Color.secondary)
                                }
                            } icon: {
                                Image(systemName: PhoneCloud.service(of: recent) == nil ? "lock.rectangle.stack" : "cloud")
                            }
                        }
                        .swipeActions {
                            Button("Forget", role: .destructive) { phone.forget(recent) }
                        }
                    }
                }
            }
            Section {
                Label("Passwords and Passkeys", systemImage: "key.viewfinder").font(.headline)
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

struct PhoneGenerator: View {
    let model: GeneratorModel
    let done: () -> Void

    var body: some View {
        NavigationStack {
            GeneratorView(model: model)
                .safeAreaInset(edge: .bottom) {
                    Text("A copied password stays on the clipboard for the time set in Settings. Save it in an entry as well, so you do not lose it.")
                        .font(.footnote).foregroundStyle(.secondary)
                        .padding(.horizontal)
                }
                .navigationTitle("Password Generator")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { Button("Done", action: done) }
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
                Section("Locking") {
                    IdleLockPicker(settings: settings)
                    ClipboardPicker(settings: settings)
                    Text("Leaving the app or locking the phone always locks the database. A copied password stays for the app you paste it in, until its time is up.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
                Section("Backups") {
                    Stepper("Keep \(settings.backupCount) per database", value: $settings.backupCount, in: 1...100)
                    Text("Each save backs up the previous encrypted database locally. Recovery copies of unsaved changes are kept separately.")
                        .font(.footnote).foregroundStyle(.secondary)
                }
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
                    Text("When enabled, site names, usernames and passkey IDs are shared with iOS for suggestions the next time you unlock. iOS needs this to offer your passkeys. You can also choose KeePassZero manually.")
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
