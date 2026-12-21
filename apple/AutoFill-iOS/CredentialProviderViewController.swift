import AuthenticationServices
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

    override func provideCredentialWithoutUserInteraction(for credentialRequest: any ASCredentialRequest) {
        cancel(.userInteractionRequired)
    }

    override func prepareInterfaceToProvideCredential(for credentialRequest: any ASCredentialRequest) {
        let identity = credentialRequest.credentialIdentity
        let target = identity.recordIdentifier.flatMap(CredentialRecordID.init)
        if let password = identity as? ASPasswordCredentialIdentity {
            begin(.password, [password.serviceIdentifier], target: target)
        } else if let code = identity as? ASOneTimeCodeCredentialIdentity {
            begin(.oneTimeCode, [code.serviceIdentifier], target: target)
        } else {
            cancel(.failed)
        }
    }

    private func begin(_ mode: AutoFillMode, _ services: [ASCredentialServiceIdentifier],
                       target: CredentialRecordID? = nil) {
        _ = hardenProcess()
        model?.lock()
        host?.willMove(toParent: nil)
        host?.view.removeFromSuperview()
        host?.removeFromParent()
        let model = AutoFillModel(index: PhoneAutoFillIndex().read(), quickUnlock: SecureEnclaveQuickUnlockStore())
        self.model = model
        model.onCancel = { [weak self] in self?.cancel(.userCanceled) }
        model.onFail = { [weak self] _ in self?.cancel(.failed) }
        model.onComplete = { [weak self] result in
            guard let self else { return }
            switch result {
            case .password(let user, let password):
                extensionContext.completeRequest(withSelectedCredential:
                    ASPasswordCredential(user: user, password: password), completionHandler: nil)
            case .oneTimeCode(let code):
                extensionContext.completeOneTimeCodeRequest(
                    using: ASOneTimeCodeCredential(code: code), completionHandler: nil)
            default:
                cancel(.failed)
            }
        }
        model.begin(mode: mode, services: services.map {
            AutoFillService(identifier: $0.identifier, isURL: $0.type == .URL)
        }, target: target)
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
