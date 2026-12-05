// Diff stats: asks Noyce for the open chat's changes through the panel API (postMessage) and
// draws one row per file. The panel has no network access; everything comes from Noyce.
const pending = new Map();
let nextId = 1;

function call(method) {
  return new Promise((resolve, reject) => {
    const id = nextId++;
    pending.set(id, { resolve, reject });
    window.parent.postMessage({ noyce: 1, id, method }, '*');
    setTimeout(() => {
      if (pending.delete(id)) reject(new Error('Noyce did not answer.'));
    }, 5000);
  });
}

window.addEventListener('message', (event) => {
  if (event.source !== window.parent) return;
  const message = event.data;
  if (!message || message.noyce !== 1) return;
  if (message.event === 'refresh') { void render(); return; }
  const waiting = pending.get(message.id);
  if (!waiting) return;
  pending.delete(message.id);
  if (message.ok) waiting.resolve(message.result);
  else waiting.reject(new Error(message.error));
});

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

async function applyTheme() {
  const theme = await call('theme.get');
  for (const [name, value] of Object.entries(theme.colors)) document.documentElement.style.setProperty(`--${name}`, value);
  document.documentElement.style.colorScheme = theme.mode;
}

async function render() {
  const error = document.getElementById('error');
  error.hidden = true;
  try {
    const [chat, changes] = await Promise.all([call('chat.get'), call('chat.changes')]);
    document.getElementById('title').textContent = chat.title;
    document.getElementById('summary').textContent = changes.files.length === 0
      ? 'No changes yet.'
      : `${changes.files.length} file${changes.files.length === 1 ? '' : 's'} changed, +${changes.added} -${changes.removed}`;
    const list = document.getElementById('files');
    list.replaceChildren(...changes.files.map((f) => {
      const row = el('li');
      row.append(el('span', 'file', f.file));
      const counts = el('span', 'counts');
      counts.append(el('span', 'add', `+${f.added}`), document.createTextNode(' '), el('span', 'del', `-${f.removed}`));
      row.append(counts);
      const total = Math.max(1, f.added + f.removed);
      const bar = el('div', 'bar');
      const add = el('span'); add.style.width = `${(f.added / total) * 100}%`;
      const del = el('span'); del.style.width = `${(f.removed / total) * 100}%`;
      bar.append(add, del);
      row.append(bar);
      return row;
    }));
  } catch (e) {
    error.textContent = `Could not read the chat: ${e.message}`;
    error.hidden = false;
  }
}

applyTheme().catch(() => undefined).finally(() => { void render(); });
