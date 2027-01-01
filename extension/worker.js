import { api, firefox } from './platform.js';
import { Channel, pairing } from './native.js';
import { enabled, site } from './sites.js';

// An ordinary toolbar popup closes when the desktop approval window takes
// focus. Give the user a separate window bound to the tab they invoked it on.
api().action.onClicked.addListener(tab => {
  if (tab.incognito) return;
  api().windows.create({
    type: 'popup', width: 420, height: 715,
    url: api().runtime.getURL('panel.html#' + tab.id)
  }).catch(() => {});
});

export function caller(sender) {
  if (sender?.id !== api().runtime.id || sender.frameId !== 0 ||
      !sender.tab?.active || sender.tab.incognito || !sender.documentId ||
      (sender.documentLifecycle !== 'active' && !(firefox && sender.documentLifecycle === undefined))) return null;
  const origin = site(sender.url);
  return origin && origin === sender.origin && origin === site(sender.tab.url) ? origin : null;
}

const busy = new Set();
// Gecko does not report documentLifecycle. Confirm the sender is still
// the visible top document by asking Firefox to target that exact UUID.
async function current(sender, origin) {
  if (!firefox) return true;
  const [frame] = await api().scripting.executeScript({
    target: { tabId: sender.tab.id, documentIds: [sender.documentId] },
    func: () => window === top && isSecureContext && document.visibilityState === 'visible'
      ? location.origin : null
  });
  return frame?.frameId === 0 && frame.documentId === sender.documentId && frame.result === origin;
}

api().runtime.onConnect.addListener(port => {
  const origin = caller(port.sender);
  if (port.name !== 'passkey' || !origin || busy.has(port.sender.tab.id)) {
    port.disconnect();
    return;
  }
  const tabId = port.sender.tab.id;
  busy.add(tabId);
  let live = true;
  const channel = new Channel();
  function end() {
    if (!live) return;
    live = false;
    busy.delete(tabId);
    channel.close();
    port.disconnect();
  }
  const timer = setTimeout(end, 120000);
  port.onDisconnect.addListener(() => {
    void api().runtime.lastError;
    clearTimeout(timer);
    end();
  });

  async function handle({ operation, publicKey }) {
    // Treat everything supplied by the page as untrusted. Never accept
    // envelope fields, a claimed origin or a general-purpose native command.
    const action = operation === 'create' ? 'passkeys-register'
      : operation === 'get' ? 'passkeys-get' : null;
    if (!action || !publicKey || typeof publicKey !== 'object' ||
        JSON.stringify(publicKey).length > 350000 || !await enabled(origin)) return;
    if (!await current(port.sender, origin) || !live) return;
    await channel.open();
    const hash = await channel.database();
    const record = await pairing(hash);
    if (!record || !await current(port.sender, origin) || !live) return;
    const { response } = await channel.request(action, { origin, publicKey, keys: [record] });
    if (response?.type === 'public-key' && await enabled(origin) &&
        await current(port.sender, origin) && live) {
      port.postMessage({ credential: response });
    }
  }
  function once(request) {
    port.onMessage.removeListener(once);
    handle(request).catch(() => {}).finally(() => {
      clearTimeout(timer);
      end();
    });
  }
  port.onMessage.addListener(once);
});
