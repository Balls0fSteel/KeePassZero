import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';

globalThis.nacl = createRequire(import.meta.url)('../../extension/vendor/nacl-fast.js');
let storedKey;
globalThis.indexedDB = {
  open() {
    const request = { result: {
      createObjectStore() { return { add(k) { storedKey = structuredClone(k); } }; },
      transaction() { return { objectStore() { return { get() {
        const query = { result: structuredClone(storedKey) };
        queueMicrotask(() => query.onsuccess());
        return query;
      } }; } }; },
      close() {}
    } };
    queueMicrotask(() => {
      if (!storedKey) request.onupgradeneeded();
      request.onsuccess();
    });
    return request;
  }
};
const { Channel, identity, replyNonce, pairing, forget } = await import('../../extension/native.js');
const read = path => readFileSync(new URL('../../' + path, import.meta.url));
const sha = data => createHash('sha256').update(data).digest('hex');
const bin = s => new Uint8Array(Buffer.from(s, 'base64'));
const b64 = b => Buffer.from(b).toString('base64');
const hash = 'a'.repeat(64);

test('unpacked ID matches the dedicated desktop allowlist and the library is pinned', () => {
  const manifest = JSON.parse(read('extension/manifest.json'));
  const id = sha(bin(manifest.key)).slice(0, 32).replace(/./g,
    digit => String.fromCharCode(97 + parseInt(digit, 16)));
  const rust = read('crates/ffi/src/desktop/browser_manifest.rs').toString();
  assert.ok(rust.includes(`VAULTBADGER_ORIGIN: &str = "chrome-extension://${id}/"`));
  assert.deepEqual(manifest.permissions.sort(), ['activeTab', 'nativeMessaging', 'scripting', 'storage']);
  assert.equal(manifest.content_scripts, undefined);
  assert.equal(manifest.host_permissions, undefined);
  assert.equal(sha(read('extension/vendor/nacl-fast.js')),
    '6bcd37a3b20dce913f82d4b23e4e2b661058b4b953df8a3f8c45d56ac4f72447');
});

test('reply nonce carries in little endian without overwriting the request', () => {
  const bytes = Uint8Array.of(255,255,1,4);
  assert.deepEqual(bin(replyNonce(bytes)), Uint8Array.of(0,0,2,4));
  assert.equal(bytes[0], 255);
  assert.deepEqual(bin(replyNonce(new Uint8Array(24).fill(255))), new Uint8Array(24));
});

// A local peer exercises the same framed JSON the runtime port hands to the extension.
function peer(alter = () => {}) {
  const keys = nacl.box.keyPair();
  const records = new Map();
  let deliver, remote, trusted = false;
  globalThis.chrome = {
    storage: { local: {
      setAccessLevel({accessLevel}) { trusted = accessLevel === 'TRUSTED_CONTEXTS'; },
      set(obj) {
        assert.ok(trusted);
        for (const [k,v] of Object.entries(obj)) records.set(k,v);
      },
      remove(k) { records.delete(k); },
      get(k) { return { [k]: records.get(k) }; }
    }},
    runtime: { connectNative(host) {
      assert.equal(host, 'org.vaultbadger.browser');
      return {
        onMessage: { addListener(fn) { deliver = fn; } },
        onDisconnect: { addListener() {} }, disconnect() {},
        postMessage({ action, nonce, publicKey, message }) {
          const reply = { action, nonce: replyNonce(bin(nonce)) };
          if (action === 'change-public-keys') {
            remote = bin(publicKey);
            return deliver({ ...reply, success: 'true', publicKey: b64(keys.publicKey) });
          }
          const clear = nacl.box.open(bin(message), bin(nonce), remote, keys.secretKey);
          assert.equal(JSON.parse(new TextDecoder().decode(clear)).action, action);
          const data = { nonce: reply.nonce, success: 'true', hash, id: 'test' };
          alter(reply, data);
          if (!reply.errorCode) {
            reply.message = b64(nacl.box(Buffer.from(JSON.stringify(data)), bin(reply.nonce), remote, keys.secretKey));
          }
          deliver(reply);
        }
      };
    }}
  };
  return records;
}

test('fingerprint, per-database storage, association verification and forgetting', async () => {
  const records = peer();
  const channel = new Channel();
  await channel.open();
  assert.equal(await channel.database(), hash);
  const { key, fingerprint } = await identity();
  assert.ok(sha(bin(key)).startsWith(fingerprint.replaceAll(' ', '')));
  await channel.pair(key);
  assert.equal(records.size, 1);
  assert.equal(storedKey.extractable, false);
  const sealed = records.get('pair.' + hash);
  assert.deepEqual(Object.keys(sealed).sort(), ['data', 'iv']);
  assert.ok(!JSON.stringify(sealed).includes(key));
  assert.ok((await channel.verify(hash)).key === key);
  assert.equal(await pairing('b'.repeat(64)), undefined);
  records.set('pair.' + 'b'.repeat(64), sealed);
  await assert.rejects(pairing('b'.repeat(64)), /unpaired/);
  records.set('pair.' + hash, { ...sealed, data: 'AAAA' });
  await assert.rejects(pairing(hash), /unpaired/);
  await forget(hash);
  await assert.rejects(channel.verify(hash), /unpaired/);
  channel.close();
});

for (const [name, change, error] of [
  ['wrong action', r => r.action = 'set-login', 'protocol'],
  ['wrong outer nonce', r => r.nonce = b64(new Uint8Array(24)), 'protocol'],
  ['wrong inner nonce', (_,d) => d.nonce = '', 'protocol'],
  ['invalid database hash', (_,d) => d.hash = 'short', 'protocol'],
  ['denied', r => r.errorCode = 15, 'denied'],
  ['locked', r => r.errorCode = 1, 'locked'],
  ['revoked', r => r.errorCode = 5, 'unpaired']
]) {
  test('refuse ' + name, async () => {
    peer(change);
    const channel = new Channel();
    await channel.open();
    await assert.rejects(channel.database(), {message: error});
    channel.close();
  });
}
