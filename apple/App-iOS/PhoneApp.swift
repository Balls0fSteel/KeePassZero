import AuthenticationServices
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
    @State private var phone: PhoneModel
    @State private var browsing = false
    @State private var recovering = false
    @State private var picking = false
    @State private var scanning = false
    @State private var settings = false
    @State private var creating = false
    @State private var activity = ContinuousClock.now
    @State private var pendingQuickUnlock = false
    /// True until the system says otherwise: the hint must not flash at every start.
    @State private var autoFillIsOn = true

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
                        // From the top, so that the form keeps its place when the keyboard comes.
                        ZStack(alignment: .top) {
                            Color(uiColor: .systemGroupedBackground).ignoresSafeArea()
                            ScrollView {
                                PhoneCloudNotice(session: session, phone: phone).padding(.horizontal)
                                UnlockView(session: session)
                            }
                            .scrollBounceBehavior(.basedOnSize)
                            .scrollDismissesKeyboard(.interactively)
                        }
                    }
                }
                .navigationTitle(session.state == .unlocked ? session.displayName : "")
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
        // Around the sheets, so that they have it too.
        .tint(.brand)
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
            let recents = phone.app.recents.items
            if recents.isEmpty {
                VStack(spacing: 10) {
                    AppLogo(size: 76)
                    Text("Your passwords in a KeePass file that stays yours.")
                        .font(.callout).foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
                .listRowBackground(Color.clear)
            } else {
                Section("Recent Databases") {
                    ForEach(recents) { recentRow($0) }
                }
            }
            Section {
                Button { picking = true } label: {
                    HomeRow("Open Database", detail: "From Files, iCloud Drive or another app", symbol: "folder.fill", prominent: true)
                }
                if let cloud = phone.cloud {
                    Button { browsing = true } label: {
                        HomeRow("Open from Cloud Storage", detail: "Sign in to \(cloud.serviceNames)", symbol: "cloud.fill")
                    }
                }
                Button { creating = true } label: { HomeRow("New Database", symbol: "plus") }
            }
            Section("Tools") {
                Button { scanning = true } label: { HomeRow("Scan QR Code", symbol: "qrcode.viewfinder") }
                Button { phone.generator = GeneratorModel(app: phone.app) } label: {
                    HomeRow("Password Generator", symbol: "dice.fill")
                }
                Button { recovering = true } label: {
                    HomeRow("Recover a Backup", symbol: "clock.arrow.circlepath")
                }
            }
            if phone.indexFailed {
                Text("AutoFill could not update its database list. Reopen KeePassZero after unlocking your phone.")
                    .foregroundStyle(.orange)
            }
            if !autoFillIsOn {
                Section {
                    Button("Turn On in Settings") {
                        Task { try? await ASSettingsHelper.openCredentialProviderAppSettings() }
                    }
                } header: {
                    Text("AutoFill")
                } footer: {
                    Text("Fills passwords, passkeys and codes in Safari and other apps from the databases you opened here.")
                }
            }
        }
        .buttonStyle(.borderless)
        .navigationTitle("KeePassZero")
        .toolbar {
            Button("Settings", systemImage: "gearshape") { settings = true }
        }
        // The answer changes while the user is in Settings.
        .task(id: phase) {
            autoFillIsOn = await ASCredentialIdentityStore.shared.state().isEnabled
        }
    }

    private func recentRow(_ recent: RecentDatabase) -> some View {
        let service = PhoneCloud.service(of: recent)
        let opened = recent.lastOpened.formatted(.relative(presentation: .named))
        return Button {
            phone.open(recent)
            requestOffer()
        } label: {
            HomeRow(
                recent.displayName, detail: service.map { "\($0.name) · \(opened)" } ?? opened,
                symbol: service == nil ? "lock.fill" : "cloud.fill")
        }
        .swipeActions {
            Button("Forget", role: .destructive) { phone.forget(recent) }
        }
        .contextMenu {
            Button("Forget", systemImage: "trash", role: .destructive) { phone.forget(recent) }
        }
    }
}

/// A row of the first page: a symbol on a tile, a name and what it is about.
private struct HomeRow: View {
    let title: String
    let detail: String?
    let symbol: String
    let prominent: Bool
    @ScaledMetric private var side: CGFloat = 34

    init(_ title: String, detail: String? = nil, symbol: String, prominent: Bool = false) {
        self.title = title
        self.detail = detail
        self.symbol = symbol
        self.prominent = prominent
    }

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: symbol)
                .imageScale(.medium)
                .fontWeight(.medium)
                .foregroundStyle(prominent ? Color.onBrand : .brand)
                .frame(width: side, height: side)
                .background(prominent ? Color.brand : .brand.opacity(0.13), in: .rect(cornerRadius: side * 0.24))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body.weight(.medium)).foregroundStyle(Color.primary)
                if let detail {
                    Text(detail).font(.subheadline).foregroundStyle(Color.secondary)
                }
            }
            .multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(.vertical, 3)
        .contentShape(Rectangle())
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
                        .padding(.horizontal, 20)
                        .padding(.vertical, 8)
                        .frame(maxWidth: .infinity)
                        .background(.bar)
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
                Section {
                    IdleLockPicker(settings: settings)
                    ClipboardPicker(settings: settings)
                } header: {
                    Text("Locking")
                } footer: {
                    Text("Leaving the app always locks. A copied password stays until its time is up, so you can paste it.")
                }
                Section {
                    Stepper("Keep \(settings.backupCount) per database", value: $settings.backupCount, in: 1...100)
                } header: {
                    Text("Backups")
                } footer: {
                    Text("Each save keeps the version before it on this device, still encrypted.")
                }
                Section {
                    Picker("Require password after", selection: $settings.quickUnlockDays) {
                        ForEach([1, 3, 7, 14, 30], id: \.self) { days in
                            Text(days == 1 ? "1 day" : "\(days) days").tag(days)
                        }
                    }
                } header: {
                    Text("Quick Unlock")
                } footer: {
                    Text("Turn on Face ID or Touch ID in the menu of an open database.")
                }
                Section {
                    Toggle("Suggest matching logins", isOn: $settings.identityStoreEnabled)
                } header: {
                    Text("AutoFill")
                } footer: {
                    Text("Gives iOS your website names, user names and passkey names, never passwords or codes. iOS needs them to offer your passkeys.")
                }
                Section {
                    Toggle("Remember databases", isOn: Binding(
                        get: { settings.recentListEnabled },
                        set: phone.setRemembered))
                } header: {
                    Text("Privacy")
                } footer: {
                    Text("AutoFill and Quick Unlock need this. Turning it off forgets the databases, not the files.")
                }
                Section {
                    NavigationLink("Licences") { LicencePages() }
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
