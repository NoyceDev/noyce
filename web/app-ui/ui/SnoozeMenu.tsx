// When a snoozed chat comes back: three usual times, or one of your own.
import { useState } from 'react';
import { backAt, localInput, snoozeChoices } from './chat-place';

export function SnoozeMenu({ busy, onSnooze, onCancel }: { busy: boolean; onSnooze: (until: Date) => void; onCancel: () => void }) {
  const [choices] = useState(() => snoozeChoices());
  const [own, setOwn] = useState(() => localInput(choices[choices.length - 1].at));
  const at = new Date(own);
  return (
    <div role="group" aria-label="Snooze until">
      <p className="label snooze-note">It leaves the list, and comes back at this time or when it needs you.</p>
      {choices.map((it, i) => (
        <button key={it.label} type="button" className="menu-item" autoFocus={i === 0} disabled={busy} onClick={() => onSnooze(it.at)}>
          <span className="grow">{it.label}</span><span className="sub small">{backAt(it.at.toISOString())}</span>
        </button>
      ))}
      <form onSubmit={(event) => { event.preventDefault(); if (!Number.isNaN(at.getTime())) onSnooze(at); }}>
        <label>Pick a time <input className="filter-search" type="datetime-local" required min={localInput(new Date())} value={own} onChange={(event) => setOwn(event.target.value)} /></label>
        <button type="submit" className="btn" disabled={busy || !own}>{busy ? 'Snoozing...' : 'Snooze'}</button>
        <button type="button" className="btn" onClick={onCancel}>Cancel</button>
      </form>
    </div>
  );
}
