// Settings > Security: a PIN or passkey for this phone or browser.
import { type FormEvent, useEffect, useState } from 'react';
import {
  APP_LOCK_EVENT, type AppLockState, clearAppLockState, emptyAppLockState, enrollPasskeyLock, enrollPinLock, isSessionUnlocked,
  isWebAuthnSupported, loadAppLockState, lockSessionNow, markSessionUnlocked, notifyLockChanged, saveAppLockState,
} from '../../lib/app-lock';
import { PasswordInput } from '../ui/PasswordInput';
import { Select, SelectOption } from '../ui/Select';
import { Group, Row } from './Settings';
import { useTransientNotice } from '../ui/live';
import { Toast } from '../ui/Toast';

export function AppLockSettings() {
  const [lock, setLock] = useState<AppLockState>(emptyAppLockState);
  const [typing, setTyping] = useState(false);
  const [pin, setPin] = useState('');
  const [again, setAgain] = useState('');
  const toast = useTransientNotice();
  const [, setNote] = toast;
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    const sync = () => setLock(loadAppLockState());
    sync();
    window.addEventListener(APP_LOCK_EVENT, sync);
    return () => window.removeEventListener(APP_LOCK_EVENT, sync);
  }, []);

  const idleMinutes = lock.idleMinutes ?? 5;
  const on = lock.mode !== 'off';
  const close = () => { setTyping(false); setPin(''); setAgain(''); setError(''); };
  const keep = async (make: (options: { unlocked: boolean; idleMinutes: number }) => Promise<AppLockState>, failed: string) => {
    setBusy(true);
    setError('');
    setNote('');
    try {
      saveAppLockState(await make({ unlocked: isSessionUnlocked(lock), idleMinutes }));
      markSessionUnlocked();
      notifyLockChanged();
      close();
      setNote('Saved. Noyce asks for it the next time you open it.');
    } catch (cause) {
      setError(cause instanceof Error && cause.message ? cause.message : failed);
    } finally {
      setBusy(false);
    }
  };
  const savePin = (event: FormEvent) => {
    event.preventDefault();
    if (pin !== again) { setError('The two PINs are not the same.'); return; }
    void keep((options) => enrollPinLock(pin, options), 'The PIN was not saved. Try again.');
  };
  const field = (id: string, label: string, value: string, set: (value: string) => void) => (
    <>
      <label htmlFor={id}>{label}</label>
      <PasswordInput id={id} inputMode="numeric" pattern="[0-9]{4,8}" maxLength={8} autoComplete="new-password" autoFocus={id === 'lock-pin'} value={value}
        onChange={(e) => { set(e.target.value.replace(/\D/g, '').slice(0, 8)); setError(''); }} />
    </>
  );

  return (
    <Group title="App lock">
      <Row title={on ? `Locked with a ${lock.mode === 'pin' ? 'PIN' : 'passkey'}` : 'Lock Noyce on this device'}
        desc={on ? 'Noyce asks for it when you open it.' : 'Asks for a PIN or passkey when Noyce opens, so nobody who picks up this device can read your chats.'}>
        {on && <button type="button" className="btn outline" onClick={() => { lockSessionNow(); notifyLockChanged(); }}>Lock now</button>}
        {!typing && <button type="button" className="btn outline" disabled={busy} onClick={() => { setNote(''); setTyping(true); }}>{lock.mode === 'pin' ? 'Change PIN' : 'Use a PIN'}</button>}
        {isWebAuthnSupported() && lock.mode !== 'passkey' && <button type="button" className="btn outline" disabled={busy} onClick={() => void keep(enrollPasskeyLock, 'The passkey was not saved. Try again.')}>Use a passkey</button>}
        {on && <button type="button" className="btn danger" onClick={() => { clearAppLockState(); notifyLockChanged(); close(); setNote('The lock is off.'); }}>Turn off</button>}
      </Row>
      {typing && (
        <form className="set-form" aria-label="Set a PIN" onSubmit={savePin}>
          {field('lock-pin', 'New PIN, 4 to 8 digits', pin, setPin)}
          {field('lock-pin-again', 'The same PIN again', again, setAgain)}
          <div className="row" style={{ gap: 8 }}>
            <button type="submit" className="btn primary" disabled={busy || pin.length < 4 || again.length < 4}>{busy ? 'Saving...' : 'Save PIN'}</button>
            <button type="button" className="btn outline" disabled={busy} onClick={close}>Cancel</button>
          </div>
        </form>
      )}
      {on && (
        <Row title="Lock again after" desc="How long Noyce may be out of sight before it asks again.">
          <Select aria-label="Lock again after" value={String(idleMinutes)} onValueChange={(next) => { saveAppLockState({ ...lock, idleMinutes: Number(next) }); notifyLockChanged(); }}>
            <SelectOption value="1">1 minute</SelectOption>
            <SelectOption value="5">5 minutes</SelectOption>
            <SelectOption value="15">15 minutes</SelectOption>
            <SelectOption value="0">Only when it is closed</SelectOption>
          </Select>
        </Row>
      )}
      {error && <div className="set-row"><p className="error" role="alert">{error}</p></div>}
      <Toast of={toast} />
    </Group>
  );
}
