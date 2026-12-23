import { type RefObject, useEffect, useLayoutEffect, useRef } from 'react';
import { monacoTheme, readTextSize, watchEffectiveTheme } from '../../lib/theme';
import type { EditorPick } from './SendToAgent';
import { isCode, lineColors } from './highlight';
import editorCss from '../../node_modules/monaco-editor/min/vs/editor/editor.main.css';

type MonacoApi = typeof import('monaco-editor/editor/editor.api');
declare const require: (name: string) => unknown;
const monacoRuntime = typeof window === 'undefined' ? null : require('monaco-editor/editor/editor.api') as MonacoApi;

export interface MonacoDiagnostic {
  range?: { start?: { line?: number; character?: number }; end?: { line?: number; character?: number } };
  severity?: number;
  message?: string;
  source?: string;
}

let prepared = false;

function prepareMonaco(): void {
  if (prepared) return;
  prepared = true;
  const style = document.createElement('style');
  style.dataset.noyceMonaco = '';
  style.textContent = editorCss;
  document.head.appendChild(style);
  (globalThis as typeof globalThis & { MonacoEnvironment?: { getWorker: () => Worker } }).MonacoEnvironment = {
    getWorker: () => new Worker('/vendor/monaco-editor-worker.js'),
  };
}

/** The editor's name for a file's language, colored as the read view colors it. */
function editorLanguage(monaco: MonacoApi, language: string, path: string): string | undefined {
  if (!isCode(language, path)) return undefined;
  const id = `noyce-${language}-${path.split('.').pop()}`.toLowerCase();
  if (!monaco.languages.getLanguages().some((it) => it.id === id)) {
    const colors = lineColors(language, path);
    const state = (open: string) => ({ open, clone: () => state(open), equals: (other: unknown) => (other as { open?: string }).open === open });
    monaco.languages.register({ id });
    monaco.languages.setTokensProvider(id, {
      getInitialState: () => state(''),
      tokenize: (line, before) => {
        const { tokens, open } = colors(line, (before as ReturnType<typeof state>).open);
        return { tokens: tokens.map(({ at, cls }) => ({ startIndex: at, scopes: cls && `tk-${cls}` })), endState: state(open) };
      },
    });
  }
  return id;
}

/** Names the editor theme for the look on screen: the code colors of the read view, and dark on the app's own surfaces. */
function editorTheme(monaco: MonacoApi) {
  const look = monacoTheme();
  const theme = look === 'noyce-black' ? look : `noyce-${look}`;
  const style = getComputedStyle(document.documentElement);
  const of = (token: string) => style.getPropertyValue(`--${token}`).trim();
  monaco.editor.defineTheme(theme, {
    base: look === 'noyce-black' ? 'vs-dark' : look,
    inherit: true,
    rules: ['k', 's', 'n', 'c', 'f', 't', 'const', 'l', 'p', 'v'].map((kind) => ({ token: `tk-${kind}`, foreground: of(`tk-${kind}`).slice(1), fontStyle: kind === 'c' ? 'italic' : '' })),
    colors: look !== 'noyce-black' ? {} : {
      'editor.background': of('panel'), 'editorGutter.background': of('panel'), 'editor.lineHighlightBorder': of('line'),
      'editorWidget.background': of('raised'), 'editorHoverWidget.background': of('raised'), 'editorSuggestWidget.background': of('raised'),
      'editorSuggestWidget.selectedBackground': of('selected'), 'menu.background': of('raised'), 'input.background': of('hover'),
      'editorWidget.border': of('line-strong'), 'editorOverviewRuler.border': of('line'),
    },
  });
  return theme;
}

export function MonacoEditor({ value, language, path, readOnly, diagnostics = [], onChange, onSave, selected }: {
  value: string;
  language: string;
  path: string;
  readOnly?: boolean;
  diagnostics?: MonacoDiagnostic[];
  onChange: (value: string) => void;
  onSave: () => void;
  /** Filled with a way to read what is selected: the editor keeps its own selection, not the page's. */
  selected?: RefObject<EditorPick | null>;
}) {
  const host = useRef<HTMLDivElement | null>(null);
  const editor = useRef<import('monaco-editor/editor/editor.api').editor.IStandaloneCodeEditor | null>(null);
  const lastEmitted = useRef<string | null>(null);
  const change = useRef(onChange);
  const save = useRef(onSave);
  change.current = onChange;
  save.current = onSave;

  useEffect(() => {
    if (!host.current || !monacoRuntime) return;
    prepareMonaco();
    const monaco = monacoRuntime;
    const model = monaco.editor.createModel(value, editorLanguage(monaco, language, path), monaco.Uri.parse(`file:///${path.replace(/\\/g, '/')}`));
    const instance = monaco.editor.create(host.current, {
      model,
      ariaLabel: `Edit ${path.split('/').pop() || path}`,
      automaticLayout: true,
      fontFamily: "'JetBrains Mono', ui-monospace, monospace",
      fontSize: 13 * Number(readTextSize()),
      minimap: { enabled: false },
      readOnly,
      scrollBeyondLastLine: false,
      theme: editorTheme(monaco),
    });
    editor.current = instance;
    lastEmitted.current = null;
    const content = instance.onDidChangeModelContent(() => {
      const next = instance.getValue();
      lastEmitted.current = next;
      change.current(next);
    });
    if (selected) selected.current = () => {
      const range = instance.getSelection();
      const node = instance.getDomNode();
      if (!range || range.isEmpty() || !node || !instance.hasTextFocus()) return null;
      const box = node.getBoundingClientRect();
      const row = instance.getOption(monaco.editor.EditorOption.lineHeight);
      const top = box.top + instance.getTopForLineNumber(range.startLineNumber) - instance.getScrollTop();
      const bottom = box.top + instance.getTopForLineNumber(range.endLineNumber) - instance.getScrollTop() + row;
      if (bottom <= box.top || top >= box.bottom) return null;
      const at = (column: number, line: number) => box.left + (instance.getScrolledVisiblePosition({ lineNumber: line, column })?.left ?? 0);
      const one = range.startLineNumber === range.endLineNumber;
      return {
        text: model.getValueInRange(range),
        from: range.startLineNumber,
        // Ending before the first letter of a line does not mean that line.
        to: !one && range.endColumn === 1 ? range.endLineNumber - 1 : range.endLineNumber,
        rect: { left: one ? at(range.startColumn, range.startLineNumber) : box.left + 40, right: one ? at(range.endColumn, range.endLineNumber) : box.left + Math.min(box.width, 480), top: Math.max(top, box.top), bottom: Math.min(bottom, box.bottom) },
      };
    };
    // Said as the page's own selection changes are, so one bar listens to both.
    const tell = () => document.dispatchEvent(new Event('selectionchange'));
    const picks = [instance.onDidChangeCursorSelection(tell), instance.onDidScrollChange(tell), instance.onDidBlurEditorText(tell)];
    instance.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => save.current());
    // System follows the OS, light or dark, and high contrast, live (it used to stay dark).
    const stopTheme = watchEffectiveTheme(() => monaco.editor.setTheme(editorTheme(monaco)));
    return () => {
      stopTheme();
      if (selected) selected.current = null;
      for (const pick of picks) pick.dispose();
      content.dispose();
      instance.dispose();
      model.dispose();
      editor.current = null;
    };
  }, [language, path]);

  useLayoutEffect(() => {
    const instance = editor.current;
    if (!instance || value === lastEmitted.current) return;
    if (instance.getValue() !== value) instance.setValue(value);
  }, [value]);
  useEffect(() => { editor.current?.updateOptions({ readOnly }); }, [readOnly]);
  useEffect(() => {
    const model = editor.current?.getModel();
    if (!model) return;
    const monaco = monacoRuntime;
    if (!monaco) return;
    monaco.editor.setModelMarkers(model, 'noyce-lsp', diagnostics.map((item) => ({
      startLineNumber: (item.range?.start?.line ?? 0) + 1,
      startColumn: (item.range?.start?.character ?? 0) + 1,
      endLineNumber: (item.range?.end?.line ?? item.range?.start?.line ?? 0) + 1,
      endColumn: (item.range?.end?.character ?? item.range?.start?.character ?? 0) + 1,
      message: item.message || 'Language-server diagnostic',
      source: item.source,
      severity: item.severity === 1 ? monaco.MarkerSeverity.Error : item.severity === 2 ? monaco.MarkerSeverity.Warning : monaco.MarkerSeverity.Info,
    })));
  }, [diagnostics]);

  return <div ref={host} className="file-monaco" />;
}
