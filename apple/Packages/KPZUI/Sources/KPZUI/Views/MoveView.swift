// "Move to…": the group tree as a list to choose a new place from. Drag and drop does the
// same on the Mac; this also works by keyboard, with VoiceOver and on the iPhone.

import SwiftUI

extension View {
    /// Shows the "Move to…" sheet while `ui.moving` names something.
    public func moveSheet(_ actions: SessionActions?, ui: SessionUIState) -> some View {
        modifier(MoveSheet(actions: actions, ui: ui))
    }
}

private struct MoveSheet: ViewModifier {
    let actions: SessionActions?
    @Bindable var ui: SessionUIState

    func body(content: Content) -> some View {
        content.sheet(item: $ui.moving) { item in
            if let actions { MoveView(actions: actions, item: item) }
        }
    }
}

/// The sheet itself. `moved` runs after something was moved (the iPhone saves then).
public struct MoveView: View {
    let actions: SessionActions
    let item: MovingItem
    let moved: () -> Void
    @Environment(\.dismiss) private var dismiss

    public init(actions: SessionActions, item: MovingItem, moved: @escaping () -> Void = {}) {
        self.actions = actions
        self.item = item
        self.moved = moved
    }

    /// Out of the recycle bin.
    private var isRestoring: Bool {
        if case .entry(let id) = item { actions.isInRecycleBin(id) } else { false }
    }

    /// The groups in tree order with their depth.
    static func rows(_ tree: [GroupNode], depth: Int = 0) -> [(node: GroupNode, depth: Int)] {
        tree.flatMap { [($0, depth)] + rows($0.children ?? [], depth: depth + 1) }
    }

    public var body: some View {
        VStack(spacing: 0) {
            Text(isRestoring ? L("Restore to") : L("Move to…")).font(.headline).padding()
            Divider()
            List(Self.rows(actions.library.groups), id: \.node.id) { row in
                let allowed = actions.canMove(item, to: row.node.id)
                Button {
                    if actions.move(item, to: row.node.id) { moved() }
                    dismiss()
                } label: {
                    HStack {
                        Label(row.node.name, systemImage: "folder")
                        Spacer()
                        if actions.parentID(of: item) == row.node.id {
                            Text(L("Now here")).font(.callout).foregroundStyle(.secondary)
                        }
                    }
                    // Deep trees stay readable on a phone.
                    .padding(.leading, CGFloat(min(row.depth, 8)) * 16)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(!allowed)
                .opacity(allowed ? 1 : 0.5)
            }
            Divider()
            HStack {
                Spacer()
                Button(L("Cancel")) { dismiss() }.keyboardShortcut(.cancelAction)
            }
            .padding()
        }
        #if os(macOS)
            .frame(width: 380, height: 440)
        #endif
    }
}
