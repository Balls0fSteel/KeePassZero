// Runs in the isolated world of one particular top-level document. Only
// extension UI clicks reach this function. Do not monitor typing or submit.
export function fields(origin, mode, values = {}) {
  if (window !== top || location.origin !== origin || !isSecureContext ||
      document.visibilityState !== 'visible') return { error: 'changed' };

  const visible = field => field.matches('input:enabled:not([readonly])') &&
    !field.closest('[inert],[aria-hidden=true]') && field.getClientRects().length &&
    getComputedStyle(field).visibility === 'visible' && getComputedStyle(field).opacity !== '0';
  const inputs = [...document.querySelectorAll('input')].filter(visible);
  function choose(list) {
    if (list.includes(document.activeElement)) return document.activeElement;
    return list.length === 1 ? list[0] : null;
  }
  const autocomplete = (f, token) => f.autocomplete?.split(' ').includes(token);
  const passwords = inputs.filter(f => f.type === 'password');
  const wantNew = mode === 'generate' || mode === 'read';
  const preferred = passwords.filter(f => autocomplete(f, wantNew ? 'new-password' : 'current-password'));
  const password = choose(preferred.length ? preferred :
    passwords.filter(f => mode !== 'fill' || !autocomplete(f, 'new-password')));
  const otp = choose(inputs.filter(f => autocomplete(f, 'one-time-code') ||
    /^(otp|totp|one.time.code|verification.code)$/i.test(f.name || f.id)));
  const target = mode === 'code' ? otp : password;
  if (!target) return { error: mode === 'code' ? 'code' : 'field' };
  const form = target.form;
  const unsafe = () => form && (new URL(form.action, location.href).origin !== origin ||
    [...document.querySelectorAll('[formaction]')].some(el => el.form === form));
  if (unsafe()) return { error: 'destination' };

  const candidates = inputs.filter(f => f.form === form &&
    ['text', 'email', 'tel'].includes(f.type) && !autocomplete(f, 'one-time-code') &&
    (f.compareDocumentPosition(target) & Node.DOCUMENT_POSITION_FOLLOWING));
  const named = candidates.filter(f => autocomplete(f, 'username') || f.type === 'email' ||
    /^(user(name)?|login|email)$/i.test(f.name || f.id));
  const user = choose(named.length ? named : candidates.filter(f => !f.autocomplete && f.type === 'text'));
  if (mode === 'read') {
    if (!target.value || (!user?.value && !values.update)) return { error: 'empty' };
    return { login: user?.value || undefined, password: target.value };
  }

  const write = (field, value) => {
    if (field.type === 'password' && field.maxLength >= 0 && value.length > field.maxLength) return false;
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    setter.call(field, value);
    for (const type of ['input', 'change']) field.dispatchEvent(new Event(type, { bubbles: true }));
    return field.value === value;
  };
  if (mode === 'fill' && user && !write(user, values.login)) return { error: 'field' };
  if (!target.isConnected || !visible(target) || target.form !== form ||
      unsafe() ||
      (mode !== 'code' && target.type !== 'password')) return { error: 'changed' };
  return write(target, mode === 'code' ? values.totp : values.password) ? {} : { error: 'field' };
}
