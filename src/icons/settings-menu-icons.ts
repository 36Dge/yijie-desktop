import { createLucideIcon } from "@lucide/vue";

// These menu glyphs use a 24-unit grid and render in a 16px icon slot.
export const CreditBalance = createLucideIcon("credit-balance", [
  ["path", {
    d: "M12 2C12 9 15 12 22 12C15 12 12 15 12 22C12 15 9 12 2 12C9 12 12 9 12 2Z",
    "stroke-linejoin": "bevel",
  }],
]);

export const Preferences = createLucideIcon("preferences", [
  ["path", {
    d: "M21 12a9 9 0 1 0-10.98 8.78C11.05 21.01 12 20.12 12 19v-2a2 2 0 0 1 2-2h5.07c.87 0 1.64-.54 1.78-1.37.1-.53.15-1.08.15-1.63Z",
  }],
  ["circle", { cx: 7.05, cy: 13.25, r: 0.35, fill: "currentColor" }],
  ["circle", { cx: 8.25, cy: 8.15, r: 0.35, fill: "currentColor" }],
  ["circle", { cx: 13.35, cy: 6.95, r: 0.35, fill: "currentColor" }],
  ["circle", { cx: 17.25, cy: 10.65, r: 0.35, fill: "currentColor" }],
]);

export const CheckForUpdates = createLucideIcon("check-for-updates", [
  ["circle", { cx: 12, cy: 12, r: 9 }],
  ["path", { d: "m8.3 11.7 3.7-3.7 3.7 3.7M12 8v9", "stroke-linecap": "butt", "stroke-linejoin": "miter" }],
]);

export const PreferencesChevron = createLucideIcon("preferences-chevron", [
  ["path", { d: "m8.8 5.3 6.7 6.7-6.7 6.7", "stroke-linecap": "butt", "stroke-linejoin": "miter" }],
]);

export const ThemeLight = createLucideIcon("theme-light", [
  ["circle", { cx: 12, cy: 12, r: 5 }],
  ["path", { d: "M12 1v3m0 16v3M1 12h3m16 0h3M4.22 4.22l2.12 2.12m11.32 11.32 2.12 2.12m0-15.56-2.12 2.12M6.34 17.66l-2.12 2.12", "stroke-linecap": "butt" }],
]);

export const ThemeDark = createLucideIcon("theme-dark", [
  ["path", {
    d: "M12.3 2a7 7 0 0 0 9.7 9.7V12A10 10 0 1 1 12 2Zm-3.17 2.5A8.03 8.03 0 1 0 19.5 14.87 9 9 0 0 1 9.13 4.5Z",
    fill: "currentColor", "fill-rule": "evenodd", stroke: "none",
  }],
]);

export const ThemeAuto = createLucideIcon("theme-auto", [
  ["circle", { cx: 12, cy: 12, r: 9 }],
  ["path", { d: "M12 6a6 6 0 0 0 0 12Z", fill: "currentColor", stroke: "none" }],
]);

export const SettingsDensity = createLucideIcon("settings-density", [
  ["rect", { x: 4, y: 4, width: 16, height: 16, rx: 3 }],
  ["path", { d: "M4 9h16M9 9v11" }],
]);

export const SettingsChatWidth = createLucideIcon("settings-chat-width", [
  ["rect", { x: 2, y: 4, width: 20, height: 6, rx: 2 }],
  ["rect", { x: 2, y: 14, width: 20, height: 6, rx: 2 }],
]);
