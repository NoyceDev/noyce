export type ThemeMode = "system" | "light" | "dark";

/** The saved choice. With none the app is Dark; System is a choice of its own. */
export function readThemeMode(): ThemeMode {
  try {
    const stored = localStorage.getItem("noyce-theme");
    return stored === "light" || stored === "system" ? stored : "dark";
  } catch {
    return "dark";
  }
}

/** Shows the saved mode without saving anything. */
export function showThemeMode(mode: ThemeMode = readThemeMode()) {
  if (mode === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = mode;
  paintLook();
  syncNativeBars();
}

export function applyThemeMode(mode: ThemeMode) {
  try { localStorage.setItem("noyce-theme", mode); } catch { /* storage unavailable: it still applies until reload */ }
  showThemeMode(mode);
}

type BarsBridge = { setSystemBars(options: { color: string; dark: boolean; navColor?: string; navDark?: boolean }): Promise<void> };

/** The color actually painted behind an element: its own background, or the nearest one behind it. */
function paintedColor(start: Element | null): [number, number, number] | null {
  for (let el: Element | null = start; el; el = el.parentElement) {
    const match = getComputedStyle(el).backgroundColor.match(/\d+(\.\d+)?/g);
    if (!match || match.length < 3) continue;
    const alpha = match.length > 3 ? Number(match[3]) : 1;
    if (alpha < 0.5) continue;
    return [Number(match[0]), Number(match[1]), Number(match[2])];
  }
  return null;
}

const hex = ([r, g, b]: [number, number, number]) => "#" + [r, g, b].map((v) => Math.round(v).toString(16).padStart(2, "0")).join("");
const darkColor = ([r, g, b]: [number, number, number]) => 0.2126 * r + 0.7152 * g + 0.0722 * b < 128;

/**
 * Android app: paint the status bar with the color at the top of the screen and the navigation bar
 * with the color at the bottom, so the app runs seamlessly into both (ADR 0066).
 */
export function syncNativeBars() {
  if (typeof window === "undefined") return;
  const cap = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean; Plugins?: { WidgetBridge?: BarsBridge } } }).Capacitor;
  const bridge = cap?.isNativePlatform?.() ? cap.Plugins?.WidgetBridge : undefined;
  if (!bridge) return;
  requestAnimationFrame(() => {
    const at = (y: number) => paintedColor(document.elementFromPoint(Math.floor(window.innerWidth / 2), y));
    const top = at(1) || paintedColor(document.body);
    const bottom = at(window.innerHeight - 2) || top;
    if (!top || !bottom) return;
    void bridge.setSystemBars({ color: hex(top), dark: darkColor(top), navColor: hex(bottom), navDark: darkColor(bottom) }).catch(() => undefined);
  });
}

if (typeof window !== "undefined") {
  window.addEventListener("load", syncNativeBars);
  window.addEventListener("pageshow", syncNativeBars);
  document.addEventListener("visibilitychange", () => { if (document.visibilityState === "visible") syncNativeBars(); });
  // Any change of theme, contrast or accent repaints the bars, wherever it was made.
  new MutationObserver(syncNativeBars).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-contrast", "style", "class"] });
  window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", syncNativeBars);
}

/* ---------- Contrast and text size (Settings > Appearance) ---------- */

export type Contrast = "standard" | "high";

export function readContrast(): Contrast {
  try { return localStorage.getItem("noyce-contrast") === "high" ? "high" : "standard"; } catch { return "standard"; }
}

/** High contrast is its own choice, kept for light and dark alike. */
export function applyContrast(contrast: Contrast) {
  if (contrast === "high") document.documentElement.dataset.contrast = "high";
  else delete document.documentElement.dataset.contrast;
  try {
    if (contrast === "high") localStorage.setItem("noyce-contrast", "high");
    else localStorage.removeItem("noyce-contrast");
  } catch { /* storage unavailable */ }
  paintLook();
  syncNativeBars();
}

/** Text sizes the person can pick, as a multiple of the normal size. */
export const TEXT_SIZES = [["0.93", "Small"], ["1", "Default"], ["1.1", "Large"], ["1.2", "Extra large"]] as const;

export function readTextSize(): string {
  try { const v = localStorage.getItem("noyce-text-size"); return TEXT_SIZES.some(([size]) => size === v) ? v! : "1"; } catch { return "1"; }
}

export function applyTextSize(size: string) {
  if (size === "1") document.documentElement.style.removeProperty("--text-scale");
  else document.documentElement.style.setProperty("--text-scale", size);
  try {
    if (size === "1") localStorage.removeItem("noyce-text-size");
    else localStorage.setItem("noyce-text-size", size);
  } catch { /* storage unavailable */ }
}

/* ---------- The colours of Light and Dark ---------- */

type Rgb = [number, number, number];
const toRgb = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
const toHex = (c: Rgb) => "#" + c.map((v) => Math.round(Math.max(0, Math.min(255, v))).toString(16).padStart(2, "0")).join("");
const luminance = ([r, g, b]: Rgb) => {
  const f = (v: number) => { const s = v / 255; return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4; };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
};
/** WCAG contrast ratio between two colors. */
export const contrastRatio = (a: Rgb, b: Rgb) => { const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
const mix = (a: Rgb, b: Rgb, t: number): Rgb => [0, 1, 2].map((i) => a[i] + (b[i] - a[i]) * t) as Rgb;

function isDark(): boolean {
  const t = document.documentElement.dataset.theme;
  return t === "dark" || (t !== "light" && !window.matchMedia?.("(prefers-color-scheme: light)").matches);
}

export type Side = "light" | "dark";

/** Noyce's own colours that a look builds on. They are the values in app-ui/app.css (a test compares them). */
export const NOYCE_COLORS: Record<Side, Record<string, string>> = {
  dark: { canvas: "#000000", panel: "#050505", raised: "#0d0d0d", hover: "#151515", selected: "#1c220b", line: "#1c1c1c", "line-strong": "#2c2c2c", "code-bg": "#111111", text: "#f5eee5", "text-2": "#ddd6cc", muted: "#aba49b", faint: "#9c958c", accent: "#c9f24b", "on-accent": "#0a0d02", ok: "#bcd1c1", warn: "#e3b65e", danger: "#ff7a8f", code: "#c5db8a" },
  light: { canvas: "#f6f6ec", panel: "#fcfcf6", raised: "#ffffff", hover: "#edeedd", selected: "#e9f2c8", line: "#dedfce", "line-strong": "#b3b59c", "code-bg": "#eceddd", text: "#14180a", "text-2": "#2c3220", muted: "#565b47", faint: "#5f6450", accent: "#33450a", "on-accent": "#ddf686", ok: "#2f6b4a", warn: "#8a5300", danger: "#b0123a", code: "#4c650c" },
};

/** Colour tokens a plugin theme may set: the app's own CSS variables, without "--". */
export const PLUGIN_THEME_TOKENS = ["canvas", "panel", "raised", "hover", "selected", "line", "line-strong", "text", "text-2", "muted", "faint", "accent", "on-accent", "attention", "on-attention", "brand-mark", "ok", "warn", "warn-bg", "warn-line", "warn-text", "danger", "code-bg", "code"] as const;

/** A plugin theme as the app keeps it: its key ("plugin/theme"), label and colours per mode. */
export interface PluginThemeChoice { key: string; label: string; dark?: Record<string, string>; light?: Record<string, string> }

/** What the person chose for Light or for Dark: a preset, and colours of their own on top of it. */
export interface Look { preset?: PluginThemeChoice; background?: string; foreground?: string; accent?: string }

const isHex = (v: unknown): v is string => typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v);

/** Only known tokens with #rrggbb values survive, so a theme can never inject other CSS. */
export function cleanThemeColors(colors: unknown): Record<string, string> | undefined {
  if (!colors || typeof colors !== "object" || Array.isArray(colors)) return undefined;
  const out: Record<string, string> = {};
  for (const token of PLUGIN_THEME_TOKENS) {
    const value = (colors as Record<string, unknown>)[token];
    if (isHex(value)) out[token] = value.toLowerCase();
  }
  return Object.keys(out).length ? out : undefined;
}

/** A stored or received theme, checked again; null when it is not a usable theme. */
export function cleanPluginTheme(raw: unknown): PluginThemeChoice | null {
  if (!raw || typeof raw !== "object") return null;
  const t = raw as Record<string, unknown>;
  if (typeof t.key !== "string" || !/^[a-z0-9-]{2,48}\/[a-z0-9-]{2,32}$/.test(t.key) || typeof t.label !== "string") return null;
  const dark = cleanThemeColors(t.dark);
  const light = cleanThemeColors(t.light);
  if (!dark && !light) return null;
  return { key: t.key, label: t.label.slice(0, 40), ...(dark ? { dark } : {}), ...(light ? { light } : {}) };
}

function cleanLook(raw: unknown, side: Side): Look {
  const from = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  const look: Look = {};
  const preset = cleanPluginTheme(from.preset);
  if (preset?.[side]) look.preset = preset;
  for (const part of ["background", "foreground", "accent"] as const) { const v = from[part]; if (isHex(v)) look[part] = v.toLowerCase(); }
  return look;
}

const stored = (key: string): string | null => { try { return localStorage.getItem(key); } catch { return null; } };
const parsed = (text: string | null): unknown => { try { return JSON.parse(text || "null"); } catch { return null; } };
// One accent or plugin theme for both, as builds before 2.5.0 kept it.
const SHARED = ["noyce-accent", "noyce-plugin-theme"];

export function readLook(side: Side): Look {
  const own = stored(`noyce-look-${side}`);
  return cleanLook(own ? parsed(own) : { accent: stored(SHARED[0]), preset: parsed(stored(SHARED[1])) }, side);
}

export function applyLook(side: Side, look: Look) {
  try {
    const other: Side = side === "dark" ? "light" : "dark";
    if (SHARED.some((key) => stored(key))) localStorage.setItem(`noyce-look-${other}`, JSON.stringify(readLook(other)));
    localStorage.setItem(`noyce-look-${side}`, JSON.stringify(cleanLook(look, side)));
    SHARED.forEach((key) => localStorage.removeItem(key));
  } catch { /* storage unavailable */ }
  paintLook();
  syncNativeBars();
}

/** The three colours the settings show for a look: the person's own, else the preset's, else Noyce's. */
export function lookFields(look: Look, side: Side) {
  const base = { ...NOYCE_COLORS[side], ...look.preset?.[side] };
  return { background: look.background ?? base.canvas, foreground: look.foreground ?? base.text, accent: look.accent ?? base.accent };
}

/** Moves a colour toward white or black until it reads on `ground`. */
function readable(color: Rgb, ground: Rgb, need: number, toward: Rgb): Rgb {
  let out = color;
  for (let t = 0.02; contrastRatio(toRgb(toHex(out)), ground) < need && t <= 1.001; t += 0.02) out = mix(color, toward, Math.min(t, 1));
  return out;
}

const WHITE: Rgb = [255, 255, 255];
const BLACK: Rgb = [0, 0, 0];
const LIME: Rgb = [201, 242, 75];
// How far each surface steps away from the background, toward white in Dark (the selected row toward lime) and toward black (or,
// for panels, white) in Light. On black these are exactly the values in app.css.
const STEPS: Record<Side, Record<string, [Rgb, number]>> = {
  dark: { panel: [WHITE, 5 / 255], raised: [WHITE, 13 / 255], hover: [WHITE, 21 / 255], selected: [LIME, 0.14], line: [WHITE, 28 / 255], "line-strong": [WHITE, 44 / 255], "code-bg": [WHITE, 17 / 255] },
  light: { panel: [WHITE, 0.6], raised: [WHITE, 0.85], hover: [BLACK, 0.04], selected: [BLACK, 0.07], line: [BLACK, 0.09], "line-strong": [BLACK, 0.25], "code-bg": [BLACK, 0.04] },
};
// With an accent, neutral surfaces take on a little of its hue, more on lines than on backgrounds.
// Dark stays black: its background takes none.
const TINTS: Record<Side, Record<string, [Rgb, number]>> = {
  dark: { panel: [[5, 5, 5], 0.02], raised: [[13, 13, 13], 0.03], hover: [[21, 21, 21], 0.045], "code-bg": [[17, 17, 17], 0.04], line: [[28, 28, 28], 0.08], "line-strong": [[44, 44, 44], 0.1] },
  light: { canvas: [[236, 236, 234], 0.03], panel: [[251, 251, 250], 0.02], raised: [[255, 255, 255], 0.015], hover: [[240, 240, 238], 0.04], "code-bg": [[239, 239, 237], 0.04], line: [[224, 224, 220], 0.07], "line-strong": [[207, 207, 202], 0.09] },
};

/**
 * The colour tokens a look changes. Nothing chosen can make the app unreadable: a background is
 * moved toward black (Dark) or white (Light) until warnings and quiet text read on it, text and the
 * accent are moved the other way until they do, text on an accent fill is whichever of black or
 * white reads better, and the selected-row tint stays faint. An accent, the person's or the preset's,
 * also colours what is lime or moss in Noyce's own look. High contrast takes only the accent.
 */
export function lookColors(look: Look, side: Side, high = false): Record<string, string> {
  const toward = side === "dark" ? WHITE : BLACK;
  const own = high ? { ...NOYCE_COLORS[side], panel: side === "dark" ? "#000000" : "#ffffff", faint: side === "dark" ? "#cccccc" : "#303030", "code-bg": side === "dark" ? "#161616" : "#f0f0f0" } : NOYCE_COLORS[side];
  const out: Record<string, string> = high ? {} : { ...look.preset?.[side] };
  const at = (token: string) => toRgb(out[token] ?? own[token]);
  if (!high && look.background) {
    const surfaces = (ground: Rgb) => Object.entries(STEPS[side]).map(([token, [end, t]]) => [token, toHex(mix(ground, end, t))] as const);
    const away = side === "dark" ? BLACK : WHITE;
    let ground = toRgb(look.background);
    for (let t = 0.02; t <= 1.001; t += 0.02) {
      const hover = toRgb(Object.fromEntries(surfaces(ground)).hover);
      if (["ok", "warn", "danger", "faint"].every((token) => contrastRatio(at(token), hover) >= 4.5)) break;
      ground = mix(toRgb(look.background), away, Math.min(t, 1));
    }
    out.canvas = toHex(ground);
    for (const [token, value] of surfaces(ground)) out[token] = value;
  } else if (!high && look.accent && !look.preset) {
    for (const [token, [rgb, amount]] of Object.entries(TINTS[side])) out[token] = toHex(mix(rgb, toRgb(look.accent), amount));
  }
  if (!high && look.foreground) {
    const text = readable(toRgb(look.foreground), at("hover"), 7, toward);
    out.text = toHex(text);
    for (const [token, t] of [["text-2", 0.1], ["muted", 0.28], ["faint", 0.36]] as const) out[token] = toHex(mix(text, at("panel"), t));
  }
  if (!high && (look.background || look.foreground)) {
    for (const token of ["text", "text-2", "muted", "faint"]) for (const surface of ["hover", "selected"]) out[token] = toHex(readable(at(token), at(surface), 4.5, toward));
  }
  if (look.accent || (!high && look.background)) {
    const panel = at("panel");
    // The surface an accent reads worst on: the lightest one in Dark, the background in Light.
    const ground = high ? panel : at(side === "dark" ? "raised" : "canvas");
    const accent = readable(look.accent ? toRgb(look.accent) : at("accent"), ground, high ? 7 : 4.5, toward);
    out.accent = toHex(accent);
    out["on-accent"] = contrastRatio(BLACK, accent) >= contrastRatio(WHITE, accent) ? "#000000" : "#ffffff";
  }
  const preset = high ? undefined : look.preset?.[side];
  if (look.accent || preset?.accent) {
    const accent = at("accent");
    if (look.accent || look.background || !preset?.selected) {
      // The tint behind selected rows: as much accent as the faintest text on it allows.
      const panel = at("panel");
      let t = side === "dark" ? 0.14 : 0.1;
      while (t > 0.02 && contrastRatio(at("faint"), mix(panel, accent, t)) < 4.6) t -= 0.01;
      out["accent-tint"] = toHex(mix(panel, accent, t));
      if (!high) out.selected = out["accent-tint"];
    }
    out.live = toHex(accent);
    if (look.accent || !preset?.["brand-mark"]) out["brand-mark"] = toHex(accent);
    // A switch that is on: a deeper accent in Dark, so it is not taken for the action, and its pale knob shows on it.
    out.secondary = toHex(side === "dark" ? readable(mix(accent, BLACK, 0.5), at("raised"), 3, WHITE) : readable(accent, WHITE, 3, BLACK));
    // Code keeps a colour the preset gives it: a preset may set it apart from its accent.
    if (!preset?.code) out.code = toHex(readable(side === "dark" ? mix(accent, at("text"), 0.45) : accent, at("code-bg"), high ? 7 : 4.5, toward));
  }
  return out;
}

/** Paints the look of the side on screen. High contrast keeps Noyce's own colours. */
export function paintLook() {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const side: Side = isDark() ? "dark" : "light";
  const high = root.dataset.contrast === "high";
  const look = readLook(side);
  const colors = lookColors(look, side, high);
  for (const token of [...PLUGIN_THEME_TOKENS, "accent-tint", "live", "secondary"]) root.style.removeProperty(`--${token}`);
  for (const [token, value] of Object.entries(colors)) root.style.setProperty(`--${token}`, value);
  if (look.preset && !high) root.dataset.pluginTheme = look.preset.key;
  else delete root.dataset.pluginTheme;
  // The next start opens on this background, before the app runs (theme-init.js).
  try {
    if (colors.canvas) localStorage.setItem(`noyce-ground-${side}`, colors.canvas);
    else localStorage.removeItem(`noyce-ground-${side}`);
  } catch { /* storage unavailable */ }
}

/** Keeps chosen presets in step with the plugins: new colours apply, a preset whose plugin is gone goes. */
export function syncPresets(themes: PluginThemeChoice[]) {
  for (const side of ["light", "dark"] as const) {
    const look = readLook(side);
    if (!look.preset) continue;
    const now = cleanPluginTheme(themes.find((t) => t.key === look.preset?.key));
    if (JSON.stringify(now) !== JSON.stringify(look.preset)) applyLook(side, { ...look, preset: now ?? undefined });
  }
}

if (typeof window !== "undefined") {
  paintLook();
  // Light and Dark have their own colours: change over with the computer while Appearance is System.
  window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", paintLook);
}

/** Whether the console currently shows the light theme: an explicit choice, else the OS. */
export function effectiveLight(): boolean {
  const chosen = document.documentElement.dataset.theme;
  if (chosen === "light") return true;
  if (chosen === "dark") return false;
  return Boolean(window.matchMedia?.("(prefers-color-scheme: light)").matches);
}

/** The Monaco theme that matches the console, high contrast included. MonacoEditor defines noyce-black. */
export function monacoTheme(): "vs" | "noyce-black" | "hc-light" | "hc-black" {
  const high = document.documentElement.dataset.contrast === "high";
  const light = effectiveLight();
  return high ? (light ? "hc-light" : "hc-black") : light ? "vs" : "noyce-black";
}

/**
 * Calls `onChange` whenever the effective theme can have changed: the Appearance choice, its
 * colours, high contrast, or the OS switching between light and dark while Appearance is System.
 */
export function watchEffectiveTheme(onChange: () => void): () => void {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-contrast", "style"] });
  const media = window.matchMedia?.("(prefers-color-scheme: light)");
  media?.addEventListener?.("change", onChange);
  return () => {
    observer.disconnect();
    media?.removeEventListener?.("change", onChange);
  };
}
