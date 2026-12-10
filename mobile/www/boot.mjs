import { createIdbBundleStage, monitorStagedBoot, refreshConsoleBundle, selectBootBundle } from './bundle-refresh.mjs';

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
    let styleEl = null;
    if (staged.css) {
      styleEl = document.createElement('style');
      styleEl.textContent = staged.css;
      document.head.appendChild(styleEl);
    }
    const script = document.createElement('script');
    const blobUrl = URL.createObjectURL(new Blob([staged.js], { type: 'text/javascript' }));
    script.src = blobUrl;
    const onErr = () => {
      window.removeEventListener('error', onErr);
      monitor.fail();
    };
    const monitor = monitorStagedBoot({
      version: staged.version,
      isMounted: () => (document.getElementById('noyce-app')?.childElementCount ?? 0) > 0,
      onRollback: () => {
        window.removeEventListener('error', onErr);
        styleEl?.remove();
        void stage.clear();
        if ((document.getElementById('noyce-app')?.childElementCount ?? 0) === 0) {
          loadBundled();
        }
      },
    });
    window.addEventListener('error', onErr);
    script.onload = () => {
      URL.revokeObjectURL(blobUrl);
      window.removeEventListener('error', onErr);
    };
    script.onerror = () => {
      URL.revokeObjectURL(blobUrl);
      onErr();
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
