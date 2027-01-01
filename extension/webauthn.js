// Page world, only on opted-in sites. Convert between WebAuthn BufferSource
// fields and JSON. No extension APIs, pairing material or vault data here.
(() => {
  if (window !== top || !isSecureContext || !navigator.credentials || !window.PublicKeyCredential) return;

  function encode(value) {
    const bytes = ArrayBuffer.isView(value)
      ? new Uint8Array(value.buffer, value.byteOffset, value.byteLength)
      : value instanceof ArrayBuffer ? new Uint8Array(value) : null;
    if (!bytes || bytes.length > 65536) throw new TypeError('Invalid WebAuthn data');
    let text = '';
    for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
    return btoa(text).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
  }

  function decode(text) {
    if (text == null) return null;
    return Uint8Array.from(atob(text.replaceAll('-', '+').replaceAll('_', '/')), c => c.charCodeAt(0)).buffer;
  }

  function options(input) {
    const result = { ...input, challenge: encode(input.challenge) };
    if (input.user) result.user = { ...input.user, id: encode(input.user.id) };
    for (const field of ['allowCredentials', 'excludeCredentials']) {
      if (field in input) {
        result[field] = Array.from(input[field], item => ({ ...item, id: encode(item.id) }));
      }
    }
    return result;
  }

  function credential(json) {
    const r = json.response;
    const response = r.attestationObject ? Object.setPrototypeOf({
      clientDataJSON: decode(r.clientDataJSON), attestationObject: decode(r.attestationObject),
      getAuthenticatorData: () => decode(r.authenticatorData),
      getPublicKey: () => decode(r.publicKey), getPublicKeyAlgorithm: () => r.publicKeyAlgorithm,
      getTransports: () => [...r.transports]
    }, AuthenticatorAttestationResponse.prototype) : Object.setPrototypeOf({
      clientDataJSON: decode(r.clientDataJSON), authenticatorData: decode(r.authenticatorData),
      signature: decode(r.signature), userHandle: decode(r.userHandle)
    }, AuthenticatorAssertionResponse.prototype);
    return Object.setPrototypeOf({
      type: 'public-key', id: json.id, rawId: decode(json.rawId), response,
      authenticatorAttachment: json.authenticatorAttachment,
      getClientExtensionResults: () => structuredClone(json.clientExtensionResults),
      toJSON: () => structuredClone(json)
    }, PublicKeyCredential.prototype);
  }

  function perform(operation, request) {
    const { signal } = request;
    if (signal?.aborted) return Promise.reject(signal.reason);
    const publicKey = options(request.publicKey);
    const id = crypto.randomUUID();
    return new Promise((resolve, reject) => {
      const timer = setTimeout(abort, Math.min(120000, publicKey.timeout ?? 120000));
      function cleanup() {
        clearTimeout(timer);
        removeEventListener('message', receive);
        signal?.removeEventListener('abort', abort);
      }
      function abort() {
        cleanup();
        postMessage({ source: 'vaultbadger-request', operation: 'cancel', id }, location.origin);
        reject(signal?.reason ?? new DOMException('Request cancelled', 'NotAllowedError'));
      }
      function receive(event) {
        if (event.source !== window || event.origin !== location.origin ||
            event.data?.source !== 'vaultbadger-reply' || event.data.id !== id) return;
        cleanup();
        try {
          if (!event.data.credential) throw new Error();
          resolve(credential(event.data.credential));
        } catch {
          reject(new DOMException('VaultBadger could not complete the request', 'NotAllowedError'));
        }
      }
      addEventListener('message', receive);
      signal?.addEventListener('abort', abort, { once: true });
      postMessage({ source: 'vaultbadger-request', operation, id, publicKey }, location.origin);
    });
  }

  for (const operation of ['get', 'create']) {
    const original = navigator.credentials[operation].bind(navigator.credentials);
    navigator.credentials[operation] = async request => {
      const pk = request?.publicKey;
      // Leave conditional UI, roaming keys and unsupported extension protocols
      // with the browser. Never start a second ceremony after a refusal.
      if (!pk || request.mediation === 'conditional' || request.mediation === 'silent' ||
          request.password || request.identity || request.otp ||
          pk.authenticatorSelection?.authenticatorAttachment === 'cross-platform' ||
          Object.keys(pk.extensions ?? {}).some(key => key !== 'credProps')) {
        return original(request);
      }
      return perform(operation, request);
    };
  }
})();
