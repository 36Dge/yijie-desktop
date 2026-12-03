<script setup lang="ts">
import { personalLoginEnabled } from "../../authorization/personal-profile";
import accountAvatar from "../../assets/mascot/otter-operator.webp";
import { personalAccountLabel, workspaceMemoryScope } from "../../authorization/personal-workspace";
import { requestPersonalLogout } from "../../authorization/personal-logout";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useId, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import type { Posting } from "../../api/personal-credit-history";
import { NPopover, type PopoverInst } from "naive-ui";
import { checkDesktopUpdate } from "../../api/desktop-updates";
import { desktopVersionLabel } from "../../data/desktop-release";
import { compactNavigationStrokeWidth, navigationIconStrokeWidth } from "../../icons/registry";
import { formatCredits } from "../../api/turn-credits";
import { useTurnCredits } from "../../composables/useTurnCredits";
import { useSettingsSubmenuHover } from "../../composables/useSettingsSubmenuHover";
import { useChatStore } from "../../stores/chat.store";
import YjIcon from "./YjIcon.vue";
import YjAboutDialog from "./YjAboutDialog.vue";
import YjLogoutDialog from "./YjLogoutDialog.vue";
import YjCreditHistoryDialog from "./YjCreditHistoryDialog.vue";
import YjCreditMigrationReceipt from "./YjCreditMigrationReceipt.vue";
import YjSettingsPreferences from "./YjSettingsPreferences.vue";
import YjSettingsToast from "./YjSettingsToast.vue";

defineProps<{ collapsed: boolean }>();

const chat = useChatStore();
const opened = ref(false);
const trigger = ref<HTMLButtonElement | null>(null);
const panel = ref<HTMLElement | null>(null);
const highlightedRow = shallowRef<HTMLElement | null>(null);
const highlightStyle = ref<{ height: string; transform: string }>();
const overlay = ref<HTMLElement | null>(null);
const popover = ref<PopoverInst | null>(null);
const panelId = useId();
const target = computed(() => {
  if (!opened.value) return null;
  if (personalLoginEnabled) {
    const binding = workspaceMemoryScope();
    return binding ? [binding.prefix, null, null] as const : null;
  }
  return chat.context && chat.hasAction("read_sessions") ? [chat.context.contextId, null, null] as const : null;
});
const { view, failed } = useTurnCredits(() => target.value);
const balance = computed(() => {
  if (failed.value || !target.value) return "暂不可用";
  return view.value ? formatCredits(view.value.balance_hundredths) : "读取中…";
});

const aboutOpen = ref(false);
const logoutOpen = ref(false);
const historyOpen = ref(false);
const observeHistory = ref(false);
let reportingTransfer = false;
function showRehearsalHistory() { opened.value = false; observeHistory.value = true; }
async function visibleDuringRehearsal(item: Posting) {
  if (!observeHistory.value || reportingTransfer || item.kind !== "migration_transfer") return;
  reportingTransfer = true;
  try {
    await invoke("personal_qualify_binding", { renderedPostingId: item.posting_id });
    observeHistory.value = false;
  } catch {
    // Keep the genuine receipt visible if native qualification is unavailable.
  } finally {
    reportingTransfer = false;
  }
}
onMounted(() => {
  if (personalLoginEnabled && import.meta.env.VITE_YIJIE_ACCOUNT_CANDIDATE === "true") window.addEventListener("yijie:observe-credit-history", showRehearsalHistory);
});
onBeforeUnmount(() => window.removeEventListener("yijie:observe-credit-history", showRehearsalHistory));
const preferencesOpen = ref(false);
const preferencesTrigger = ref<HTMLButtonElement | null>(null);
const preferencesMenu = ref<InstanceType<typeof YjSettingsPreferences> | null>(null);
const preferencesId = useId();
const hoverPreferences = useSettingsSubmenuHover(
  () => preferencesTrigger.value, () => preferencesMenu.value?.surface, openPreferences, closePreferences,
);
const toast = shallowRef<{ id: number; text: string; success: boolean } | null>(null);
let noticeId = 0;
let updateRequest: AbortController | null = null;

function notify(text: string, success = false) {
  toast.value = { id: ++noticeId, text, success };
}

function focusTrigger() {
  trigger.value?.focus({ preventScroll: true });
}

function closeMenu() {
  opened.value = false;
  void nextTick(focusTrigger);
}

function openPreferences(focus = false) {
  preferencesOpen.value = true;
  if (focus) void nextTick(() => preferencesMenu.value?.focusTheme());
}

function closePreferences(restoreFocus = false) {
  preferencesOpen.value = false;
  if (restoreFocus) void nextTick(() => preferencesTrigger.value?.focus({ preventScroll: true }));
}

function finishThemeSelection(saved: boolean) {
  closeMenu();
  if (!saved) notify("主题已切换，本机偏好暂未保存");
}
async function checkUpdates() {
  closeMenu();
  if (updateRequest) return;
  const request = new AbortController();
  updateRequest = request;
  const timeout = setTimeout(() => request.abort(), 5000);
  try {
    const latest = await checkDesktopUpdate(request.signal);
    if (updateRequest === request) {
      notify(latest ? `有新版本（${latest}）` : `当前已是最新版本（${desktopVersionLabel}）`, !latest);
    }
  } catch {
    if (updateRequest === request) notify("暂时无法检测更新，请稍后重试");
  } finally {
    clearTimeout(timeout);
    if (updateRequest === request) updateRequest = null;
  }
}
onBeforeUnmount(() => { updateRequest?.abort(); updateRequest = null; });
watch(opened, visible => { if (!visible) closePreferences(); });

function closeOnEscape(event: KeyboardEvent) {
  if (event.key !== "Escape") return;
  event.preventDefault();
  if (preferencesOpen.value) closePreferences(true);
  else closeMenu();
}

function positionHighlight() {
  const host = panel.value;
  const row = highlightedRow.value;
  if (!host || !row || !host.offsetWidth) return;
  const bounds = host.getBoundingClientRect();
  const scale = bounds.width / host.offsetWidth;
  if (!scale) return;
  const item = row.getBoundingClientRect();
  highlightStyle.value = {
    height: `${item.height / scale}px`,
    transform: `translateY(${(item.top - bounds.top) / scale}px)`,
  };
}

function followRow(event: FocusEvent | PointerEvent) {
  if ("pointerType" in event && event.pointerType === "touch") return;
  const row = event.target instanceof Element
    ? event.target.closest<HTMLElement>(".credit-profile, .credit-row") : null;
  if (event.type === "focusin" && !row?.matches(":focus-visible")) return;
  if (highlightedRow.value === row) return;
  highlightedRow.value = row;
  positionHighlight();
}

function leaveFocus(event: FocusEvent) {
  if (event.target === highlightedRow.value && !highlightedRow.value?.matches(":hover")) {
    highlightedRow.value = null;
  }
}

watch(panel, (element, _, onCleanup) => {
  highlightedRow.value = null;
  highlightStyle.value = undefined;
  if (!element) return;
  void nextTick(() => preferencesTrigger.value?.focus({ preventScroll: true }));
  const sizeObserver = new ResizeObserver(positionHighlight);
  sizeObserver.observe(element);
  // Keyboard zoom changes the anchor's screen coordinates without resizing the window.
  const zoomObserver = new MutationObserver(() => {
    popover.value?.syncPosition();
    positionHighlight();
  });
  zoomObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-ui-zoom-percent"] });
  document.addEventListener("keydown", closeOnEscape);
  onCleanup(() => {
    sizeObserver.disconnect();
    zoomObserver.disconnect();
    document.removeEventListener("keydown", closeOnEscape);
  });
});
</script>
<template>
  <Teleport to="body"><div ref="overlay" class="chat-control-overlay credit-overlay" /></Teleport>
  <NPopover
    ref="popover"
    v-model:show="opened"
    :to="overlay ?? false"
    trigger="click"
    placement="top-start"
    :flip="false"
    :show-arrow="false"
    :animated="false"
    raw
  >
    <template #trigger>
      <button ref="trigger" class="credit-trigger" :class="{ 'is-collapsed': collapsed }" type="button"
        aria-label="设置" aria-haspopup="dialog" :aria-expanded="opened" :aria-controls="opened ? panelId : undefined">
        <YjIcon name="settings" tone="primary" :stroke-width="navigationIconStrokeWidth" />
        <span v-if="!collapsed">设置</span>
      </button>
    </template>
    <section
      :id="panelId" ref="panel" class="credit-popover chat-control-menu" role="dialog" :aria-label="personalLoginEnabled ? '个人账户' : '本地账户'"
      @pointerover="followRow" @pointerleave="highlightedRow = null"
      @focusin="followRow" @focusout="leaveFocus"
    >
      <header class="credit-profile" data-settings-row>
        <span class="credit-avatar" aria-hidden="true"><img :src="accountAvatar" alt="" draggable="false" /></span>
        <div class="credit-profile-text">
          <strong>{{ personalLoginEnabled ? personalAccountLabel() : "本地用户" }}</strong>
          <span>{{ personalLoginEnabled ? "个人免费版 · 邀请测试" : "本地工作空间" }}</span>
        </div>
      </header>
      <hr class="credit-divider" />
      <button v-if="personalLoginEnabled" type="button" class="chat-control-option credit-row" data-settings-row aria-haspopup="dialog" @click="opened = false; historyOpen = true">
        <YjIcon name="creditBalance" size="sm" tone="primary" :stroke-width="compactNavigationStrokeWidth" />
        <span>积分明细</span>
        <span class="credit-balance-value" aria-live="polite">{{ balance }}</span>
      </button>
      <div v-else class="credit-row" data-settings-row>
        <YjIcon name="creditBalance" size="sm" tone="primary" :stroke-width="compactNavigationStrokeWidth" />
        <span>积分余额</span>
        <span class="credit-balance-value" aria-live="polite">{{ balance }}</span>
      </div>
      <hr class="credit-divider" />
      <button
        ref="preferencesTrigger" class="chat-control-option credit-row" data-settings-row type="button" aria-haspopup="menu"
        :aria-expanded="preferencesOpen" :aria-controls="preferencesOpen ? preferencesId : undefined"
        @pointerenter="hoverPreferences"
        @click="openPreferences(true)" @keydown.right.prevent="openPreferences(true)"
      >
        <YjIcon name="preferences" size="sm" tone="primary" :stroke-width="compactNavigationStrokeWidth" />
        <span>偏好设置</span>
        <YjIcon class="credit-chevron" name="preferencesChevron" size="sm" tone="subtle" />
      </button>
      <hr class="credit-divider" />
      <button class="chat-control-option credit-row" data-settings-row type="button" @click="checkUpdates">
        <YjIcon name="checkForUpdates" size="sm" tone="primary" :stroke-width="compactNavigationStrokeWidth" />
        <span>检测更新</span>
      </button>
      <button class="chat-control-option credit-row" data-settings-row type="button" aria-haspopup="dialog" @click="opened = false; aboutOpen = true">
        <YjIcon name="about" size="sm" tone="primary" :stroke-width="compactNavigationStrokeWidth" />
        <span>关于</span>
      </button>
      <template v-if="personalLoginEnabled">
        <hr class="credit-divider" />
        <button type="button" class="chat-control-option credit-row credit-logout" data-settings-row aria-haspopup="dialog" @click="opened = false; logoutOpen = true">
          <YjIcon name="logout" size="sm" tone="error" :stroke-width="compactNavigationStrokeWidth" />
          <span>退出账号</span>
        </button>
      </template>
      <span
        v-if="highlightStyle" class="credit-highlight" aria-hidden="true"
        :class="{ 'is-visible': highlightedRow }" :style="highlightStyle"
      />
      <YjSettingsPreferences
        v-if="preferencesOpen" :id="preferencesId" ref="preferencesMenu" :anchor="preferencesTrigger"
        @back="closePreferences(true)" @selected="finishThemeSelection"
      />
    </section>
  </NPopover>
  <YjAboutDialog v-model:show="aboutOpen" @closed="focusTrigger" />
  <YjLogoutDialog v-if="personalLoginEnabled" v-model:show="logoutOpen" @confirm="requestPersonalLogout" @closed="focusTrigger" />
  <YjCreditHistoryDialog v-if="personalLoginEnabled" v-model:show="historyOpen" @closed="focusTrigger" />
  <YjCreditMigrationReceipt v-if="personalLoginEnabled && observeHistory" v-model:show="observeHistory" @visible="visibleDuringRehearsal" />
  <YjSettingsToast v-if="toast" :key="toast.id" :text="toast.text" :success="toast.success" @dismiss="toast = null" />
</template>
<style scoped>
.credit-trigger { display:flex;align-items:center;gap:var(--yj-space-2);width:100%;min-height:var(--yj-nav-item-height,var(--yj-space-10));padding:var(--yj-space-2) var(--yj-space-3);color:var(--yj-color-text-primary);font:inherit;background:transparent;border:0;border-radius:var(--yj-radius-md);cursor:pointer; }
.credit-trigger:hover,.credit-trigger[aria-expanded="true"] { background:var(--yj-color-control-hover); }
.credit-trigger:focus-visible {
  outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring);
  outline-offset: calc(-1 * var(--yj-space-1));
}
.credit-trigger.is-collapsed { justify-content:center; }
/* Only the rounded card casts a shadow. The Naive UI positioning wrapper is square. */
.credit-overlay :deep(.n-popover--raw) { box-shadow: none; }
.credit-popover {
  --credit-list-gap: calc(var(--yj-space-1) / 2);
  --yj-color-text-tertiary: var(--yj-color-settings-muted);
  --yj-color-icon-subtle: var(--yj-color-settings-chevron);
  --yj-color-control-hover: transparent;
  --yj-color-control-pressed: var(--yj-color-settings-pressed);
  position: relative;
  isolation: isolate;
  width: min(var(--yj-layout-settings-popover-width), calc(var(--yj-ui-viewport-width, 100vw) - var(--yj-space-6)));
  background-color: var(--yj-color-settings-surface);
  -webkit-backdrop-filter: blur(var(--yj-blur-settings-popover));
  backdrop-filter: blur(var(--yj-blur-settings-popover));
}
.credit-popover,
.credit-popover :deep(.settings-submenu) {
  display: flex;
  flex-direction: column;
  gap: var(--credit-list-gap);
  padding: var(--yj-space-2);
  border: 0;
  border-radius: var(--yj-radius-settings-popover);
  box-shadow: var(--yj-shadow-settings-popover);
  color: var(--yj-color-settings-ink);
  font-family: Inter, Arial, "PingFang SC", var(--yj-font-family-sans);
  font-size: var(--yj-font-size-body);
  line-height: var(--yj-control-line-height);
}
.credit-popover :deep(.settings-submenu) { background-color: var(--yj-color-bg-elevated); }
.credit-profile {
  display: flex;
  align-items: center;
  gap: var(--yj-space-3);
  padding: var(--yj-space-1) var(--yj-space-2);
}
.credit-profile-text {
  display: grid;
  padding-block: var(--credit-list-gap);
}
.credit-profile-text strong {
  font-weight: var(--yj-font-weight-regular);
}
.credit-profile-text > span {
  color: var(--yj-color-text-tertiary);
  font-size: var(--yj-font-size-caption);
  line-height: var(--yj-space-4);
}
.credit-avatar {
  position: relative;
  flex: none;
  overflow: hidden;
  width: var(--yj-size-settings-avatar);
  height: var(--yj-size-settings-avatar);
  border-radius: var(--yj-radius-full);
  background: var(--yj-settings-avatar-background);
}
.credit-avatar img {
  /* The source has transparent margins. This crop fills 74% of the circle with the mascot. */
  position: absolute;
  top: 4%;
  left: -21.5%;
  width: 168%;
  max-width: none;
  height: auto;
}
.credit-row,
.credit-highlight { border-radius: var(--yj-radius-md); }
.credit-row {
  display: flex;
  min-height: var(--yj-settings-option-min-height);
  align-items: center;
  gap: var(--yj-space-3);
  padding: var(--yj-space-1) var(--yj-space-3);
  line-height: var(--yj-control-line-height);
  color: inherit;
  text-decoration: none;
}
.credit-row > span:first-of-type { flex: none; }
.credit-row.credit-logout { color: var(--yj-color-semantic-error-ink); }
.credit-row[aria-expanded="true"] { background: var(--yj-color-settings-hover); }
.credit-divider {
  margin: var(--yj-space-1) var(--yj-space-3);
  border: 0;
  border-top: var(--yj-settings-divider-width) solid var(--yj-color-settings-divider);
}
.credit-chevron,
.credit-balance-value { margin-inline-start: auto; }
.credit-chevron { opacity: .44; }
.credit-highlight {
  position: absolute;
  z-index: -1;
  inset-inline: var(--yj-space-2);
  top: 0;
  pointer-events: none;
  background: var(--yj-color-settings-hover);
  opacity: 0;
  transition: transform var(--yj-motion-settings-slide), height var(--yj-motion-settings-slide), opacity var(--yj-motion-settings-fade);
}
.credit-highlight.is-visible { opacity: 1; }
.credit-popover:has(.chat-control-option:active) .credit-highlight { opacity: 0; }
@media (prefers-reduced-motion: reduce) {
  .credit-highlight { transition: none; }
}
.credit-balance-value {
  min-width: 0;
  color: var(--yj-color-text-tertiary);
  font-size: var(--yj-font-size-settings-status);
  font-variant-numeric: tabular-nums;
  text-align: end;
  overflow-wrap: anywhere;
}
</style>
