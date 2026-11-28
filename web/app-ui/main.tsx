import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { LocalSource } from './data/local';
import { App } from './shell/App';

function mount(): void {
  const root = document.getElementById('gnomcode-app');
  if (!root) return;
  // The page says which reader it needs; the website and phone use the account source.
  const source = new LocalSource();
  createRoot(root).render(
    <StrictMode>
      <App source={source} />
    </StrictMode>,
  );
}

if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', mount, { once: true });
else mount();
