// Firefox exposes promises through browser.*. Use it only for the Gecko
// package so Chromium keeps its stricter lifecycle and storage checks.
export const firefox = !!globalThis.browser?.runtime?.getManifest().browser_specific_settings?.gecko;
export function api() {
  return firefox ? browser : chrome;
}
