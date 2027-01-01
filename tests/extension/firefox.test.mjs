import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

globalThis.nacl = createRequire(import.meta.url)('../../extension/vendor/nacl-fast.js');
const origin = 'https://login.example';
const sender = {
  id: 'addon', frameId: 0, documentId: 'original', url: origin + '/', origin,
  tab: { id: 2, url: origin + '/', active: true, incognito: false }
};
let connect, injected;
globalThis.browser = {
  action: { onClicked: { addListener() {} } },
  runtime: {
    id: 'addon', getManifest: () => ({ browser_specific_settings: { gecko: {} } }),
    onConnect: { addListener(fn) { connect = fn; } }
  },
  permissions: { contains: () => true },
  scripting: {
    getRegisteredContentScripts: () => ['MAIN', 'ISOLATED'].map(world =>
      ({ world, matches: [origin + '/*'] })),
    executeScript: ({target}) => {
      injected = target;
      return [{ frameId: 0, documentId: 'replacement', result: origin }];
    }
  }
};
const { caller } = await import('../../extension/worker.js');

test('Gecko requires a known top-level document and matching origins without documentLifecycle', () => {
  assert.equal(caller(sender), origin);
  for (const change of [{ documentLifecycle: 'cached' }, { documentId: undefined },
    { origin: 'null' }, { frameId: 1 }, { id: 'other' }, { tab: { ...sender.tab, incognito: true } }]) {
    assert.equal(caller({ ...sender, ...change }), null);
  }
});

test('Firefox rechecks the exact document before opening the native port', async () => {
  let opened = false;
  browser.runtime.connectNative = () => { opened = true; throw Error(); };
  await new Promise(resolve => {
    connect({ name: 'passkey', sender, disconnect: resolve, onDisconnect: { addListener() {} },
      onMessage: { addListener(fn) { fn({ operation: 'get', publicKey: {} }); }, removeListener() {} } });
  });
  assert.deepEqual(injected, { tabId: 2, documentIds: ['original'] });
  assert.equal(opened, false);
});
