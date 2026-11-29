import { computed, ref } from "vue";
import { defineStore } from "pinia";
import { observeDesktopTheme, saveThemeMode, type ThemeMode } from "../api/desktop-theme";

export const themeLabels = { light: "亮色", dark: "暗色", auto: "自动" } as const satisfies Record<ThemeMode, string>;

export const useThemeStore = defineStore("desktop-theme", () => {
  const mode = ref<ThemeMode>("auto");
  const systemDark = ref(false);
  const appearance = computed(() => mode.value === "auto" ? (systemDark.value ? "dark" : "light") : mode.value);

  function connect() {
    return observeDesktopTheme(value => { mode.value = value; }, dark => { systemDark.value = dark; });
  }

  function setMode(value: ThemeMode): boolean {
    mode.value = value;
    return saveThemeMode(value);
  }

  return { mode, appearance, connect, setMode };
});
