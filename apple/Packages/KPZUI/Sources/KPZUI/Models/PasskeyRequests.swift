// The system's passkey requests and answers in the terms of `AutoFillModel`, shared by the
// Mac and the iPhone AutoFill extension.

import AuthenticationServices
import KPZCore

extension PasskeyAssertionRequest {
    /// A sign-in where the user picks from a list.
    public init(_ parameters: ASPasskeyCredentialRequestParameters) {
        self.init(
            relyingParty: parameters.relyingPartyIdentifier,
            clientDataHash: parameters.clientDataHash,
            allowedCredentials: parameters.allowedCredentials)
    }

    /// A sign-in with the one passkey the system offered: only that one may answer. Nil when
    /// the request is not for a passkey.
    public init?(_ request: any ASCredentialRequest) {
        guard let request = request as? ASPasskeyCredentialRequest,
            let identity = request.credentialIdentity as? ASPasskeyCredentialIdentity
        else { return nil }
        self.init(
            relyingParty: identity.relyingPartyIdentifier, clientDataHash: request.clientDataHash,
            allowedCredentials: [identity.credentialID])
    }
}

extension PasskeyRegistrationRequest {
    /// Nil when the request is not for a passkey.
    public init?(_ request: any ASCredentialRequest) {
        guard let request = request as? ASPasskeyCredentialRequest,
            let identity = request.credentialIdentity as? ASPasskeyCredentialIdentity
        else { return nil }
        self.init(
            relyingParty: identity.relyingPartyIdentifier, userName: identity.userName,
            userHandle: identity.userHandle, clientDataHash: request.clientDataHash,
            supportedAlgorithms: request.supportedAlgorithms.map { Int($0.rawValue) },
            excludedCredentials: (request.excludedCredentials ?? []).map(\.credentialID))
    }
}

extension ASPasskeyAssertionCredential {
    public convenience init(relyingParty: String, clientDataHash: Data, assertion: PasskeyAssertion) {
        self.init(
            userHandle: assertion.userHandle, relyingParty: relyingParty,
            signature: assertion.signature, clientDataHash: clientDataHash,
            authenticatorData: assertion.authenticatorData, credentialID: assertion.credentialId)
    }
}

extension ASPasskeyRegistrationCredential {
    public convenience init(
        relyingParty: String, clientDataHash: Data, registration: PasskeyRegistration
    ) {
        self.init(
            relyingParty: relyingParty, clientDataHash: clientDataHash,
            credentialID: registration.credentialId,
            attestationObject: registration.attestationObject)
    }
}
