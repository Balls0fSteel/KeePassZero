// The AutoFill extension's entry point (M6): the system calls this view controller to fill
// a password or a one-time code, to sign in with a passkey and to make a new passkey.
// Almost everything lives in KPZUI (`AutoFillModel`, `AutoFillView`); this target only maps
// the system's requests onto them. Each request starts locked and the vault is locked again
// when the sheet goes away: nothing stays unlocked across requests. A new passkey is handed
// to the system only after the database file holds it (safe save, D11).
//
// Saving new passwords: the system's save-password request (`ASSavePasswordRequest`,
// `prepareInterface(for:)`) is iOS/visionOS 26.2 only and marked unavailable on macOS in the
// SDK, so the Mac extension offers none.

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

    /// A passkey sign-in: the relying party's passkeys (only the allowed ones when the site
    /// names any), then its passwords.
    override func prepareCredentialList(
        for serviceIdentifiers: [ASCredentialServiceIdentifier],
        requestParameters: ASPasskeyCredentialRequestParameters
    ) {
        model.beginPasskeyAssertion(
            PasskeyAssertionRequest(
                relyingParty: requestParameters.relyingPartyIdentifier,
                clientDataHash: requestParameters.clientDataHash,
                allowedCredentials: requestParameters.allowedCredentials))
    }

    // MARK: Requests for one known record

    /// Without the sheet the extension never has an unlocked vault (each sheet locks when
    /// it goes), so the system is asked to show it.
    override func provideCredentialWithoutUserInteraction(for credentialRequest: any ASCredentialRequest) {
        cancel(.userInteractionRequired)
    }

    /// The system picked a record from its identity store and the user must unlock first:
    /// the record's database is selected and, after the unlock, its entry filled.
    override func prepareInterfaceToProvideCredential(for credentialRequest: any ASCredentialRequest) {
        let target = Self.recordID(of: credentialRequest)
        if let request = credentialRequest as? ASPasskeyCredentialRequest,
            let identity = request.credentialIdentity as? ASPasskeyCredentialIdentity
        {
            // Only the passkey the system offered may answer.
            model.beginPasskeyAssertion(
                PasskeyAssertionRequest(
                    relyingParty: identity.relyingPartyIdentifier,
                    clientDataHash: request.clientDataHash,
                    allowedCredentials: [identity.credentialID]),
                target: target)
            return
        }
        guard let mode = Self.mode(of: credentialRequest) else {
            cancel(.failed)
            return
        }
        let services = Self.serviceIdentifier(of: credentialRequest).map { [Self.service($0)] } ?? []
        model.begin(mode: mode, services: services, target: target)
    }

    /// A new passkey: the user picks a database and a group; it is made by the core, saved
    /// safely, and only then handed to the system.
    override func prepareInterface(forPasskeyRegistration registrationRequest: any ASCredentialRequest) {
        guard let request = registrationRequest as? ASPasskeyCredentialRequest,
            let identity = request.credentialIdentity as? ASPasskeyCredentialIdentity
        else {
            cancel(.failed)
            return
        }
        model.beginPasskeyRegistration(
            PasskeyRegistrationRequest(
                relyingParty: identity.relyingPartyIdentifier, userName: identity.userName,
                userHandle: identity.userHandle, clientDataHash: request.clientDataHash,
                supportedAlgorithms: request.supportedAlgorithms.map { Int($0.rawValue) },
                excludedCredentials: (request.excludedCredentials ?? []).map(\.credentialID)))
    }

    // MARK: Plumbing

    private func makeModel() -> AutoFillModel {
        let model = AutoFillModel(
            container: SharedContainer.current(), quickUnlock: SecureEnclaveQuickUnlockStore())
        model.onComplete = { [weak self] result in self?.complete(with: result) }
        model.onCancel = { [weak self] in self?.cancel(.userCanceled) }
        model.onFail = { [weak self] failure in
            self?.cancel(failure == .excludedCredential ? .matchedExcludedCredential : .failed)
        }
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
        case .passkeyAssertion(let relyingParty, let clientDataHash, let assertion):
            extensionContext.completeAssertionRequest(
                using: ASPasskeyAssertionCredential(
                    userHandle: assertion.userHandle, relyingParty: relyingParty,
                    signature: assertion.signature, clientDataHash: clientDataHash,
                    authenticatorData: assertion.authenticatorData,
                    credentialID: assertion.credentialId),
                completionHandler: nil)
        case .passkeyRegistration(let relyingParty, let clientDataHash, let registration, let identity):
            extensionContext.completeRegistrationRequest(
                using: ASPasskeyRegistrationCredential(
                    relyingParty: relyingParty, clientDataHash: clientDataHash,
                    credentialID: registration.credentialId,
                    attestationObject: registration.attestationObject),
                completionHandler: nil)
            Self.addToIdentityStore(identity)
        }
    }

    /// Hands the new passkey's identity (ids, site, user name; no key) to the system's
    /// identity store when the user turned that on in the app (opt-in, off by default).
    private static func addToIdentityStore(_ record: PasskeyIdentityRecord) {
        let defaults = SharedContainer.current().defaults
        // The app's `AppSettings.identityStoreEnabled`, read by its key.
        guard defaults.bool(forKey: "identityStoreEnabled") else { return }
        let identity = ASPasskeyCredentialIdentity(
            relyingPartyIdentifier: record.relyingParty, userName: record.userName,
            credentialID: record.credentialID, userHandle: record.userHandle,
            recordIdentifier: record.record.string)
        ASCredentialIdentityStore.shared.getState { state in
            guard state.isEnabled else { return }
            ASCredentialIdentityStore.shared.saveCredentialIdentities([identity]) { _, _ in }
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

    /// The database and entry the identity store keeps as the record identifier
    /// (`CredentialRecordID.string`); nil when there is none or it is not ours.
    private static func recordID(of request: any ASCredentialRequest) -> CredentialRecordID? {
        let string: String? =
            switch request.credentialIdentity {
            case let identity as ASPasswordCredentialIdentity: identity.recordIdentifier
            case let identity as ASOneTimeCodeCredentialIdentity: identity.recordIdentifier
            case let identity as ASPasskeyCredentialIdentity: identity.recordIdentifier
            default: nil
            }
        return string.flatMap(CredentialRecordID.init)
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
