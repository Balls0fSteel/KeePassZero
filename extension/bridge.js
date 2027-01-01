// Isolated world. A document-bound port is closed on navigation, abort or
// timeout. This bridge cannot ask for passwords, codes or pairing credentials.
(() => {
  if (window !== top || !isSecureContext) return;
  let current;
  function cancel() { current?.port.disconnect(); current = undefined; }
  addEventListener('pagehide', cancel);
  addEventListener('message', event => {
    const data = event.data;
    if (event.source !== window || event.origin !== location.origin ||
        data?.source !== 'vaultbadger-request' || typeof data.id !== 'string' ||
        data.id.length !== 36) return;
    const { operation, id, publicKey } = data;
    if (operation === 'cancel' && current?.id === id) return cancel();
    if (operation !== 'get' && operation !== 'create') return;
    function reply(credential = null) {
      window.postMessage({ source: 'vaultbadger-reply', id, credential }, location.origin);
    }
    if (current || document.visibilityState !== 'visible') return reply();
    try {
      const port = chrome.runtime.connect({ name: 'passkey' });
      current = { id, port };
      port.onMessage.addListener(result => {
        if (current?.port === port) {
          cancel();
          reply(result.credential);
        }
      });
      port.onDisconnect.addListener(() => {
        void chrome.runtime.lastError;
        if (current?.port === port) {
          current = undefined;
          reply();
        }
      });
      port.postMessage({ operation, publicKey });
    } catch {
      cancel();
      reply();
    }
  });
})();
