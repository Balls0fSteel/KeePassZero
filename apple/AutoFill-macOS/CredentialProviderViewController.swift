// The AutoFill extension's entry point (M6): the system calls this view controller to fill
// a password or a one-time code. Almost everything lives in KPZUI (`AutoFillModel`,
// `AutoFillView`); this target only maps the system's requests onto them. Each request
// starts locked and the vault is locked again when the sheet goes away: nothing stays
// unlocked across requests.

import AppKit
import AuthenticationServices
import KPZCore
import KPZPlatform
import KPZUI
import SwiftUI

final class CredentialProviderViewController: ASCredentialProviderViewController {
    private lazy var model: AutoFillModel = makeModel()

    override func loadView() {
        _ = hardenProcess()
        let host = NSHostingView(rootView: AutoFillView(model: model))
        host.frame = NSRect(x: 0, y: 0, width: 480, height: 440)
        view = host
    }

    override func viewWillDisappear() {
        super.viewWillDisappear()
        model.lock()
    }

    // MARK: Requests with a list

    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        model.begin(mode: .password, services: serviceIdentifiers.map(Self.service))
    }

    override func prepareOneTimeCodeCredentialList(
        for serviceIdentifiers: [ASCredentialServiceIdentifier]
    ) {
        model.begin(mode: .oneTimeCode, services: serviceIdentifiers.map(Self.service))
    }

    /// Passkey lists: part C of M6 (another worker). Until then the password list is shown
    /// for the relying party, so the user can still fill a password.
    override func prepareCredentialList(
        for serviceIdentifiers: [ASCredentialServiceIdentifier],
        requestParameters: ASPasskeyCredentialRequestParameters
    ) {
        // TODO(M6 part C): passkey assertion list.
        model.begin(mode: .password, services: serviceIdentifiers.map(Self.service))
    }

    // MARK: Requests for one known record

    /// Without the sheet the extension never has an unlocked vault (each sheet locks when
    /// it goes), so the system is asked to show it.
    override func provideCredentialWithoutUserInteraction(for credentialRequest: any ASCredentialRequest) {
        if model.isUnlocked, let entryID = Self.entryID(of: credentialRequest),
            let mode = Self.mode(of: credentialRequest)
        {
            model.begin(mode: mode, services: [])
            if let result = model.fill(entryID: entryID) {
                model.lock()
                complete(with: result)
                return
            }
        }
        cancel(.userInteractionRequired)
    }

    /// The system picked a record from its identity store and the user must unlock first.
    override func prepareInterfaceToProvideCredential(for credentialRequest: any ASCredentialRequest) {
        guard let mode = Self.mode(of: credentialRequest) else {
            // TODO(M6 part C): passkey assertion and registration requests.
            cancel(.failed)
            return
        }
        let services = Self.serviceIdentifier(of: credentialRequest).map { [Self.service($0)] } ?? []
        model.begin(mode: mode, services: services)
    }

    /// Passkey registration: part C of M6 (another worker); not supported yet.
    override func prepareInterface(forPasskeyRegistration registrationRequest: any ASCredentialRequest) {
        // TODO(M6 part C): create a passkey through the core and save it safely (D11).
        cancel(.failed)
    }

    // MARK: Plumbing

    private func makeModel() -> AutoFillModel {
        let model = AutoFillModel(
            container: SharedContainer.current(), quickUnlock: SecureEnclaveQuickUnlockStore())
        model.onComplete = { [weak self] result in self?.complete(with: result) }
        model.onCancel = { [weak self] in self?.cancel(.userCanceled) }
        return model
    }

    private func complete(with result: AutoFillResult) {
        switch result {
        case .password(let user, let password):
            extensionContext.completeRequest(
                withSelectedCredential: ASPasswordCredential(user: user, password: password),
                completionHandler: nil)
        case .oneTimeCode(let code):
            extensionContext.completeOneTimeCodeRequest(
                using: ASOneTimeCodeCredential(code: code), completionHandler: nil)
        }
    }

    private func cancel(_ code: ASExtensionError.Code) {
        extensionContext.cancelRequest(
            withError: NSError(domain: ASExtensionErrorDomain, code: code.rawValue))
    }

    private static func service(_ identifier: ASCredentialServiceIdentifier) -> AutoFillService {
        AutoFillService(identifier: identifier.identifier, isURL: identifier.type == .URL)
    }

    private static func mode(of request: any ASCredentialRequest) -> AutoFillMode? {
        switch request.type {
        case .password: .password
        case .oneTimeCode: .oneTimeCode
        default: nil
        }
    }

    /// The entry id the identity store keeps as the record identifier (part D writes them).
    private static func entryID(of request: any ASCredentialRequest) -> String? {
        switch request.credentialIdentity {
        case let identity as ASPasswordCredentialIdentity: identity.recordIdentifier
        case let identity as ASOneTimeCodeCredentialIdentity: identity.recordIdentifier
        default: nil
        }
    }

    private static func serviceIdentifier(of request: any ASCredentialRequest)
        -> ASCredentialServiceIdentifier?
    {
        switch request.credentialIdentity {
        case let identity as ASPasswordCredentialIdentity: identity.serviceIdentifier
        case let identity as ASOneTimeCodeCredentialIdentity: identity.serviceIdentifier
        default: nil
        }
    }
}
