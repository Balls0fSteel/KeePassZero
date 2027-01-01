import { api } from './platform.js';
import { Channel, Problem, identity, forget } from './native.js';
import { enabled, setEnabled, site } from './sites.js';
import { fields } from './fields.js';

const $ = id => document.getElementById(id);
const tabId = Number(location.hash.slice(1));
let channel, database, documentId, origin, busy = false, accounts = [];
const messages = {
  host: 'In VaultBadger, open Browser integration and passkeys. Register the VaultBadger connection for this browser.',
  offline: 'Open VaultBadger and turn on Browser support in Settings. Register this browser, then try again.',
  protocol: 'Unexpected response. Check that the desktop app and extension are up to date.',
  locked: 'Unlock your database in VaultBadger, then try again.',
  unpaired: 'Pair to share the site and login fields with the local app when you fill or save. This profile will keep an encrypted pairing token. Compare fingerprints before approving.',
  storage: 'Browser storage is unavailable. Reopen the extension in a regular profile.',
  denied: 'Request declined. Nothing was filled.',
  changed: 'The page changed. Open VaultBadger again from the tab you want to use.',
  field: 'Choose a visible password field on the page and try again.',
  destination: 'This form may submit to a different site. VaultBadger left it alone.',
  empty: 'Enter the login and password on the page before saving.',
  code: 'No single one-time code field found on this page.',
  timeout: 'The request timed out. Check VaultBadger and try again.',
  refused: 'Could not complete the request. Check the desktop app and try again.'
};

function notice(text = '', error = false) {
  $('notice').textContent = text;
  $('notice').classList.toggle('error', error);
}

function clearAccounts() {
  accounts = [];
  $('account').replaceChildren();
  $('accounts').hidden = $('update').hidden = $('code').hidden = true;
}

function status(kind) {
  const ready = kind === 'ready';
  if (!ready) clearAccounts();
  $('connection').classList.toggle('ready', ready);
  $('state').textContent = ({
    ready: 'Connected · Database paired', host: 'Connection missing',
    locked: 'Database locked', unpaired: 'Pair this database',
    connecting: 'Connecting…', 'database-unlocked': 'Database available'
  })[kind] ?? 'Connection unavailable';
  $('help').hidden = ready;
  $('help').textContent = kind === 'database-unlocked' ? 'Reconnect to check the open database.' :
    kind === 'connecting' ? 'Checking the desktop app.' : messages[kind] ?? messages.offline;
  $('pair').hidden = kind !== 'unpaired';
  $('retry').hidden = ready || kind === 'unpaired' || kind === 'connecting';
  $('manage').hidden = !ready;
  $('actions').hidden = !ready && !$('passkeys').checked;
  $('pass').hidden = !origin || (!ready && !$('passkeys').checked);
  $('tools').hidden = !origin || !ready;
  $('site').textContent = origin ?? 'Open an HTTPS page to fill or save logins.';
  $('fingerprint').hidden = true;
}

async function capture() {
  // Obtain the document ID from the browser. Pin all later injections to
  // that ID, even across a same-origin navigation in the original tab.
  try {
    const [frame] = await api().scripting.executeScript({
      target: { tabId }, func: () => location.origin
    });
    origin = site(frame.result);
    documentId = frame.documentId;
    if (origin && documentId) $('passkeys').checked = await enabled(origin);
    else origin = null;
  } catch { origin = null; }
}

async function form(mode, values = {}) {
  try {
    if (origin && documentId && (await api().tabs.get(tabId)).active) {
      const [injection] = await api().scripting.executeScript({
        target: { tabId, documentIds: [documentId] }, func: fields, args: [origin, mode, values]
      });
      if (injection.result?.error) throw new Problem(injection.result.error);
      if (injection.result) return injection.result;
    }
  } catch (e) {
    if (e instanceof Problem) throw e;
  }
  throw new Problem('changed');
}

async function connect(triggerUnlock = true) {
  if (channel) {
    channel.onState = () => {};
    channel.close();
  }
  status('connecting');
  channel = new Channel();
  channel.onState = reason => {
    if (busy) return;
    notice();
    status(reason === 'database-locked' ? 'locked' : reason);
  };
  await channel.open();
  database = await channel.database(triggerUnlock);
  await channel.verify(database);
  status('ready');
}

async function paired() {
  if (database !== await channel.database()) throw new Problem('changedDatabase');
  return channel.verify(database);
}

async function pair() {
  const { key, fingerprint } = await identity();
  $('fingerprint').textContent = fingerprint;
  $('fingerprint').hidden = false;
  notice('Choose Pair in VaultBadger if the fingerprints match.');
  if (database !== await channel.database()) throw new Problem('changedDatabase');
  if (database !== await channel.pair(key)) throw new Problem('changedDatabase');
  await channel.verify(database);
  status('ready');
  notice('Paired. The desktop app manages approvals.');
}

function selection() {
  return accounts[$('account').selectedIndex];
}

function select() {
  $('code').hidden = !selection()?.hasCode;
  $('update').hidden = !selection();
}

async function lookup(fill) {
  const record = await paired();
  const chosen = selection()?.uuid;
  const { entries, hash } = await channel.request('get-logins', { url: origin, keys: [record] });
  if (hash !== database) throw new Problem('changedDatabase');
  clearAccounts();
  if (!entries.length) return notice('No matching login. Enter one on the page and choose Save new login.');
  // Retain labels and IDs only. Recheck access and fetch again for later clicks.
  accounts = entries.map(({ uuid, login, name, totp }) => ({ uuid, login, name, hasCode: !!totp }));
  for (const { login, name } of accounts) {
    const label = login && name && name !== login ? login + ' · ' + name : login || name;
    $('account').add(new Option(label || 'Unnamed login'));
  }
  $('accounts').hidden = false;
  if (chosen) $('account').selectedIndex = accounts.findIndex(a => a.uuid === chosen);
  if (!chosen && accounts.length > 1) $('account').selectedIndex = -1;
  select();
  if (!selection()) return notice('Choose an account to continue.');
  if (!fill) return notice('Account selected. Choose what to fill or update.');
  const { login, password } = entries[$('account').selectedIndex];
  await form('fill', { login, password });
  notice('Login filled. Review the page before signing in.');
}

async function save(update) {
  const target = update && selection();
  if (update && !target) return;
  const { id } = await paired();
  const data = await form('read', { update });
  if (target && !confirm('Update the selected login with the values currently on this page?')) return notice();
  const result = await channel.request('set-login', {
    url: origin, id, login: data.login ?? target.login, password: data.password, uuid: target?.uuid ?? ''
  });
  if (result.hash !== database) throw new Problem('changedDatabase');
  clearAccounts();
  notice('Accepted. Check VaultBadger for the save result.');
}

async function run(action) {
  if (busy) return;
  busy = true;
  notice('Check VaultBadger for an approval request.');
  const controls = document.querySelectorAll('button,select,input');
  controls.forEach(el => { el.disabled = true; });
  try {
    await action();
  } catch (e) {
    const reason = e instanceof Problem ? e.message : 'refused';
    if (['locked', 'unpaired', 'host', 'offline', 'protocol', 'timeout', 'changedDatabase'].includes(reason)) {
      status(reason);
      notice(reason === 'changedDatabase' ? 'The open database changed. Reconnect.' : '', true);
    } else {
      notice(messages[reason] ?? messages.refused, true);
    }
  } finally {
    busy = false;
    controls.forEach(el => { el.disabled = false; });
  }
}

for (const id of ['refresh', 'retry']) $(id).onclick = () => run(async () => { await connect(); notice(); });
$('pair').onclick = () => run(pair);
$('fill').onclick = () => run(() => lookup(true));
$('find').onclick = () => run(() => lookup(false));
$('account').onchange = () => { select(); notice(); };
$('save').onclick = () => run(() => save(false));
$('update').onclick = () => run(() => save(true));
$('generate').onclick = () => run(async () => {
  await paired();
  const { password } = await channel.request('generate-password');
  await form('generate', { password });
  notice('Password filled. Save it before leaving this page.');
});
$('code').onclick = () => run(async () => {
  await paired();
  const { totp } = await channel.request('get-totp', { uuid: selection().uuid, url: origin });
  await form('code', { totp });
  notice('One-time code filled.');
});
$('lock').onclick = () => run(async () => {
  await paired();
  await channel.request('lock-database');
  status('locked');
  notice();
});
$('forget').onclick = () => run(async () => {
  if (!confirm('Forget this pairing in this browser? Revoke it separately in VaultBadger.')) return notice();
  await forget(database);
  status('unpaired');
  notice('Revoke the old pairing in Browser integration and passkeys.');
});
$('passkeys').onchange = () => run(async () => {
  try {
    const on = await setEnabled(origin, $('passkeys').checked);
    $('passkeys').checked = on;
    notice(on ? 'Enabled. Reload the page before using a passkey.' : 'Off. Reload to use browser passkeys.');
  } finally {
    $('passkeys').checked = await enabled(origin);
    if (!$('passkeys').checked && $('manage').hidden) $('actions').hidden = $('pass').hidden = true;
  }
});
addEventListener('pagehide', () => channel?.close());
api().tabs.onRemoved.addListener(id => { if (id === tabId) window.close(); });
run(async () => {
  await capture();
  await connect(false);
  notice();
});
