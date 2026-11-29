export type ThemeMode = "system" | "light" | "dark";

export function readThemeMode(): ThemeMode {
  try {
    const stored = localStorage.getItem("gnomcode-theme");
    return stored === "light" || stored === "dark" ? stored : "system";
  } catch {
    return "system";
  }
}

export function applyThemeMode(mode: ThemeMode) {
  if (mode === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = mode;

  try {
    if (mode === "system") localStorage.removeItem("gnomcode-theme");
    else localStorage.setItem("gnomcode-theme", mode);
  } catch {
    // Keep the current page theme even if browser storage is unavailable.
  }
  applyAccent(readAccent());
  syncNativeBars();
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

export function nextThemeMode(mode: ThemeMode): ThemeMode {
  return mode === "system" ? "light" : mode === "light" ? "dark" : "system";
}

/* ---------- Contrast and accent (app Appearance settings) ---------- */

export type Contrast = "standard" | "high";

export function readContrast(): Contrast {
  try { return localStorage.getItem("gnomcode-contrast") === "high" ? "high" : "standard"; } catch { return "standard"; }
}

/** High contrast is its own choice, kept for light and dark alike. */
export function applyContrast(contrast: Contrast) {
  if (contrast === "high") document.documentElement.dataset.contrast = "high";
  else delete document.documentElement.dataset.contrast;
  try {
    if (contrast === "high") localStorage.setItem("gnomcode-contrast", "high");
    else localStorage.removeItem("gnomcode-contrast");
  } catch { /* storage unavailable */ }
  applyAccent(readAccent());
  syncNativeBars();
}

export function readAccent(): string | null {
  try { const v = localStorage.getItem("gnomcode-accent"); return v && /^#[0-9a-f]{6}$/i.test(v) ? v : null; } catch { return null; }
}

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

/**
 * Applies a chosen accent so that nothing it touches can become unreadable: the accent is
 * moved toward white (dark themes) or black (light themes) until it reads at 4.5:1 or better
 * on the panel, text on an accent fill is whichever of black or white reads better, and the
 * selected-row tint stays faint enough that body text keeps its contrast.
 */
export function applyAccent(hex: string | null) {
  const root = document.documentElement.style;
  try {
    if (hex) localStorage.setItem("gnomcode-accent", hex); else localStorage.removeItem("gnomcode-accent");
  } catch { /* storage unavailable */ }
  const derived = ["--accent", "--on-accent", "--selected", "--accent-tint", "--canvas", "--panel", "--raised", "--hover", "--line", "--line-strong", "--code-bg"];
  derived.forEach((p) => root.removeProperty(p));
  if (!hex) return;
  const dark = isDark();
  const high = document.documentElement.dataset.contrast === "high";
  const panel: Rgb = high ? (dark ? [0, 0, 0] : [255, 255, 255]) : dark ? mix([14, 14, 16], toRgb(hex), 0.045) : mix([251, 251, 250], toRgb(hex), 0.02);
  const toward: Rgb = dark ? [255, 255, 255] : [0, 0, 0];
  const need = high ? 7 : 4.5;
  let accent = toRgb(hex);
  for (let t = 0.05; contrastRatio(accent, panel) < need && t <= 1; t += 0.05) accent = mix(toRgb(hex), toward, t);
  const on: Rgb = contrastRatio([0, 0, 0], accent) >= contrastRatio([255, 255, 255], accent) ? [0, 0, 0] : [255, 255, 255];
  root.setProperty("--accent", toHex(accent));
  // The app takes on the accent: neutral surfaces with a little of its hue mixed in, more on
  // lines than on backgrounds. High contrast stays pure black or white.
  if (!high) {
    const base: Record<string, [Rgb, number]> = dark
      ? { "--canvas": [[7, 7, 8], 0.04], "--panel": [[14, 14, 16], 0.045], "--raised": [[20, 20, 22], 0.05], "--hover": [[25, 25, 28], 0.06], "--code-bg": [[25, 25, 28], 0.06], "--line": [[33, 33, 37], 0.09], "--line-strong": [[44, 44, 49], 0.1] }
      : { "--canvas": [[236, 236, 234], 0.03], "--panel": [[251, 251, 250], 0.02], "--raised": [[255, 255, 255], 0.015], "--hover": [[240, 240, 238], 0.04], "--code-bg": [[239, 239, 237], 0.04], "--line": [[224, 224, 220], 0.07], "--line-strong": [[207, 207, 202], 0.09] };
    for (const [prop, [rgb, amount]] of Object.entries(base)) root.setProperty(prop, toHex(mix(rgb, toRgb(hex), amount)));
  }
  root.setProperty("--on-accent", toHex(on));
  // The tint behind selected rows: as much accent as the faintest text on it allows.
  const faint = toRgb(getComputedStyle(document.documentElement).getPropertyValue("--faint").trim() || (dark ? "#8a93a3" : "#5b616d"));
  let t = dark ? 0.14 : 0.1;
  while (t > 0.02 && contrastRatio(faint, mix(panel, accent, t)) < 4.6) t -= 0.01;
  root.setProperty("--accent-tint", toHex(mix(panel, accent, t)));
  if (!high) root.setProperty("--selected", toHex(mix(panel, accent, t)));
  else root.removeProperty("--selected");
}

if (typeof window !== "undefined") {
  // Re-derive the accent when the light or dark scheme changes underneath it.
  window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", () => applyAccent(readAccent()));
}
