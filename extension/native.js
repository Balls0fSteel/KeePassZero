import { api, firefox } from './platform.js';
// Client of crates/browser/src/session.rs. Never forward a page's action, origin,
// pairing or message envelope. Only the extension's own code opens this port.
import './vendor/nacl-fast.js';

const host = 'org.vaultbadger.browser';
const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8', { fatal: true });
export class Problem extends Error {}

export function base64(bytes) {
  let text = '';
  for (let i = 0; i < bytes.length; i += 8192) {
    text += String.fromCharCode(...bytes.subarray(i, i + 8192));
  }
  return btoa(text);
}

function decode(text) {
  return Uint8Array.from(atob(text), c => c.charCodeAt(0));
}

export function replyNonce(nonce) {
  const next = nonce.slice();
  for (let i = 0; i < next.length; ++i) {
    if (++next[i] <= 255) break;
  }
  return base64(next);
}

export async function identity() {
  const bytes = nacl.randomBytes(32);
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  const hex = [...digest.slice(0, 16)].map(b => b.toString(16).padStart(2, '0')).join('');
  return { key: base64(bytes), fingerprint: hex.match(/..../g).join(' ') };
}

const check = ok => { if (!ok) throw new Problem('protocol'); };
const errors = new Map([[1, 'locked'], [8, 'site'], [5, 'unpaired'], [15, 'denied']]);

// Exactly one pending request per channel. A cancelled operation drops the
// native port so a late answer cannot be delivered to a later request.
export class Channel {
  #port;
  #session;
  #peer;
  #pending;
  #client = base64(nacl.randomBytes(24));
  #closed = false;
  onState = () => {};

  close(reason = 'offline') {
    if (this.#closed) return;
    this.#closed = true;
    this.#pending?.reject(new Problem(reason));
    this.#session?.secretKey.fill(0);
    this.#port?.disconnect();
    this.onState(reason);
  }

  async #send(action, nonce, fields) {
    check(!this.#pending && !this.#closed);
    const timer = setTimeout(() => this.close('timeout'), 125000);
    try {
      const reply = await new Promise((resolve, reject) => {
        this.#pending = { resolve, reject };
        this.#port.postMessage({ action, clientID: this.#client, nonce: base64(nonce), ...fields });
      });
      check(reply.action === action && reply.nonce === replyNonce(nonce));
      if (reply.errorCode) throw new Problem(errors.get(reply.errorCode) ?? 'refused');
      return reply;
    } finally {
      clearTimeout(timer);
      this.#pending = null;
    }
  }

  async open() {
    check(!this.#port && !this.#closed);
    const port = this.#port = api().runtime.connectNative(host);
    port.onDisconnect.addListener(() => {
      const detail = port.error?.message ?? api().runtime.lastError?.message ?? '';
      this.close(/not found|forbidden|not registered/i.test(detail) ? 'host' : 'offline');
    });
    port.onMessage.addListener(reply => {
      if (reply?.action === 'database-locked' || reply?.action === 'database-unlocked') {
        this.onState(reply.action);
      } else if (this.#pending) {
        this.#pending.resolve(reply);
      } else {
        this.close('protocol');
      }
    });
    this.#session = nacl.box.keyPair();
    const publicKey = base64(this.#session.publicKey);
    const reply = await this.#send('change-public-keys', nacl.randomBytes(24), { publicKey });
    check(reply.success === 'true');
    this.#peer = decode(reply.publicKey);
    check(this.#peer.length === 32);
  }

  async request(action, data = {}, triggerUnlock = false) {
    check(!this.#closed && this.#peer);
    const nonce = nacl.randomBytes(24);
    const plain = encoder.encode(JSON.stringify({ ...data, action }));
    const message = base64(nacl.box(plain, nonce, this.#peer, this.#session.secretKey));
    plain.fill(0);
    const reply = await this.#send(action, nonce, { message, triggerUnlock: String(triggerUnlock) });
    const body = nacl.box.open(decode(reply.message), decode(reply.nonce), this.#peer, this.#session.secretKey);
    check(body);
    try {
      const result = JSON.parse(decoder.decode(body));
      check(result.nonce === reply.nonce && result.success === 'true');
      return result;
    } finally {
      body.fill(0);
    }
  }

  async database(triggerUnlock = false) {
    const { hash } = await this.request('get-databasehash', {}, triggerUnlock);
    check(/^[0-9a-f]{64}$/.test(hash));
    return hash;
  }

  async pair(key) {
    const { id, hash } = await this.request('associate', {
      key: base64(this.#session.publicKey), idKey: key
    });
    check(typeof id === 'string' && id.length > 0 && /^[0-9a-f]{64}$/.test(hash));
    await remember(hash, { id, key });
    return hash;
  }

  async verify(hash) {
    const record = await pairing(hash);
    if (!record) throw new Problem('unpaired');
    const result = await this.request('test-associate', record);
    check(result.id === record.id && result.hash === hash);
    return record;
  }
}

// The pairing token is a bearer credential. Limit access to extension pages
// and the worker before writing it. Never persist login or passkey responses.
async function token(method, key, value) {
  if (!firefox) {
    const area = api().storage.local;
    await area.setAccessLevel({ accessLevel: 'TRUSTED_CONTEXTS' });
    if (method === 'put') return area.set({ [key]: value });
    if (method === 'delete') return area.remove(key);
    return (await area.get(key))[key];
  }
  // Firefox lacks setAccessLevel. Its extension-origin IndexedDB is
  // inaccessible to site content scripts. Wait for writes to commit.
  await wrappingKey();
  return new Promise((resolve, reject) => {
    const failed = () => reject(new Problem('storage'));
    const open = indexedDB.open('vaultbadger', 1);
    open.onerror = failed;
    open.onsuccess = () => {
      const db = open.result;
      try {
        const tx = db.transaction('keys', method === 'get' ? 'readonly' : 'readwrite');
        const store = tx.objectStore('keys');
        const request = method === 'put' ? store.put(value, key) : store[method](key);
        tx.oncomplete = () => resolve(request.result);
        tx.onabort = failed;
      } catch {
        failed();
      } finally {
        db.close();
      }
    };
  });
}

// The wrapping key never goes into storage.local or a message. The first
// IndexedDB upgrade serializes creation across panels and worker restarts.
// Someone controlling the entire profile could still use the key.
let keyPromise;
async function openKey() {
  const fresh = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('vaultbadger', 1);
    request.onerror = () => reject(new Problem('storage'));
    request.onupgradeneeded = () => request.result.createObjectStore('keys').add(fresh, 'pairing');
    request.onsuccess = () => {
      const db = request.result;
      try {
        const get = db.transaction('keys').objectStore('keys').get('pairing');
        get.onsuccess = () => get.result ? resolve(get.result) : reject(new Problem('storage'));
        get.onerror = () => reject(new Problem('storage'));
      } catch {
        reject(new Problem('storage'));
      } finally {
        db.close();
      }
    };
  });
}

function wrappingKey() {
  return keyPromise ??= openKey().catch(e => { keyPromise = undefined; throw e; });
}

async function remember(hash, record) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const plain = encoder.encode(JSON.stringify(record));
  try {
    const cipher = await crypto.subtle.encrypt(
      { name: 'AES-GCM', iv, additionalData: encoder.encode(hash) }, await wrappingKey(), plain);
    await token('put', 'pair.' + hash, { iv: base64(iv), data: base64(new Uint8Array(cipher)) });
  } finally {
    plain.fill(0);
  }
}

export async function pairing(hash) {
  const key = 'pair.' + hash;
  const sealed = await token('get', key);
  if (!sealed) return;
  const wrapping = await wrappingKey();
  let bytes;
  try {
    bytes = new Uint8Array(await crypto.subtle.decrypt(
      { name: 'AES-GCM', iv: decode(sealed.iv), additionalData: encoder.encode(hash) },
      wrapping, decode(sealed.data)));
    return JSON.parse(decoder.decode(bytes));
  } catch {
    throw new Problem('unpaired');
  } finally {
    bytes?.fill(0);
  }
}

export async function forget(hash) {
  await token('delete', 'pair.' + hash);
}
