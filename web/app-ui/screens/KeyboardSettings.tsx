// Settings > Keyboard: every shortcut of the app (ui/shortcuts.ts), the ones that can be changed
// with a button each, and the ones that stay as they are. A change stays on this device.

import { useEffect, useState } from 'react';
import { Icon } from '../ui/Icon';
import { useUndo } from '../ui/Confirm';
import {
  clashes, chordOf, FIXED, hasModifier, keptBy, keyLabel, keysOf, recording, setKeys, SHORTCUTS, type Shortcut, type ShortcutId, useOverrides, writeOverrides,
} from '../ui/shortcuts';
import { Group, Row } from './Settings';

const GROUPS = [...new Set([...SHORTCUTS, ...FIXED].map((s) => s.group))];
const inBrowser = () => !(window as unknown as { noyceDesktop?: unknown }).noyceDesktop;

/** Reads the next key pressed, for one action. Escape leaves it as it was, Backspace takes the key away. */
function useRecorder(onSaid: (said: string) => void) {
  const [reading, setReading] = useState<ShortcutId | null>(null);
  useEffect(() => {
    if (!reading) return undefined;
    const action: Shortcut = SHORTCUTS.find((s) => s.id === reading)!;
    const stop = () => setReading(null);
    recording.on = true;
    const onKey = (event: KeyboardEvent) => {
      const chord = chordOf(event);
      // Tab still moves on, so nobody is held here; Enter and Space on their own press buttons.
      if (chord === 'Tab' || chord === 'Shift+Tab') { stop(); return; }
      event.preventDefault();
      event.stopImmediatePropagation();
      if (!chord || chord === 'Enter' || chord === 'Space') return;
      if (chord === 'Escape') { stop(); onSaid(`${action.name} is unchanged.`); return; }
      const none = chord === 'Backspace' || chord === 'Delete';
      if (!none && action.typing && !hasModifier(chord)) { onSaid(`${action.name} is pressed while typing, so it needs Ctrl, Cmd or Alt.`); return; }
      setKeys(reading, none ? '' : chord);
      onSaid(none ? `${action.name} has no key now.` : `${action.name} is now ${keyLabel(chord)}.`);
      stop();
    };
    window.addEventListener('keydown', onKey, true);
    return () => { recording.on = false; window.removeEventListener('keydown', onKey, true); };
  }, [reading, onSaid]);
  return [reading, setReading] as const;
}

export function KeyboardSettings() {
  const overrides = useOverrides();
  const [said, setSaid] = useState('');
  const [reading, setReading] = useRecorder(setSaid);
  const undo = useUndo();
  const changed = Object.keys(overrides).length > 0;
  const browser = inBrowser();

  /** Puts defaults back at once, and offers the person's own keys again. */
  const reset = (label: string, id?: ShortcutId) => {
    const before = overrides;
    if (id) setKeys(id, undefined); else writeOverrides({});
    setSaid('');
    undo.offer(label, () => writeOverrides(before));
  };

  return <>
    <p className="set-desc keys-intro">
      Choose Change, then press the keys. Escape leaves a shortcut as it was and Backspace takes its key away.
      A key without Ctrl, Cmd or Alt does nothing while you type in a text box or a terminal. Changes stay on this device.
    </p>
    <p className="sr-only" role="status">{said}</p>
    {said && <p className="set-desc keys-said" aria-hidden="true">{said}</p>}
    {undo.line}
    {GROUPS.map((group) => (
      <Group key={group} title={group}>
        {SHORTCUTS.filter((s) => s.group === group).map(({ id, name }) => {
          const chord = keysOf(id, overrides);
          const shared = clashes(id, chord, overrides);
          const kept = keptBy(chord, browser);
          return (
            <Row key={id} title={name} desc={(shared.length > 0 || kept) && <span className="keys-warn">
              {shared.length > 0 && <span>Also used by {shared.join(', ')}. </span>}
              {kept}
            </span>}>
              <span className="keys-controls">
                {reading === id ? <kbd className="keys-chord">Press keys</kbd> : chord ? <kbd className="keys-chord">{keyLabel(chord)}</kbd> : <span className="small faint">No key</span>}
                <button type="button" className="btn sm" aria-label={reading === id ? `Stop changing ${name}` : `Change the keys for ${name}`} aria-pressed={reading === id}
                  onClick={() => { setSaid(reading === id ? '' : `Press the keys for ${name}.`); setReading(reading === id ? null : id); }}>{reading === id ? 'Cancel' : 'Change'}</button>
                {overrides[id] !== undefined && <button type="button" className="icon-btn" aria-label={`Put back the default keys for ${name}`} title="Reset" onClick={() => reset(`${name} has its default keys again.`, id)}><Icon name="undo" size={15} /></button>}
              </span>
            </Row>
          );
        })}
        {FIXED.filter((f) => f.group === group).map((f) => (
          <Row key={f.name} title={f.name}>
            <span className="keys-controls">
              {f.keys.map((keys) => <kbd key={keys} className="keys-chord">{keyLabel(keys)}</kbd>)}
              <span className="small faint">Fixed</span>
            </span>
          </Row>
        ))}
      </Group>
    ))}
    <Group>
      <Row title="All shortcuts" desc={changed ? 'Puts every shortcut back to its default.' : 'Every shortcut has its default keys.'}>
        <button type="button" className="btn sm" disabled={!changed} onClick={() => reset('All shortcuts have their default keys again.')}>Reset all</button>
      </Row>
    </Group>
  </>;
}
