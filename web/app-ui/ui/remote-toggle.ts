// Changing this computer's Remote switch: one change at a time, and the state on screen is only
// ever what the computer confirmed. A failure keeps that state and says what to do.
import type { RemoteToggleState } from '../data/source';
import { reason } from './format';

export type RemoteTogglePatch = { enabled?: boolean; auto_on_lock?: boolean; share_all?: boolean };

/** The one Remote switch, named the same everywhere it appears (Settings, title bar, Hosts). */
export const REMOTE_SWITCH = 'Use this desktop from your phone';
/** The option under it. */
export const REMOTE_ON_LOCK = 'Turn on automatically when this computer is locked';
/** Which chats the phone shows, once Remote is on. */
export const PHONE_CHATS = 'Chats on your phone';
export const phoneChatsText = (all: boolean | null | undefined) => (all
  ? 'Your phone shows every chat, except those you turn off with Show on phone in their Overview.'
  : 'Your phone shows the chats you pick: open one and turn on Show on phone in its Overview.');
/** Where the switch lives, for a phone that cannot reach a computer with it off. */
export const REMOTE_SWITCH_PLACE = `Settings > Devices and phone > ${REMOTE_SWITCH}`;

/**
 * Why a chat shown on the phone still cannot be opened from a phone, and what fixes it; null when it
 * can be, or while this computer has not said.
 */
export function remoteBlock(toggle: RemoteToggleState | null, signedIn: boolean | null): { text: string; fix: 'sign-in' | 'turn-on' } | null {
  if (signedIn === false) return { text: 'This computer is signed out', fix: 'sign-in' };
  if (!toggle || toggle.effective_enabled) return null;
  if (toggle.auto_on_lock) return { text: 'Remote is on only while this computer is locked', fix: 'turn-on' };
  return { text: 'Remote is off on this computer', fix: 'turn-on' };
}

/** What went wrong changing Remote access, and how to recover. */
export function remoteToggleError(error: unknown, online = typeof navigator === 'undefined' || navigator.onLine !== false): string {
  if (!online) return 'This device is offline, so Remote access did not change. Try again once it is back online.';
  return `Remote access did not change: ${reason(error, 'the computer did not answer')}. Try again; if it keeps failing, restart Noyce on this computer.`;
}

/**
 * Runs Remote switch changes one at a time. `run` answers null while another change is still
 * going (a second tap does nothing), otherwise the state to show and an error, if any.
 */
export function remoteToggleRunner(set: (patch: RemoteTogglePatch) => Promise<RemoteToggleState>) {
  let busy = false;
  return {
    get busy() { return busy; },
    async run(patch: RemoteTogglePatch, confirmed: RemoteToggleState): Promise<{ state: RemoteToggleState; error: string } | null> {
      if (busy) return null;
      busy = true;
      try {
        return { state: await set(patch), error: '' };
      } catch (error) {
        return { state: confirmed, error: remoteToggleError(error) };
      } finally {
        busy = false;
      }
    },
  };
}
