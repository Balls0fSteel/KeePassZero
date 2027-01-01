import test from 'node:test';
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { enabled, pattern, setEnabled, site } from '../../extension/sites.js';

globalThis.nacl = createRequire(import.meta.url)('../../extension/vendor/nacl-fast.js');
let connect, granted, scripts = [];
const origin = 'https://test.example:8443';
globalThis.chrome = {
  action: { onClicked: { addListener() {} } },
  runtime: {
    id: 'self',
    onConnect: { addListener(fn) { connect = fn; } }
  },
  permissions: {
    request({origins}) { granted = origins[0]; return true; },
    contains({origins}) { return origins[0] === granted; },
    remove() { granted = undefined; }
  },
  scripting: {
    getRegisteredContentScripts() { return scripts; },
    registerContentScripts(items) { scripts.push(...items); },
    unregisterContentScripts({ids}) { scripts = scripts.filter(s => !ids.includes(s.id)); }
  }
};
const { caller } = await import('../../extension/worker.js');
const sender = {
  id: 'self', frameId: 0, documentId: 'one', documentLifecycle: 'active',
  origin, url: origin + '/login', tab: { id: 1, active: true, url: origin + '/login' }
};

test('HTTPS or loopback trial only, no wildcard or embedded credentials', () => {
  for (const bad of ['about:blank', 'chrome://settings', 'http://test.example', 'https://*.example',
    'https://user@example.com', 'http://localhost.example', 'blob:https://test.example/id']) {
    assert.equal(site(bad), null);
  }
  assert.equal(site('http://localhost:17342/test'), 'http://localhost:17342');
  assert.equal(site(origin + '/login#test'), origin);
  assert.equal(pattern(origin), 'https://test.example/*');
});

test('passkeys require a matching active top-level document and a browser-supplied origin', () => {
  assert.equal(caller(sender), origin);
  for (const change of [{ id: 'other' }, { origin: 'null' }, { frameId: 3 },
    { documentId: null }, { documentLifecycle: 'cached' }, { url: 'https://other.example' },
    { tab: { ...sender.tab, active: false } }, { tab: { ...sender.tab, incognito: true } },
    { tab: { ...sender.tab, url: 'https://test.example/' } }]) {
    assert.equal(caller({ ...sender, ...change }), null);
  }
});

test('register only both top-level scripts for the chosen host and honor revocation', async () => {
  assert.equal(await enabled(origin), false);
  assert.equal(await setEnabled(origin, true), true);
  assert.equal(await enabled(origin), true);
  assert.equal(await enabled('https://sub.test.example'), false);
  assert.equal(scripts.length, 2);
  assert.ok(scripts.every(s => !s.allFrames && s.runAt === 'document_start'));
  granted = undefined;
  assert.equal(await enabled(origin), false);
  await setEnabled(origin, false);
  assert.equal(scripts.length, 0);
});

test('page messages cannot dispatch arbitrary desktop commands', async () => {
  let opened = false, receive;
  chrome.runtime.connectNative = () => { opened = true; throw Error(); };
  await setEnabled(origin, true);
  await new Promise(resolve => {
    connect({ name: 'passkey', sender, disconnect: resolve, onDisconnect: { addListener() {} },
      onMessage: { addListener(fn) { receive = fn; }, removeListener() {} } });
    receive({ operation: 'get-logins', action: 'get', publicKey: {} });
  });
  assert.equal(opened, false);
});
