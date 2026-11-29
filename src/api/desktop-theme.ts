export type ThemeMode = "light" | "dark" | "auto";
export const THEME_STORAGE_KEY = "yijie.desktop.ui.theme.v1";

function readMode(): ThemeMode {
  try {
    const saved = window.localStorage.getItem(THEME_STORAGE_KEY);
    if (saved === "light" || saved === "dark") return saved;
  } catch { /* An unavailable preference defaults to the system appearance. */ }
  return "auto";
}

/** Desktop appearance preferences use the WebView's persistent, per-app storage. */
export function saveThemeMode(mode: ThemeMode): boolean {
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, mode);
    return true;
  } catch {
    return false;
  }
}

export function observeDesktopTheme(onMode: (mode: ThemeMode) => void, onSystemDark: (dark: boolean) => void) {
  const media = window.matchMedia("(prefers-color-scheme: dark)");
  const systemChanged = (event: MediaQueryListEvent) => onSystemDark(event.matches);
  const storageChanged = (event: StorageEvent) => {
    if (event.key === THEME_STORAGE_KEY || event.key === null) onMode(readMode());
  };
  media.addEventListener("change", systemChanged);
  window.addEventListener("storage", storageChanged);
  onMode(readMode());
  onSystemDark(media.matches);
  return () => {
    media.removeEventListener("change", systemChanged);
    window.removeEventListener("storage", storageChanged);
  };
}
