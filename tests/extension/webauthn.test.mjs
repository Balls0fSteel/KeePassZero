import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

function page() {
  const events = new EventTarget();
  const window = { PublicKeyCredential: class {} };
  const messages = [];
  const credentials = { create: () => 'native', get: () => 'native' };
  const origin = 'https://test.example';
  const env = {
    window, top: window, isSecureContext: true, location: { origin }, navigator: { credentials },
    ArrayBuffer, Uint8Array, crypto, btoa, atob, DOMException, setTimeout, clearTimeout,
    AuthenticatorAssertionResponse: class {}, PublicKeyCredential: window.PublicKeyCredential,
    addEventListener: events.addEventListener.bind(events),
    removeEventListener: events.removeEventListener.bind(events),
    postMessage(data, target) { assert.equal(target, origin); messages.push(data); }
  };
  runInNewContext(readFileSync(new URL('../../extension/webauthn.js', import.meta.url), 'utf8'), env);
  return {
    credentials, messages,
    reply(id, credential, from = origin) {
      events.dispatchEvent(Object.assign(new Event('message'), {
        source: window, origin: from, data: { source: 'vaultbadger-reply', id, credential }
      }));
    }
  };
}

test('leave non-passkeys, conditional UI, roaming keys and unsupported extensions alone', async () => {
  const { credentials, messages } = page();
  assert.equal(await credentials.get({ password: true }), 'native');
  assert.equal(await credentials.get({ mediation: 'conditional', publicKey: {} }), 'native');
  assert.equal(await credentials.get({ publicKey: { extensions: { prf: {} } } }), 'native');
  assert.equal(await credentials.create({ publicKey: {
    authenticatorSelection: { authenticatorAttachment: 'cross-platform' }
  }}), 'native');
  assert.equal(messages.length, 0);
});

test('send only the requested byte range and cancel on abort', async () => {
  const { credentials, messages } = page();
  const controller = new AbortController();
  const challenge = Uint8Array.of(0, 255, 254, 1).subarray(1,3);
  const promise = credentials.create({ publicKey: {
    challenge, user: { id: Uint8Array.of(1) }, excludeCredentials: [{ id: Uint8Array.of(2) }]
  }, signal: controller.signal });
  const first = messages[0];
  assert.equal(first.operation, 'create');
  assert.equal(first.publicKey.challenge, '__4');
  assert.equal(first.publicKey.user.id, 'AQ');
  assert.equal(first.publicKey.excludeCredentials[0].id, 'Ag');
  controller.abort();
  await assert.rejects(promise, { name: 'AbortError' });
  assert.equal(messages[1].operation, 'cancel');
  assert.equal(messages[1].id, first.id);
});

test('ignore other origins and requests, and end a declined request without fallback', async () => {
  const { credentials, messages, reply } = page();
  const options = { publicKey: { challenge: Uint8Array.of(1) } };
  const promise = credentials.get(options);
  const { id } = messages[0];
  reply(id, null, 'https://another.example');
  reply('other', null);
  reply(id, { id: 'AQ', rawId: 'AQ', response: {
    signature: 'Ag', clientDataJSON: 'Aw', authenticatorData: 'BA', userHandle: null
  }});
  const result = await promise;
  assert.equal(new Uint8Array(result.response.signature)[0], 2);
  assert.equal(result.response.userHandle, null);
  const denied = credentials.get(options);
  reply(messages[1].id, null);
  await assert.rejects(denied, { name: 'NotAllowedError' });
});
