import { createIdbBundleStage, markStagedBootOk, refreshConsoleBundle, selectBootBundle } from './bundle-refresh.mjs';

const currentVersion = document.querySelector('meta[name="noyce-version"]')?.content || '0.0.0';
const publicKeyHex = document.querySelector('meta[name="noyce-update-key"]')?.content || '';
const stage = createIdbBundleStage();

function loadBundled() {
  const link = document.createElement('link');
  link.rel = 'stylesheet';
  link.href = './app.css';
  document.head.appendChild(link);
  const script = document.createElement('script');
  script.src = './app-ui.js';
  document.body.appendChild(script);
}

async function boot() {
  const staged = await selectBootBundle({ currentVersion, publicKeyHex, stage });
  if (staged) {
    let bootFailed = false;
    const onErr = () => { bootFailed = true; };
    window.addEventListener('error', onErr);
    if (staged.css) {
      const style = document.createElement('style');
      style.textContent = staged.css;
      document.head.appendChild(style);
    }
    const script = document.createElement('script');
    const blobUrl = URL.createObjectURL(new Blob([staged.js], { type: 'text/javascript' }));
    script.src = blobUrl;
    script.onload = () => {
      URL.revokeObjectURL(blobUrl);
      setTimeout(() => {
        window.removeEventListener('error', onErr);
        const mounted = (document.getElementById('noyce-app')?.childElementCount ?? 0) > 0;
        if (!bootFailed && mounted) markStagedBootOk(staged.version);
      }, 0);
    };
    script.onerror = () => {
      URL.revokeObjectURL(blobUrl);
      window.removeEventListener('error', onErr);
      void stage.clear();
      loadBundled();
    };
    document.body.appendChild(script);
  } else {
    loadBundled();
  }

  setTimeout(() => {
    void refreshConsoleBundle({ currentVersion, publicKeyHex, stage });
  }, 3000);
}

void boot();
