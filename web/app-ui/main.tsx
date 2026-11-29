import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { AccountSource } from './data/account';
import { LocalSource } from './data/local';
import { App } from './shell/App';

function mount(): void {
  const root = document.getElementById('gnomcode-app');
  if (!root) return;
  // The page says which reader it needs: the desktop serves "local", the website "account".
  const source = root.dataset.source === 'account' ? new AccountSource() : new LocalSource();
  createRoot(root).render(
    <StrictMode>
      <App source={source} />
    </StrictMode>,
  );
}

if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', mount, { once: true });
else mount();
