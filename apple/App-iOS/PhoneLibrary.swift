import KPZPlatform
import KPZUI
import LocalAuthentication
import SwiftUI

struct PhoneLibrary: View {
    @Bindable var library: LibraryModel
    let session: DatabaseSession
    @Binding var activity: ContinuousClock.Instant
    let remembered: Bool
    @State private var groups = false
    @State private var quickFailure = false
    @State private var quickEnabled = false
    @State private var showingEntry = false
    @State private var restored = false

    var body: some View {
        List {
            Button { groups = true } label: {
                HStack {
                    Label(groupTitle, systemImage: "folder")
                    Spacer()
                    Text(library.visibleEntries.count, format: .number).foregroundStyle(.secondary)
                    Image(systemName: "chevron.up.chevron.down").font(.caption)
                }
            }
            if library.visibleEntries.isEmpty {
                ContentUnavailableView("No Entries", systemImage: "magnifyingglass")
            }
            ForEach(library.visibleEntries) { row in
                Button {
                    library.selectedEntryID = row.id
                    showingEntry = true
                } label: {
                    HStack(spacing: 12) {
                        Image(systemName: row.hasOneTimeCode ? "clock.badge.checkmark" : "key.fill")
                            .foregroundStyle(.tint).frame(width: 26)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(row.title.isEmpty ? "Untitled" : row.title).font(.headline)
                            Text(row.userName.isEmpty ? row.url : row.userName)
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                        .lineLimit(1)
                        Spacer()
                        Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                    }
                    .padding(.vertical, 4)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        .searchable(text: $library.searchText, prompt: "Search entries")
        .autocorrectionDisabled()
        .textInputAutocapitalization(.never)
        .onChange(of: library.searchText) { activity = .now }
        .navigationDestination(isPresented: $showingEntry) {
            EntryDetailView(detail: library.detail)
                .navigationTitle("Entry")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { lock }
                .onDisappear { library.detail?.concealAll() }
                .simultaneousGesture(activityGesture)
        }
        .sheet(isPresented: $groups) {
            NavigationStack {
                SidebarView(library: library)
                    .navigationTitle("Groups")
                    .onChange(of: library.selection) {
                        library.searchText = ""
                        groups = false
                    }
                    .toolbar { Button("Done") { groups = false } }
            }
            .simultaneousGesture(activityGesture)
            .privacyShield()
        }
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                lock
                Menu {
                    Toggle(biometricTitle, isOn: Binding(get: { quickEnabled }, set: setQuick))
                        .disabled(!quickEnabled && (!session.quickUnlockPossible || !remembered))
                    if !remembered {
                        Text("Remember this database to use Quick Unlock.")
                    } else if !session.quickUnlockPossible {
                        Text("Biometrics require a supported device with Face ID or Touch ID set up.")
                    }
                } label: {
                    Label("Database Options", systemImage: "ellipsis.circle")
                }
            }
        }
        .onAppear {
            quickEnabled = session.isQuickUnlockEnabled
            if !restored {
                restored = true
                showingEntry = library.selectedEntryID != nil
            }
        }
        .alert("Quick Unlock unavailable", isPresented: $quickFailure) {
            Button("OK") {}
        } message: { Text("Check biometric enrollment and unlock with your password before trying again.") }
        .simultaneousGesture(activityGesture)
    }

    private var activityGesture: some Gesture {
        DragGesture(minimumDistance: 0).onEnded { _ in activity = .now }
    }

    private var lock: some View {
        Button("Lock", systemImage: "lock.fill") { session.lock() }
    }

    private var biometricTitle: String {
        let context = LAContext()
        _ = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
        return context.biometryType == .touchID ? "Use Touch ID" : "Use Face ID"
    }

    private func setQuick(_ enabled: Bool) {
        quickEnabled = session.setQuickUnlockEnabled(enabled)
        if enabled && (!quickEnabled || !session.unlockForm.canQuickUnlock) {
            quickEnabled = session.setQuickUnlockEnabled(false)
            quickFailure = true
        }
    }

    private var groupTitle: String {
        func title(in nodes: [GroupNode], id: String) -> String? {
            for node in nodes {
                if node.id == id { return node.name }
                if let children = node.children, let name = title(in: children, id: id) { return name }
            }
            return nil
        }
        switch library.selection {
        case .group(let id): return title(in: library.groups, id: id) ?? "Groups"
        case .tag(let name): return name
        case .smart(.oneTimeCodes): return "One-Time Codes"
        case .smart(.expiring): return "Expiring"
        case .smart(.recycleBin): return "Recycle Bin"
        default: return "All Entries"
        }
    }
}
