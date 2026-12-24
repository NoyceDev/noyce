import { installTooltipGuard } from './ui/tooltip-guard';
import { followKeyboard, installTouchKeyboard } from './ui/touch-keyboard';
import { StrictMode, useEffect } from 'react';
import { createRoot } from 'react-dom/client';
import { AccountSource } from './data/account';
import { LocalSource } from './data/local';
import { applyTextSize, readTextSize, showThemeMode } from '../lib/theme';
import { App } from './shell/App';

// Saved layout, theme and panel state lived under gnomcode-* keys; copy them to
// the noyce-* names once so nobody loses their setup. The old keys stay, so an older build still reads them.
function carryOverOlderState(): void {
  try {
    const keys: string[] = [];
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (key?.startsWith('gnomcode')) keys.push(key);
    }
    for (const key of keys) {
      const renamed = 'noyce' + key.slice('gnomcode'.length);
      const value = localStorage.getItem(key);
      if (value !== null && localStorage.getItem(renamed) === null) localStorage.setItem(renamed, value);
    }
  } catch { /* storage unavailable */ }
}

function notifyStagedBootOk(): void {
  try {
    const fn = (globalThis as { markStagedBootOk?: unknown }).markStagedBootOk;
    if (typeof fn === 'function') fn();
  } catch { /* ignore */ }
}

function BootRoot({ source }: { source: AccountSource | LocalSource }) {
  useEffect(() => {
    notifyStagedBootOk();
  }, []);
  return <App source={source} />;
}

function mount(): void {
  carryOverOlderState();
  showThemeMode();
  applyTextSize(readTextSize());
  installTooltipGuard();
  installTouchKeyboard();
  followKeyboard();
  const root = document.getElementById('noyce-app');
  if (!root) return;
  // The page says which reader it needs: the desktop serves "local", the website "account".
  const source = root.dataset.source === 'account' ? new AccountSource() : new LocalSource();
  createRoot(root).render(
    <StrictMode>
      <BootRoot source={source} />
    </StrictMode>,
  );
}

if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', mount, { once: true });
else mount();
