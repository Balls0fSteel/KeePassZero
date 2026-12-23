import AuthenticationServices
import KPZCloud
import KPZPlatform
import KPZUI
import SwiftUI

/// Who is signed in to which cloud service, for the screens (D39).
@MainActor @Observable
final class PhoneCloud {
    let storage: CloudStorage
    private(set) var accounts: [CloudAccount] = []
    private(set) var isSigningIn = false
    /// Why the last sign-in or sign-out failed.
    var problem: CloudProblem?

    init(_ storage: CloudStorage) { self.storage = storage }

    var serviceNames: String {
        storage.services.map(\.name).formatted(.list(type: .or))
    }

    static func service(of recent: RecentDatabase) -> CloudService? {
        CloudAddress.url(fromBookmark: recent.bookmark).flatMap(CloudStorage.owner)?.service
    }

    func refresh() async { accounts = await storage.accounts() }

    /// Shows the service's own page. Nil when the user turned back or it failed (`problem`).
    func signIn(
        to service: CloudService, picking: Bool = false, as account: CloudAccount? = nil,
        with window: WebAuthenticationSession
    ) async -> (account: CloudAccount, picked: URL?)? {
        guard !isSigningIn else { return nil }
        isSigningIn = true
        problem = nil
        defer { isSigningIn = false }
        do {
            let asked = try storage.startSignIn(to: service, picking: picking, as: account)
            let answer = try await window.authenticate(
                using: asked.url, callback: .customScheme(asked.callbackScheme),
                additionalHeaderFields: [:])
            let done = try await storage.finish(asked, answer: answer)
            await refresh()
            return done
        } catch let error as ASWebAuthenticationSessionError where error.code == .canceledLogin {
        } catch is CancellationError {
        } catch {
            problem = error as? CloudProblem ?? .unexpected
        }
        return nil
    }

    func signOut(_ account: CloudAccount) async {
        do { try await storage.signOut(account) } catch { problem = error as? CloudProblem ?? .unexpected }
        await refresh()
    }
}

/// Chooses a database at a cloud service. `onFile` gets its address and file name.
struct PhoneCloudBrowser: View {
    let cloud: PhoneCloud
    let onFile: (URL, String) -> Void
    @State private var path: [Place] = []
    @State private var leaving: CloudAccount?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.webAuthenticationSession) private var window

    struct Place: Hashable {
        var account: CloudAccount
        var folder: CloudItem?
    }

    var body: some View {
        NavigationStack(path: $path) {
            List {
                if let problem = cloud.problem {
                    Label(problem.message, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                }
                ForEach(cloud.storage.services) { service in
                    Section(service.name) {
                        ForEach(cloud.accounts.filter { $0.service == service }) { account in
                            NavigationLink(value: Place(account: account)) {
                                Label(account.label, systemImage: "person.crop.circle")
                            }
                            .swipeActions {
                                Button("Sign Out", role: .destructive) { leaving = account }
                            }
                            .contextMenu {
                                Button("Sign Out", systemImage: "rectangle.portrait.and.arrow.right",
                                       role: .destructive) { leaving = account }
                            }
                            .accessibilityAction(named: "Sign Out") { leaving = account }
                        }
                        Button(cloud.accounts.contains { $0.service == service } ? "Add Another Account" : "Sign In to \(service.name)",
                               systemImage: "plus") {
                            Task {
                                if let done = await cloud.signIn(to: service, with: window) {
                                    path = [Place(account: done.account)]
                                }
                            }
                        }
                        .disabled(cloud.isSigningIn)
                    }
                }
                Section {} footer: {
                    Text("You sign in on the service’s own page. KeePassZero never sees that password, and your database stays encrypted. Touch and hold an account to sign out.")
                }
            }
            .navigationTitle("Cloud Storage")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                if cloud.isSigningIn { ToolbarItem { ProgressView() } }
            }
            .navigationDestination(for: Place.self) { place in
                PhoneCloudFolder(cloud: cloud, place: place, onFile: onFile)
            }
            .confirmationDialog("Sign out of \(leaving?.label ?? "")?", isPresented: Binding(
                get: { leaving != nil }, set: { if !$0 { leaving = nil } }), titleVisibility: .visible
            ) {
                if let account = leaving {
                    Button("Sign Out", role: .destructive) { Task { await cloud.signOut(account) } }
                }
            } message: {
                Text("Its databases stay in the recent list and ask you to sign in again.")
            }
        }
        .task { await cloud.refresh() }
    }
}

/// One folder of an account; its top also shows every database the service's search finds.
struct PhoneCloudFolder: View {
    let cloud: PhoneCloud
    let place: PhoneCloudBrowser.Place
    let onFile: (URL, String) -> Void
    @State private var found: [CloudItem] = []
    @State private var items: [CloudItem]?
    @State private var problem: CloudProblem?
    @State private var isLoading = false
    @Environment(\.webAuthenticationSession) private var window

    private var service: CloudService { place.account.service }

    var body: some View {
        let folders = (items ?? []).filter(\.isFolder)
        let files = (items ?? []).filter { item in item.isDatabase && !found.contains { $0.id == item.id } }
        List {
            if let problem = problem ?? cloud.problem {
                Label(problem.message, systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                if problem == .signIn {
                    Button("Sign In to \(service.name)") { signIn(picking: false) }
                } else {
                    Button("Try Again") { Task { await load() } }
                }
            }
            if service.picks {
                Section {
                    Button("Choose in \(service.name)…", systemImage: "plus") { signIn(picking: true) }
                        .disabled(cloud.isSigningIn)
                } footer: {
                    Text("Google shows your files on its own page. KeePassZero sees only those you choose there.")
                }
            }
            if !found.isEmpty {
                Section("Databases") { ForEach(found) { file($0, in: $0.place) } }
            }
            if !files.isEmpty {
                Section(service.picks ? "Chosen Before" : "In This Folder") { ForEach(files) { file($0, in: nil) } }
            }
            if !folders.isEmpty {
                Section("Folders") {
                    ForEach(folders) { folder in
                        NavigationLink(value: PhoneCloudBrowser.Place(account: place.account, folder: folder)) {
                            Label(folder.name, systemImage: "folder")
                        }
                    }
                }
            }
        }
        .overlay {
            if isLoading, items == nil {
                ProgressView()
            } else if items != nil, folders.isEmpty, files.isEmpty, found.isEmpty, !service.picks, problem == nil {
                ContentUnavailableView("No Databases Here", systemImage: "folder",
                                       description: Text("This folder has no .kdbx file."))
            }
        }
        .navigationTitle(place.folder?.name ?? service.name)
        .navigationBarTitleDisplayMode(.inline)
        .refreshable { await load() }
        .task { if items == nil { await load() } }
    }

    private func file(_ item: CloudItem, in folder: String?) -> some View {
        Button {
            if let url = cloud.storage.address(of: item.id, in: place.account) { onFile(url, item.name) }
        } label: {
            Label {
                Text(item.name).foregroundStyle(.primary)
                Text([folder, item.changed?.formatted(.relative(presentation: .named))]
                    .compactMap { $0 }.joined(separator: " · "))
                    .font(.subheadline).foregroundStyle(.secondary)
            } icon: {
                Image(systemName: "lock.rectangle.stack")
            }
        }
        .tint(.primary)
    }

    private func signIn(picking: Bool) {
        Task {
            guard let done = await cloud.signIn(to: service, picking: picking, as: place.account, with: window)
            else { return }
            guard let picked = done.picked else { return await load() }
            do {
                onFile(picked, try await cloud.storage.name(of: picked))
            } catch {
                problem = error as? CloudProblem ?? .unexpected
            }
        }
    }

    private func load() async {
        isLoading = true
        problem = nil
        cloud.problem = nil
        defer { isLoading = false }
        let storage = cloud.storage
        let account = place.account
        // The search is a help only: its failure must not hide the folders.
        async let search = place.folder == nil && !service.picks ? try? storage.databases(in: account) : []
        do {
            items = try await storage.list(place.folder?.id, in: account)
        } catch is CancellationError {
            return
        } catch {
            problem = error as? CloudProblem ?? .unexpected
        }
        found = await search ?? []
    }
}

/// Says when a cloud database shown here is the last version seen and not the newest, and
/// offers the way back.
struct PhoneCloudNotice: View {
    let session: DatabaseSession
    let phone: PhoneModel
    @State private var isWorking = false
    @State private var otherAccount = false
    @Environment(\.webAuthenticationSession) private var window

    private var state: CloudFileState {
        if session.unlockForm.failure == .cloud(.signIn) || session.editor?.lastFailure == .cloud(.signIn) {
            return .signIn
        }
        // Unlocking and saving move it on.
        _ = (session.state, session.editor?.isSaving, isWorking)
        return session.fileURL.flatMap { phone.cloud?.storage.state(of: $0) } ?? .fresh
    }

    var body: some View {
        if let cloud = phone.cloud, let url = session.fileURL, let owner = CloudStorage.owner(of: url),
            state != .fresh
        {
            VStack(alignment: .leading, spacing: 8) {
                Label(message(owner.service), systemImage: state == .signIn ? "person.crop.circle.badge.exclamationmark" : "icloud.slash")
                if otherAccount {
                    Text("This database belongs to another \(owner.service.name) account. Sign in to that one.")
                        .foregroundStyle(.orange)
                }
                if let problem = cloud.problem { Text(problem.message).foregroundStyle(.orange) }
                if isWorking {
                    ProgressView()
                } else if state == .signIn {
                    Button("Sign In to \(owner.service.name)") { signIn(cloud, owner) }
                } else if session.editor != nil {
                    Button("Try Again") { work { await session.editor?.refresh() } }
                }
            }
            .font(.subheadline)
            .buttonStyle(.borderless)
            .padding(.vertical, 6)
        }
    }

    private func message(_ service: CloudService) -> String {
        let opens = session.state == .unlocked
        return switch state {
        case .signIn where opens: "\(service.name) wants you to sign in again. This is the last version seen on this iPhone."
        case .signIn: "\(service.name) wants you to sign in again."
        default: "\(service.name) could not be reached. This is the last version seen on this iPhone."
        }
    }

    private func signIn(_ cloud: PhoneCloud, _ owner: (service: CloudService, account: String)) {
        work {
            await cloud.refresh()
            let known = cloud.accounts.first { $0.id == owner.account }
            guard let done = await cloud.signIn(to: owner.service, as: known, with: window) else { return }
            otherAccount = done.account.id != owner.account
            guard !otherAccount else { return }
            if let editor = session.editor {
                await editor.refresh()
            } else {
                session.clearCloudFailure()
                if let url = session.fileURL { _ = try? await cloud.storage.read(url) }
            }
        }
    }

    private func work(_ body: @escaping () async -> Void) {
        isWorking = true
        Task {
            await body()
            isWorking = false
        }
    }
}
