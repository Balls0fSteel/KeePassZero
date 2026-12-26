// The Support pane in Settings (D26, UX.md, Support): calm, in one place only.

import KPZPlatform
import StoreKit
import SwiftUI

struct SupportSettings: View {
    let model: SupportModel
    @State private var managing = false
    @Environment(\.openURL) private var openURL

    var body: some View {
        Form {
            Section {
                Text(L("KeePassZero is free and nothing in it is locked. These purchases unlock nothing; they only help its development."))
            }
            Section {
                if model.products.isEmpty {
                    if model.isLoading {
                        ProgressView().controlSize(.small)
                    } else if model.loadFailed {
                        Text(L("The App Store is not available right now."))
                            .foregroundStyle(.secondary)
                    }
                }
                ForEach(model.products) { product in
                    LabeledContent {
                        Button(L("Buy")) { Task { await model.buy(product) } }
                            .disabled(model.purchasing != nil)
                            .accessibilityLabel(Text(verbatim: "\(String(localized: L("Buy"))) \(product.displayName) \(product.displayPrice)"))
                    } label: {
                        Text(verbatim: product.displayName)
                        Text(verbatim: product.displayPrice)
                    }
                }
            }
            if model.hasActiveSubscription {
                Section {
                    Text(L("Thank you for supporting KeePassZero"))
                    Button(L("Manage subscription")) {
                        if ManageSubscriptions.isAvailable {
                            managing = true
                        } else if let url = URL(string: "https://apps.apple.com/account/subscriptions") {
                            openURL(url)  // the App Store's own page, on the user's click
                        }
                    }
                }
            }
            if model.products.contains(where: { $0.kind == .subscription }) {
                Section {
                    Button(L("Restore")) { Task { await model.restore() } }
                }
            }
            if let notice = model.notice, !(notice == .thanks && model.hasActiveSubscription) {
                Section {
                    switch notice {
                    case .thanks: Text(L("Thank you for supporting KeePassZero"))
                    case .error: Text(L("The App Store could not complete the purchase."))
                    }
                }
            }
        }
        .formStyle(.grouped)
        .modifier(ManageSubscriptions(isPresented: $managing))
        .task { await model.open() }
    }
}

/// The system's manage-subscriptions sheet where the OS has it. The Mac's came with the
/// macOS 27.3 SDK; a build with older tools goes without.
private struct ManageSubscriptions: ViewModifier {
    @Binding var isPresented: Bool

    static var isAvailable: Bool {
        #if os(iOS) || compiler(>=6.4.4)
            if #available(macOS 27.3, iOS 27.3, *) { return true }
        #endif
        return false
    }

    func body(content: Content) -> some View {
        #if os(iOS) || compiler(>=6.4.4)
            if #available(macOS 27.3, iOS 27.3, *) {
                content.manageSubscriptionsSheet(isPresented: $isPresented)
            } else {
                content
            }
        #else
            content
        #endif
    }
}
