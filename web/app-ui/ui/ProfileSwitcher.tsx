import { useEffect, useRef, useState } from 'react';
import { announceChange } from '../data/changes';
import { activateUnifiedProfile, type UnifiedProfile } from '../data/profiles';
import type { Source } from '../data/source';
import { Icon } from './Icon';
import { usePopoverFocus } from './popover-focus';
import { onMenuKey } from './roving';
import { inBrackets, keysOf, useOverrides } from './shortcuts';

export function ProfileSwitcher({
  source,
  profiles,
  activeProfileId,
  open,
  onOpenChange,
  onActivated,
  onManageProfiles,
}: {
  source: Source;
  profiles: UnifiedProfile[];
  activeProfileId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onActivated: (nextId: string) => void;
  onManageProfiles: () => void;
}) {
  const overrides = useOverrides();
  const [busyId, setBusyId] = useState<string | null>(null);
  const [error, setError] = useState('');
  const wrapRef = useRef<HTMLDivElement>(null);

  const active = profiles.find((p) => p.id === activeProfileId) || profiles[0];

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        onOpenChange(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onOpenChange(false);
      }
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('keydown', onKeyDown, true);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('keydown', onKeyDown, true);
    };
  }, [open, onOpenChange]);
  usePopoverFocus(open, () => wrapRef.current?.querySelector<HTMLElement>('.profile-popover'));

  if (!active) return null;

  const choose = async (profile: UnifiedProfile) => {
    if (profile.id === active.id) {
      onOpenChange(false);
      return;
    }
    setBusyId(profile.id);
    setError('');
    try {
      const next = await activateUnifiedProfile(source, profile.id);
      onActivated(next);
      announceChange(source, ['profiles', 'settings', 'chats']);
      onOpenChange(false);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not switch profile.');
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div className="profile-switcher-wrap bar-secondary" ref={wrapRef}>
      <button
        type="button"
        className="profile-trigger"
        data-testid="profile-switcher"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`Profile: ${active.name}`}
        title={`Active profile: ${active.name}${inBrackets(keysOf('profiles', overrides))}`}
        onClick={() => { setError(''); onOpenChange(!open); }}
      >
        <span className="profile-dot" style={{ background: active.color }} aria-hidden="true" />
        <span className="ellipsis">{active.name}</span>
        <Icon name="chevronDown" size={12} />
      </button>
      {open && (
        <div className="menu profile-popover" role="menu" aria-label="Switch profile" onKeyDown={(e) => onMenuKey(e, () => onOpenChange(false))}>
          <div className="label">Profiles</div>
          {profiles.map((p) => {
            const isCurrent = p.id === active.id;
            return (
              <button
                key={p.id}
                type="button"
                role="menuitemradio"
                aria-checked={isCurrent}
                className="menu-item"
                disabled={busyId !== null}
                onClick={() => void choose(p)}
              >
                <span className="profile-dot" style={{ background: p.color }} aria-hidden="true" />
                <span className="grow ellipsis">{p.name}</span>
                {busyId === p.id ? <span className="sub">Switching...</span> : isCurrent && <Icon name="check" size={14} />}
              </button>
            );
          })}
          {error && <p className="error small" role="alert">{error}</p>}
          <hr />
          <button
            type="button"
            role="menuitem"
            className="menu-item"
            onClick={() => { onOpenChange(false); onManageProfiles(); }}
          >
            <Icon name="settings" size={14} />
            <span className="grow">Manage profiles...</span>
          </button>
        </div>
      )}
    </div>
  );
}
