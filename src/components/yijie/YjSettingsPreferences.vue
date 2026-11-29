<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId, watch } from "vue";
import { themeLabels, useThemeStore } from "../../stores/theme.store";
import { useSettingsSubmenuHover } from "../../composables/useSettingsSubmenuHover";
import type { ThemeMode } from "../../api/desktop-theme";
import type { YjIconName } from "../../icons/registry";
import YjIcon from "./YjIcon.vue";
import YjTooltip from "./YjTooltip.vue";

const props = defineProps<{ anchor: HTMLButtonElement | null }>();
const emit = defineEmits<{ back: []; selected: [saved: boolean] }>();
const theme = useThemeStore();
const items = computed(() => [
  { label: "语言", icon: "globe", value: "中文（简体）", enabled: false },
  { label: "主题", icon: "preferences", value: themeLabels[theme.mode], enabled: true },
  { label: "缩放", icon: "settingsDensity", value: "舒适", enabled: false },
  { label: "对话宽度", icon: "settingsChatWidth", value: "默认", enabled: false },
] as const);
const modes: { mode: ThemeMode; icon: YjIconName }[] = [
  { mode: "light", icon: "themeLight" },
  { mode: "dark", icon: "themeDark" },
  { mode: "auto", icon: "themeAuto" },
];
const primary = ref<HTMLElement | null>(null);
const themePanel = ref<HTMLElement | null>(null);
const themeOpen = ref(false);
const themeMenuId = useId();
let resize: ResizeObserver | undefined;
let zoom: MutationObserver | undefined;

function themeButton() { return primary.value?.querySelector<HTMLButtonElement>('[aria-haspopup="menu"]'); }
function focusTheme() { themeButton()?.focus({ preventScroll: true }); }
const hoverTheme = useSettingsSubmenuHover(themeButton, () => themePanel.value, openThemes, closeThemes);
defineExpose({ focusTheme, surface: primary });

// Keep the submenu in its parent's DOM for outside-click and focus handling.
// Measure in screen coordinates, then convert to the zoomed parent's layout pixels.
function place(panel: HTMLElement | null, anchor?: HTMLElement | null) {
  const parent = panel?.offsetParent;
  if (!panel || !anchor || !(parent instanceof HTMLElement) || !parent.offsetWidth) return;
  const origin = parent.getBoundingClientRect();
  const scale = origin.width / parent.offsetWidth;
  if (!scale) return;
  const box = panel.getBoundingClientRect();
  const inset = 8 * scale;
  const overlap = 4 * scale;
  let x = origin.right - overlap;
  if (x + box.width > window.innerWidth - inset) x = origin.left - box.width + overlap;
  x = Math.max(inset, Math.min(x, window.innerWidth - inset - box.width));
  const y = Math.max(inset, Math.min(anchor.getBoundingClientRect().top - inset, window.innerHeight - inset - box.height));
  panel.style.left = `${(x - origin.left) / scale}px`;
  panel.style.top = `${(y - origin.top) / scale}px`;
}
function reposition() {
  place(primary.value, props.anchor);
  place(themePanel.value, themeButton());
}
async function openThemes(focus = false) {
  themeOpen.value = true;
  await nextTick();
  reposition();
  if (focus) themePanel.value?.querySelector<HTMLButtonElement>('[aria-checked="true"]')?.focus({ preventScroll: true });
}
function closeThemes(restoreFocus = false) {
  themeOpen.value = false;
  if (restoreFocus) focusTheme();
}
function keyboard(event: KeyboardEvent) {
  const target = event.target;
  if (!(target instanceof HTMLElement)) return;
  const menu = target.closest<HTMLElement>('[role="menu"]');
  if (!menu) return;
  if (event.key === "Escape" || event.key === "ArrowLeft") {
    event.preventDefault();
    event.stopPropagation();
    if (themeOpen.value) closeThemes(true);
    else emit("back");
    return;
  }
  if (event.key === "ArrowRight" && target === themeButton()) {
    event.preventDefault();
    event.stopPropagation();
    void openThemes(true);
    return;
  }
  if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
  const buttons = [...menu.querySelectorAll<HTMLButtonElement>("button")].filter(button => button.closest('[role="menu"]') === menu);
  if (!buttons.length) return;
  event.preventDefault();
  event.stopPropagation();
  const index = buttons.indexOf(target as HTMLButtonElement);
  const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
    : (index + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
  buttons[next].focus({ preventScroll: true });
}
onMounted(() => {
  reposition();
  resize = new ResizeObserver(reposition);
  if (primary.value) resize.observe(primary.value);
  if (props.anchor) resize.observe(props.anchor);
  window.addEventListener("resize", reposition);
  zoom = new MutationObserver(reposition);
  zoom.observe(document.documentElement, { attributes: true, attributeFilter: ["data-ui-zoom-percent"] });
});
watch(themePanel, reposition, { flush: "post" });
onBeforeUnmount(() => {
  resize?.disconnect();
  zoom?.disconnect();
  window.removeEventListener("resize", reposition);
});
</script>

<template>
  <section ref="primary" class="settings-submenu settings-preferences" role="menu" aria-label="偏好设置" @keydown="keyboard">
    <YjTooltip v-for="item in items" :key="item.label" :text="item.enabled ? undefined : '即将支持'" placement="top" :keep-alive-on-hover="false">
      <button
        type="button" class="settings-choice" data-settings-row role="menuitem" :aria-label="item.label"
        :aria-disabled="item.enabled ? undefined : 'true'" :aria-haspopup="item.enabled ? 'menu' : undefined"
        :aria-expanded="item.enabled ? themeOpen : undefined" :aria-controls="item.enabled && themeOpen ? themeMenuId : undefined"
        @pointerenter="item.enabled && hoverTheme($event)"
        @click="item.enabled && openThemes(true)"
      >
        <YjIcon :name="item.icon" size="sm" />
        <span>{{ item.label }}</span>
        <span class="settings-value">{{ item.value }}</span>
        <YjIcon class="settings-arrow" name="preferencesChevron" size="sm" />
      </button>
    </YjTooltip>
    <section v-if="themeOpen" :id="themeMenuId" ref="themePanel" class="settings-submenu settings-themes" role="menu" aria-label="主题">
      <button
        v-for="item in modes" :key="item.mode" type="button" class="settings-choice" role="menuitemradio"
        :aria-checked="theme.mode === item.mode" @click="emit('selected', theme.setMode(item.mode))"
      >
        <YjIcon :name="item.icon" size="sm" /><span>{{ themeLabels[item.mode] }}</span>
        <YjIcon v-if="theme.mode === item.mode" class="settings-check" name="checkmark" size="sm" />
      </button>
    </section>
  </section>
</template>

<style scoped>
.settings-submenu { position: absolute; z-index: 1; max-width: calc(var(--yj-ui-viewport-width, 100vw) - var(--yj-space-4)); }
.settings-preferences { width: 240px; }
.settings-themes { width: 192px; }
.settings-choice {
  display: flex;
  align-items: center;
  gap: var(--yj-space-3);
  width: 100%;
  min-height: var(--yj-settings-option-min-height);
  padding: var(--yj-space-1) var(--yj-space-3);
  border: 0;
  border-radius: var(--yj-radius-md);
  color: inherit;
  background: transparent;
  font: inherit;
  text-align: start;
  white-space: nowrap;
}
.settings-choice:hover, .settings-choice[aria-expanded="true"] { background: var(--yj-color-settings-hover); }
.settings-choice:focus-visible { outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring); outline-offset: -2px; }
.settings-choice[aria-disabled="true"] { color: var(--yj-color-settings-muted); cursor: default; }
.settings-choice :deep(.yj-icon) { color: inherit; }
.settings-value { margin-inline-start: auto; color: var(--yj-color-settings-muted); font-size: var(--yj-font-size-settings-status); }
.settings-choice :deep(.settings-arrow) { color: var(--yj-color-settings-chevron); margin-inline-start: calc(-1 * var(--yj-space-2)); opacity: .44; }
.settings-choice :deep(.settings-check) { color: var(--yj-color-settings-selected); margin-inline-start: auto; }
</style>
