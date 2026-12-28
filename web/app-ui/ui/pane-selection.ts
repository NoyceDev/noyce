// Select All follows the place the person is reading. Native editors own their shortcuts.
const scopes = '[data-pane], .file-body, [role="dialog"]';
const native = 'input, textarea, select, [contenteditable]:not([contenteditable="false"]), .monaco-editor, .cm-editor, .xterm';

export function installPaneSelection(doc: Document = document): () => void {
  let active: Element | null = null;
  const element = (target: EventTarget | null) => target instanceof Element ? target : null;
  const remember = (event: Event) => {
    const target = element(event.target);
    active = target?.closest(scopes) ?? null;
    if (event.type === 'pointerdown' && active instanceof HTMLElement
        && !target?.closest('button, a, input, textarea, select, [contenteditable], [tabindex]')) {
      if (!active.hasAttribute('tabindex')) active.tabIndex = -1;
      active.focus({ preventScroll: true });
    }
  };
  const select = (event: KeyboardEvent) => {
    if (event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey
        || !(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'a') return;
    const target = element(event.target);
    if (target?.closest(native)) return;
    // Sandboxed document viewers retain their own document's selection.
    if (target instanceof HTMLIFrameElement) return;
    const scope = target?.closest(scopes) ?? (active?.isConnected ? active : null);
    if (!scope) return;
    const selection = doc.getSelection();
    if (!selection) return;
    const range = doc.createRange();
    range.selectNodeContents(scope);
    selection.removeAllRanges();
    selection.addRange(range);
    event.preventDefault();
  };
  doc.addEventListener('pointerdown', remember);
  doc.addEventListener('focusin', remember);
  doc.addEventListener('keydown', select);
  return () => {
    doc.removeEventListener('pointerdown', remember);
    doc.removeEventListener('focusin', remember);
    doc.removeEventListener('keydown', select);
  };
}
