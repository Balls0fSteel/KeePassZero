import AuthenticationServices
import KPZCloud
import KPZCore
import KPZPlatform
import KPZUI
import SwiftUI

/// A new model for every request. Never return credentials without presenting the sheet.
final class CredentialProviderViewController: ASCredentialProviderViewController {
    private var model: AutoFillModel?
    private var host: UIHostingController<AutoFillView>?

    override func viewDidLoad() {
        super.viewDidLoad()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(hostDidEnterBackground),
                           name: .NSExtensionHostDidEnterBackground, object: nil)
        center.addObserver(self, selector: #selector(hideContents),
                           name: .NSExtensionHostWillResignActive, object: nil)
        center.addObserver(self, selector: #selector(showContents),
                           name: .NSExtensionHostDidBecomeActive, object: nil)
    }

    // A biometric prompt may temporarily deactivate the host.
    @objc private func hideContents() { host?.view.isHidden = true }
    @objc private func showContents() { host?.view.isHidden = false }

    @objc private func hostDidEnterBackground() { model?.lock() }

    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        begin(.password, serviceIdentifiers)
    }

    override func prepareOneTimeCodeCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        begin(.oneTimeCode, serviceIdentifiers)
    }

    /// A passkey sign-in: the site's passkeys, then its passwords.
    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier],
                                        requestParameters: ASPasskeyCredentialRequestParameters) {
        present { $0.beginPasskeyAssertion(PasskeyAssertionRequest(requestParameters)) }
    }

    /// A new passkey, also for another device whose QR code this phone scanned. The system
    /// gets it only after the database file holds it (safe save, D11).
    override func prepareInterface(forPasskeyRegistration registrationRequest: any ASCredentialRequest) {
        guard let request = PasskeyRegistrationRequest(registrationRequest) else { cancel(.failed); return }
        present { $0.beginPasskeyRegistration(request) }
    }

    /// A login typed on a page or in an app. The database is locked here, so saving always asks.
    /// A password the system just generated comes again when the form is sent: saved then.
    @available(iOS 26.2, *)
    override func performWithoutUserInteractionIfPossible(savePasswordRequest: ASSavePasswordRequest) {
        cancel(savePasswordRequest.event == .generatedPasswordFilled ? .failed : .userInteractionRequired)
    }

    @available(iOS 26.2, *)
    override func prepareInterface(for savePasswordRequest: ASSavePasswordRequest) {
        let request = PasswordSaveRequest(savePasswordRequest)
        guard !request.password.isEmpty else { cancel(.failed); return }
        present { $0.beginPasswordSaving(request) }
    }

    override func provideCredentialWithoutUserInteraction(for credentialRequest: any ASCredentialRequest) {
        cancel(.userInteractionRequired)
    }

    override func prepareInterfaceToProvideCredential(for credentialRequest: any ASCredentialRequest) {
        let identity = credentialRequest.credentialIdentity
        let target = identity.recordIdentifier.flatMap(CredentialRecordID.init)
        if let request = PasskeyAssertionRequest(credentialRequest) {
            present { $0.beginPasskeyAssertion(request, target: target) }
        } else if let password = identity as? ASPasswordCredentialIdentity {
            begin(.password, [password.serviceIdentifier], target: target)
        } else if let code = identity as? ASOneTimeCodeCredentialIdentity {
            begin(.oneTimeCode, [code.serviceIdentifier], target: target)
        } else {
            cancel(.failed)
        }
    }

    private func begin(_ mode: AutoFillMode, _ services: [ASCredentialServiceIdentifier],
                       target: CredentialRecordID? = nil) {
        present {
            $0.begin(mode: mode, services: services.map {
                AutoFillService(identifier: $0.identifier, isURL: $0.type == .URL)
            }, target: target)
        }
    }

    private func present(_ start: (AutoFillModel) -> Void) {
        _ = hardenProcess()
        model?.lock()
        host?.willMove(toParent: nil)
        host?.view.removeFromSuperview()
        host?.removeFromParent()
        let index = PhoneAutoFillIndex().read()
        // The copies this extension keeps are its own: those of forgotten databases go here.
        let cloud = CloudStorage()
        cloud?.keepOnly(index.items.compactMap { $0.shared?.cloud })
        let model = AutoFillModel(index: index, quickUnlock: SecureEnclaveQuickUnlockStore(), cloud: cloud)
        self.model = model
        model.onCancel = { [weak self] in self?.cancel(.userCanceled) }
        model.onFail = { [weak self] failure in
            self?.cancel(failure == .excludedCredential ? .matchedExcludedCredential : .failed)
        }
        model.onComplete = { [weak self] result in
            guard let self else { return }
            switch result {
            case .password(let user, let password):
                extensionContext.completeRequest(withSelectedCredential:
                    ASPasswordCredential(user: user, password: password), completionHandler: nil)
            case .oneTimeCode(let code):
                extensionContext.completeOneTimeCodeRequest(
                    using: ASOneTimeCodeCredential(code: code), completionHandler: nil)
            case .passkeyAssertion(let relyingParty, let clientDataHash, let assertion):
                extensionContext.completeAssertionRequest(
                    using: ASPasskeyAssertionCredential(
                        relyingParty: relyingParty, clientDataHash: clientDataHash, assertion: assertion),
                    completionHandler: nil)
            case .passkeyRegistration(let relyingParty, let clientDataHash, let registration, let identity):
                extensionContext.completeRegistrationRequest(
                    using: ASPasskeyRegistrationCredential(
                        relyingParty: relyingParty, clientDataHash: clientDataHash, registration: registration),
                    completionHandler: nil)
                ExtensionIdentityStore.add(identity) { PhoneAutoFillIndex.identitiesAllowed() }
            case .passwordSaved(let identity):
                if #available(iOS 26.2, *) {
                    extensionContext.completeSavePasswordRequest(completionHandler: nil)
                }
                if let identity {
                    ExtensionIdentityStore.add(identity) { PhoneAutoFillIndex.identitiesAllowed() }
                }
            }
        }
        start(model)
        let child = UIHostingController(rootView: AutoFillView(model: model))
        host = child
        addChild(child)
        child.view.frame = view.bounds
        child.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(child.view)
        child.didMove(toParent: self)
    }

    private func cancel(_ code: ASExtensionError.Code) {
        model?.lock()
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain, code: code.rawValue))
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        model?.lock()
    }
}
