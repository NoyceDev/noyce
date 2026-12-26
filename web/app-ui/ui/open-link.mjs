// Decides where a link opens. Pure, so it can be tested without a page.
//
// Web addresses open in Noyce's own browser pane when one can host them. Everything that has to
// leave the app (mail, sign-in and account flows, downloads) opens in the system browser, and so
// does any link when there is no pane to open it in (a plain browser tab, Android, no chat).
import { allowedBrowserUrl } from './browser-tabs.mjs';

/** Hosts whose sign-in, account and pairing pages must run in the person's own browser. */
const SIGN_IN_PATHS = /^\/(?:login|log-in|signin|sign-in|signup|sign-up|account|auth|oauth|pair|device|sso|logout)(?:\/|$)/i;
const SIGN_IN_HOSTS = new Set(['noyce.dev', 'www.noyce.dev', 'relay.noyce.dev', 'github.com', 'gitlab.com', 'accounts.google.com', 'login.microsoftonline.com']);
/** A sign-in request of any service: the person is signed in in their own browser, and some services refuse an embedded one. */
const asksToSignIn = (url) => /^(?:accounts?|auth|login|signin|sso)\./i.test(url.hostname) || (url.searchParams.has('client_id') && url.searchParams.has('redirect_uri'))
  || /\/oauth2?\/(?:authorize|auth|device)\b/i.test(url.pathname);
const DOWNLOAD_FILE = /\.(?:dmg|exe|msi|pkg|apk|aab|deb|rpm|appimage|zip|tar|tgz|gz|7z|rar|iso)$/i;

/**
 * @param {string} url
 * @param {{ pane?: boolean, external?: boolean }} [options] pane: a browser pane can open it; external: the person asked for the system browser
 * @returns {'pane' | 'external' | 'ignore'}
 */
export function linkRoute(url, options = {}) {
  let parsed;
  try { parsed = new URL(String(url).trim()); } catch { return 'ignore'; }
  if (parsed.protocol === 'mailto:' || parsed.protocol === 'tel:') return 'external';
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return 'ignore';
  if (options.external || !options.pane || !allowedBrowserUrl(parsed.href)) return 'external';
  if (SIGN_IN_HOSTS.has(parsed.hostname.toLowerCase()) && (SIGN_IN_PATHS.test(parsed.pathname) || /^\/(?:login|sessions?)\b/i.test(parsed.pathname))) return 'external';
  if (asksToSignIn(parsed)) return 'external';
  if (DOWNLOAD_FILE.test(parsed.pathname)) return 'external';
  return 'pane';
}
