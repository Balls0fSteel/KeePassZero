// AutoFill's page that saves a login the user typed elsewhere: update the entry it belongs to
// or make a new one. A failed save shows why and can be tried again.

import SwiftUI

struct AutoFillLoginForm: View {
    @Bindable var model: AutoFillModel

    var body: some View {
        Form {
            if let login = model.newLogin {
                Section {
                    LabeledContent { Text(login.title).lineLimit(1) } label: { Text(L("Site")) }
                    LabeledContent {
                        Text(login.userName.isEmpty
                            ? String(localized: "(no user name)", bundle: .module) : login.userName)
                            .lineLimit(1)
                    } label: { Text(L("User Name")) }
                    if let database = model.selected {
                        LabeledContent { Text(database.displayName).lineLimit(1) } label: { Text(L("Database")) }
                    }
                } header: {
                    Text(model.updateID == nil ? L("Save Login") : L("Update Login"))
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(.primary)
                        .textCase(nil)
                        .accessibilityAddTraits(.isHeader)
                }
            }
            Section {
                if !model.updatable.isEmpty {
                    Picker(selection: $model.updateID) {
                        ForEach(model.updatable) { entry in
                            VStack(alignment: .leading, spacing: 2) {
                                Text(entry.title.isEmpty ? entry.url : entry.title)
                                if !entry.title.isEmpty, !entry.url.isEmpty {
                                    Text(entry.url).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                }
                            }
                            .tag(Optional(entry.id))
                        }
                        Text(L("A new entry")).tag(String?.none)
                    } label: {
                        Text(L("Save the password in"))
                    }
                    .pickerStyle(.inline)
                }
                if model.updateID == nil {
                    Picker(selection: $model.groupID) {
                        ForEach(model.groups) { Text($0.path).tag(Optional($0.id)) }
                    } label: { Text(L("Group")) }
                }
            } footer: {
                if model.updateID != nil {
                    Text(L("The old password stays in the entry’s history."))
                }
            }
            .disabled(model.isSaving || model.loginApplied)
            Section {
                if let failure = model.failure { AutoFillErrorLine(message: failure.loginMessage) }
                Button {
                    Task { await model.saveLogin() }
                } label: {
                    HStack {
                        if model.isSaving {
                            ProgressView().accessibilityHidden(true)
                            Text(L("Saving…"))
                        } else if model.failure != nil {
                            Text(L("Try Again"))
                        } else {
                            Text(model.updateID == nil ? L("Save") : L("Update Password"))
                        }
                    }
                    .fontWeight(.semibold)
                    .frame(maxWidth: .infinity)
                    #if os(iOS)
                        .foregroundStyle(Color.onBrand)
                    #endif
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.large)
                .listRowInsets(EdgeInsets())
                .listRowBackground(Color.clear)
                .keyboardShortcut(.defaultAction)
                .disabled(model.isSaving || (model.updateID == nil && model.groups.isEmpty))
            }
        }
        .formStyle(.grouped)
    }
}
