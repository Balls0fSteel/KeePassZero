// A window's content. In the app each database is its own window, tabbed with the others
// (D8): `DatabaseWindow` shows one session, or the welcome view when it has none.

import SwiftUI

#if os(macOS)
    /// Root of one window of the database `WindowGroup`. `sessionID` is the window's value:
    /// nil shows the welcome view; the controller sets it when this window takes a session.
    public struct DatabaseWindow: View {
        let controller: AppController
        @Binding var sessionID: UUID?

        /// Identifies this window to the controller.
        @State private var token = UUID()
        @State private var showNewDatabase = false
        @State private var readingQR = false
        @FocusState private var searchFocused: Bool
        @Environment(\.openWindow) private var openWindow

        public init(controller: AppController, sessionID: Binding<UUID?>) {
            self.controller = controller
            self._sessionID = sessionID
        }

        public var body: some View {
            content
                .safeAreaInset(edge: .top, spacing: 0) {
                    CodeSetupBanner(
                        app: controller.app,
                        unlocked: controller.session(for: sessionID)?.state == .unlocked)
                }
                .databaseWindowLayout(unlocked: controller.session(for: sessionID)?.state == .unlocked)
                .background(
                    WindowAccessor { [controller, token] window in
                        controller.attach(window, to: token)
                    }
                    .frame(width: 0, height: 0)
                    .accessibilityHidden(true)
                )
                .onAppear {
                    let openWindow = openWindow
                    controller.connect(
                        openWindowForSession: {
                            openWindow(id: AppController.windowGroupID, value: $0)
                        },
                        openEmptyWindow: { openWindow(id: AppController.windowGroupID) })
                    controller.register(window: token, sessionID: sessionID) { id in
                        sessionID = id
                    }
                    controller.sync()
                }
                .onChange(of: sessionID) {
                    controller.update(window: token, sessionID: sessionID)
                }
                .onChange(of: controller.app.sessions.map(\.id)) {
                    controller.sync()
                }
                .focusedSceneValue(\.newDatabase, NewDatabaseAction { showNewDatabase = true })
                .sheet(isPresented: $showNewDatabase) {
                    NewDatabaseSheet(app: controller.app) { session in
                        controller.sync()
                        controller.show(session)
                    }
                }
                // Questions from a browser extension (pairing, consent per request, M8).
                .sheet(
                    item: Binding(
                        get: { controller.app.browser.prompt(for: sessionID) },
                        set: { newValue in
                            // Dismissed without an answer (Escape): a refusal.
                            if newValue == nil, let open = controller.app.browser.prompt(for: sessionID) {
                                controller.app.browser.answer(open, allow: false)
                            }
                        })
                ) { prompt in
                    BrowserPromptSheet(bridge: controller.app.browser, prompt: prompt)
                }
                // A one-time-code setup link: which entry gets the code.
                .sheet(
                    item: Binding(
                        get: { controller.codeSetup(for: sessionID) },
                        set: { if $0 == nil { controller.app.endCodeSetup() } })
                ) { request in
                    if let session = controller.session(for: sessionID) {
                        CodeSetupSheet(controller: controller, request: request, session: session)
                    }
                }
        }

        @ViewBuilder
        private var content: some View {
            if let session = controller.session(for: sessionID) {
                SessionView(session: session, searchFocused: $searchFocused)
                    // The tab and window title: the database's name, never a path.
                    .navigationTitle(Text(verbatim: session.displayName))
                    .focusedSceneValue(\.databaseSession, session)
                    .focusedSceneValue(\.readingQR, $readingQR)
                    .toolbar {
                        if let library = session.library, session.editor != nil,
                            library.selection == .smart(.passkeys) || library.selection == .smart(.oneTimeCodes)
                        {
                            ToolbarItem(placement: .primaryAction) {
                                Button { readingQR = true } label: {
                                    Label(L("Read QR Code…"), systemImage: "qrcode.viewfinder")
                                }
                                .help(Text(L("Read QR Code…")))
                            }
                        }
                    }
                    .sheet(isPresented: $readingQR) {
                        QRSetupSheet(controller: controller, session: session)
                    }
                    .onChange(of: session.state) {
                        if session.state != .unlocked { readingQR = false }
                        controller.sessionStateChanged(session)
                    }
            } else {
                ScrollView {
                    WelcomeView(
                        app: controller.app, onOpen: { controller.open(urls: $0) },
                        onOpenRecent: { controller.show(controller.app.open(recent: $0)) },
                        onNewDatabase: { showNewDatabase = true })
                }
                .defaultScrollAnchor(.center, for: .alignment)
                .navigationTitle(Text(verbatim: "KeePassZero"))
            }
        }
    }

    private struct QRSetupSheet: View {
        let controller: AppController
        let session: DatabaseSession
        @Environment(\.dismiss) private var dismiss
        @State private var setup: CodeSetupModel?

        var body: some View {
            if let setup {
                CodeSetupView(model: setup) { stored in
                    dismiss()
                    if stored { controller.show(setup.session) }
                }
                .task {
                    try? await Task.sleep(for: AppModel.codeSetupLifetime)
                    if !Task.isCancelled { dismiss() }
                }
            } else {
                QRImageSheet { request in
                    guard session.state == .unlocked else { return }
                    setup = CodeSetupModel(app: controller.app, request: request, session: session)
                }
            }
        }
    }

    /// Keeps the setup model for as long as the sheet is open.
    private struct CodeSetupSheet: View {
        let controller: AppController
        @State private var model: CodeSetupModel

        init(controller: AppController, request: CodeSetupRequest, session: DatabaseSession) {
            self.controller = controller
            _model = State(
                initialValue: CodeSetupModel(app: controller.app, request: request, session: session))
        }

        var body: some View {
            CodeSetupView(model: model) { stored in
                controller.app.endCodeSetup()
                // The entry with its new code may be in another tab.
                if stored { controller.show(model.session) }
            }
        }
    }

    // Let long forms and split-view contents scroll inside the window. Their ideal
    // heights must never become the minimum height of the entire tab group.
    extension View {
        func databaseWindowLayout(unlocked: Bool) -> some View {
            frame(
                minWidth: unlocked ? 820 : 500, maxWidth: .infinity,
                minHeight: 400, maxHeight: .infinity)
        }
    }
#endif

/// Root of a window without the app's window wiring (previews, snapshots): the first
/// session, or the welcome view.
public struct RootView: View {
    @Bindable var app: AppModel

    public init(app: AppModel) {
        self.app = app
    }

    public var body: some View {
        if let session = app.sessions.first {
            SessionView(session: session)
        } else {
            WelcomeView(app: app)
        }
    }
}

/// One database tab: unlock form while locked, library while unlocked. Publishes the
/// selected entry and the search field to the menu commands.
public struct SessionView: View {
    @Bindable var session: DatabaseSession
    var searchFocused: FocusState<Bool>.Binding?
    /// Sheet, rename and confirmation state of this tab (the menus reach it too).
    @State private var ui = SessionUIState()

    public init(session: DatabaseSession, searchFocused: FocusState<Bool>.Binding? = nil) {
        self.session = session
        self.searchFocused = searchFocused
    }

    public var body: some View {
        Group {
            if let library = session.library, session.state == .unlocked {
                libraryView(library)
                    .focusedSceneValue(\.entryDetail, library.detail)
                    .focusedSceneValue(
                        \.sessionActions,
                        session.editor.map { SessionActions(library: library, editor: $0, ui: ui) })
            } else {
                ScrollView {
                    UnlockView(session: session)
                }
                .defaultScrollAnchor(.center, for: .alignment)
            }
        }
        .toolbar {
            ToolbarItem(placement: .automatic) {
                Menu {
                    if session.state == .unlocked, session.editor != nil {
                        Button(L("Database Settings…")) { ui.sheet = .databaseSettings }
                        Button(L("Change Master Key…")) { ui.sheet = .changeMasterKey }
                        Divider()
                        Button(L("Password Health…")) { ui.sheet = .health }
                        Button(L("Import…")) { ui.sheet = .importEntries }
                        Button(L("Export as CSV…")) { ui.confirmation = .exportCSV }
                        Divider()
                    }
                    QuickUnlockToggle(session: session)
                    if session.state == .unlocked {
                        Divider()
                        DetailPositionPicker(settings: session.settings)
                    }
                } label: {
                    Label(L("Database Options"), systemImage: "ellipsis.circle")
                }
                .help(Text(L("Database options")))
            }
        }
        .onChange(of: session.id) { ui = SessionUIState() }
        .onChange(of: session.state) { if session.state != .unlocked { ui = SessionUIState() } }
        #if os(macOS)
            // The close button's dot: changes not yet in the file (UX.md).
            .background(
                WindowAccessor { [edited = session.editor?.hasUnsavedChanges == true] window in
                    if window.isDocumentEdited != edited { window.isDocumentEdited = edited }
                }
                .frame(width: 0, height: 0)
                .accessibilityHidden(true)
            )
        #endif
    }

    @ViewBuilder
    private func libraryView(_ library: LibraryModel) -> some View {
        let view = LibraryView(
            library: library, editor: session.editor, ui: ui, detailPosition: session.settings.detailPosition,
            searchFocused: searchFocused, onLock: { session.requestLock() })
        if let searchFocused {
            view
                .focusedSceneValue(\.searchFocus, SearchFocusAction { searchFocused.wrappedValue = true })
        } else {
            view
        }
    }
}
