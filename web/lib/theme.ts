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
  syncNativeBars();
}

type BarsBridge = { setSystemBars(options: { color: string; dark: boolean }): Promise<void> };

/** Android app: paint the status and navigation bars with the page background (ADR 0066). */
export function syncNativeBars() {
  if (typeof window === "undefined") return;
  const cap = (globalThis as { Capacitor?: { isNativePlatform?: () => boolean; Plugins?: { WidgetBridge?: BarsBridge } } }).Capacitor;
  const bridge = cap?.isNativePlatform?.() ? cap.Plugins?.WidgetBridge : undefined;
  if (!bridge) return;
  requestAnimationFrame(() => {
    const match = getComputedStyle(document.body).backgroundColor.match(/\d+(\.\d+)?/g);
    if (!match || match.length < 3) return;
    const [r, g, b] = match.slice(0, 3).map(Number);
    const color = "#" + [r, g, b].map((v) => Math.round(v).toString(16).padStart(2, "0")).join("");
    void bridge.setSystemBars({ color, dark: 0.2126 * r + 0.7152 * g + 0.0722 * b < 128 }).catch(() => undefined);
  });
}

if (typeof window !== "undefined") {
  window.addEventListener("load", syncNativeBars);
  window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", syncNativeBars);
}

export function nextThemeMode(mode: ThemeMode): ThemeMode {
  return mode === "system" ? "light" : mode === "light" ? "dark" : "system";
}
