'use client';

import { Confirm } from '../app-ui/ui/Confirm';
import { PasswordInput } from '../app-ui/ui/PasswordInput';
import { useEffect, useState, type ReactNode } from 'react';
import {
  APP_LOCK_EVENT,
  clearAppLockState,
  emptyAppLockState,
  isSessionUnlocked,
  loadAppLockState,
  markSessionUnlocked,
  notifyLockChanged,
  saveAppLockState,
  unlockWithPasskey,
  unlockWithPin,
  type AppLockState,
} from '../lib/app-lock';
import { forgetAllDevices } from '../lib/remote-device';
import { clearAllOfflineHistory } from '../app-ui/data/offline-history';
import { clearOutbox } from '../app-ui/data/outbox';

function formatCooldown(ms: number) {
  const secs = Math.max(1, Math.ceil(ms / 1000));
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return mins > 0 ? `${mins}m ${rem}s` : `${rem}s`;
}

export default function AppLockGate({ children }: { children: ReactNode }) {
  const [lockState, setLockState] = useState<AppLockState>(emptyAppLockState);
  const [unlocked, setUnlocked] = useState(true);
  const [pinInput, setPinInput] = useState('');
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState('');
  const [confirmReset, setConfirmReset] = useState(false);

  const syncFromStorage = () => {
    const next = loadAppLockState();
    setLockState(next);
    setUnlocked(isSessionUnlocked(next));
  };

  useEffect(() => {
    syncFromStorage();
    const onSync = () => syncFromStorage();
    window.addEventListener(APP_LOCK_EVENT, onSync);
    window.addEventListener('storage', onSync);
    const onVisibility = () => {
      if (document.visibilityState === 'visible') syncFromStorage();
      else if (loadAppLockState().mode !== 'off' && isSessionUnlocked(loadAppLockState())) {
        markSessionUnlocked();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      window.removeEventListener(APP_LOCK_EVENT, onSync);
      window.removeEventListener('storage', onSync);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, []);

  // While it is used it stays open: the time counts from the last touch or key.
  const open = unlocked && lockState.mode !== 'off';
  useEffect(() => {
    if (!open) return;
    const used = () => markSessionUnlocked();
    window.addEventListener('pointerdown', used, true);
    window.addEventListener('keydown', used, true);
    return () => {
      window.removeEventListener('pointerdown', used, true);
      window.removeEventListener('keydown', used, true);
    };
  }, [open]);

  if (lockState.mode === 'off' || unlocked) {
    return <>{children}</>;
  }

  async function handlePinSubmit(event: React.FormEvent) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setMessage('');
    try {
      const res = await unlockWithPin(lockState, pinInput.trim());
      saveAppLockState(res.nextState);
      setLockState(res.nextState);
      if (res.unlocked) {
        markSessionUnlocked();
        setPinInput('');
        setUnlocked(true);
        notifyLockChanged();
      } else if (res.lockedOut) {
        setMessage(`Too many wrong attempts. Try again in ${formatCooldown(res.remainingMs)}.`);
      } else {
        setMessage('That PIN is not right. Try again.');
      }
    } catch (err) {
      setMessage(err instanceof Error ? err.message : 'Could not verify PIN.');
    } finally {
      setBusy(false);
    }
  }

  async function handlePasskeyUnlock() {
    if (busy) return;
    setBusy(true);
    setMessage('');
    try {
      const res = await unlockWithPasskey(lockState);
      saveAppLockState(res.nextState);
      setLockState(res.nextState);
      if (res.unlocked) {
        markSessionUnlocked();
        setUnlocked(true);
        notifyLockChanged();
      } else if (res.lockedOut) {
        setMessage(`Too many wrong attempts. Try again in ${formatCooldown(res.remainingMs)}.`);
      } else {
        setMessage('Passkey could not be verified.');
      }
    } catch (err) {
      setMessage(err instanceof Error ? err.message : 'Passkey unlock cancelled.');
    } finally {
      setBusy(false);
    }
  }

  async function handleResetLockAndDevice() {
    setBusy(true);
    try {
      // Recovery must not be a bypass: remembered desktops are erased first, so the app can only be used after pairing again.
      await forgetAllDevices();
      await clearAllOfflineHistory().catch(() => undefined);
      await clearOutbox();
      try { sessionStorage.removeItem('noyce-pairing-offer'); } catch {}
      clearAppLockState();
      setLockState(emptyAppLockState());
      setConfirmReset(false);
      notifyLockChanged();
      window.location.reload();
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="signin-screen lock-screen" role="dialog" aria-modal="true" aria-labelledby="lock-heading">
      <img src="/noyce-mark.svg" alt="" width={44} height={44} />
      <h1 id="lock-heading">Unlock Noyce</h1>
      {lockState.mode === 'passkey' ? (
        <button type="button" className="btn primary lg" disabled={busy} onClick={() => void handlePasskeyUnlock()}>
          {busy ? 'Checking...' : 'Unlock with passkey'}
        </button>
      ) : (
        <form className="set-form" onSubmit={event => void handlePinSubmit(event)}>
          <label htmlFor="unlock-pin">Your PIN</label>
          <PasswordInput
            id="unlock-pin"
            inputMode="numeric"
            pattern="[0-9]{4,8}"
            maxLength={8}
            autoComplete="off"
            autoFocus
            value={pinInput}
            onChange={event => setPinInput(event.target.value.replace(/\D/g, '').slice(0, 8))}
            required
          />
          <button type="submit" className="btn primary lg" disabled={busy || pinInput.length < 4}>{busy ? 'Checking...' : 'Unlock'}</button>
        </form>
      )}
      {message && <p className="error" role="alert">{message}</p>}
      <button type="button" className="btn ghost" onClick={() => setConfirmReset(true)}>{lockState.mode === 'passkey' ? 'Passkey not working?' : 'Forgot your PIN?'}</button>
      {confirmReset && (
        <Confirm title="Start over on this device?" body="This removes the lock, the chats saved on this device and its link to your computers. Nothing on your computers changes; this device connects to them again afterwards." action="Start over"
          disabled={busy} onCancel={() => setConfirmReset(false)} onConfirm={() => void handleResetLockAndDevice()} />
      )}
    </section>
  );
}
