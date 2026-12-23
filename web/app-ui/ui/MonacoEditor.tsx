import { useEffect, useLayoutEffect, useRef } from 'react';
import { monacoTheme, readTextSize, watchEffectiveTheme } from '../../lib/theme';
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

/** Names the editor theme for the look on screen. Dark is VS Code's dark on the app's own surfaces. */
function editorTheme(monaco: MonacoApi) {
  const theme = monacoTheme();
  if (theme === 'noyce-black') {
    const style = getComputedStyle(document.documentElement);
    const of = (token: string) => style.getPropertyValue(`--${token}`).trim();
    monaco.editor.defineTheme(theme, { base: 'vs-dark', inherit: true, rules: [], colors: {
      'editor.background': of('panel'), 'editorGutter.background': of('panel'), 'editor.lineHighlightBorder': of('line'),
      'editorWidget.background': of('raised'), 'editorHoverWidget.background': of('raised'), 'editorSuggestWidget.background': of('raised'),
      'editorSuggestWidget.selectedBackground': of('selected'), 'menu.background': of('raised'), 'input.background': of('hover'),
      'editorWidget.border': of('line-strong'), 'editorOverviewRuler.border': of('line'),
    } });
  }
  return theme;
}

export function MonacoEditor({ value, language, path, readOnly, diagnostics = [], onChange, onSave }: {
  value: string;
  language: string;
  path: string;
  readOnly?: boolean;
  diagnostics?: MonacoDiagnostic[];
  onChange: (value: string) => void;
  onSave: () => void;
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
    const model = monaco.editor.createModel(value, language || undefined, monaco.Uri.parse(`file:///${path.replace(/\\/g, '/')}`));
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
    instance.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => save.current());
    // System follows the OS, light or dark, and high contrast, live (it used to stay dark).
    const stopTheme = watchEffectiveTheme(() => monaco.editor.setTheme(editorTheme(monaco)));
    return () => {
      stopTheme();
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
