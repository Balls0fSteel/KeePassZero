import { api } from './platform.js';
// Optional host access is granted per host (Chrome patterns include all ports).
// No static content scripts. Denying access leaves ordinary WebAuthn alone.
export function site(url) {
  try {
    const u = new URL(url);
    if (u.protocol === 'https:' || (u.protocol === 'http:' && u.hostname === 'localhost')) {
      if (!u.username && !u.password && !u.hostname.includes('*')) return u.origin;
    }
  } catch { /* An unsupported browser tab. */ }
  return null;
}

export function pattern(origin) {
  const u = new URL(origin);
  return u.protocol + '//' + u.hostname + '/*';
}

export async function enabled(origin) {
  const match = pattern(origin);
  const scripts = await api().scripting.getRegisteredContentScripts();
  return ['MAIN', 'ISOLATED'].every(world => scripts.some(s =>
    s.world === world && s.matches.includes(match))) &&
    await api().permissions.contains({ origins: [match] });
}

export async function setEnabled(origin, on) {
  const match = pattern(origin);
  const permission = { origins: [match] };
  if (on && !await api().permissions.request(permission)) return false;
  const scripts = await api().scripting.getRegisteredContentScripts();
  const ids = scripts.filter(s => s.matches.includes(match)).map(s => s.id);
  if (ids.length) await api().scripting.unregisterContentScripts({ ids });
  if (!on) {
    await api().permissions.remove(permission);
    return false;
  }
  try {
    await api().scripting.registerContentScripts(['MAIN', 'ISOLATED'].map(world => ({
      id: 'vb-' + crypto.randomUUID(),
      matches: [match], world, runAt: 'document_start', allFrames: false,
      js: [world === 'MAIN' ? 'webauthn.js' : 'bridge.js']
    })));
  } catch (error) {
    await api().permissions.remove(permission);
    throw error;
  }
  return true;
}
