<script setup lang="ts">
import { computed, onBeforeMount, onBeforeUnmount, onMounted, provide, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import {
  canRenderProtectedPath,
  requiredCapabilityForPath,
} from "./authorization/app-permission-policy";
import { createPermissionLifecycle, type PermissionLifecycle } from "./authorization/permission-lifecycle";
import { authoritativePermissionUiEnabled } from "./authorization/permission-ui-config";
import { marketConnectorsEnabled } from "./api/market-connectors-client";
import { useMarketConnectorBinding } from "./composables/useMarketConnectorBinding";
import { useMarketConnectorStore } from "./stores/market-connectors.store";
import { localChatUiEnabled } from "./authorization/chat-ui-config";
import { skillMarketplaceUiEnabled } from "./authorization/skill-marketplace-ui-config";
import { storeShowcaseUiEnabled } from "./authorization/store-showcase-ui-config";
import { workflowShowcaseUiEnabled } from "./authorization/workflow-showcase-ui-config";
import { createChatPermissionLifecycle } from "./authorization/chat-permission-lifecycle";
import { CHAT_AUTHORITY_RETRY_KEY, CHAT_EXECUTION_PREPARE_KEY } from "./authorization/chat-authority-recovery";
import { demoFastLocalProfileEnabled } from "./authorization/local-profile";
import { personalLoginEnabled } from "./authorization/personal-profile";
import {
  darkTheme,
  type GlobalThemeOverrides,
  NConfigProvider,
  NDialogProvider,
  NMessageProvider,
  NNotificationProvider,
} from "naive-ui";
import ScheduledUpdates from "./components/schedules/ScheduledUpdates.vue";
import ChatDeletionUpdates from "./components/chat/ChatDeletionUpdates.vue";
import YjAppShell from "./components/yijie/YjAppShell.vue";
import { createNaiveThemeOverrides } from "./design/theme/naive-theme";
import { usePermissionStore } from "./stores/permission.store";
import { useChatStore } from "./stores/chat.store";
import { useThemeStore } from "./stores/theme.store";
import {
  nextUiZoomPercent,
  UI_ZOOM_DEFAULT_PERCENT,
  uiZoomCssValue,
  uiZoomedViewportCss,
  uiZoomedWindowMinimumCss,
} from "./domain/ui-zoom";
import "./styles/variables.css";

const route = useRoute();
const marketAcceptance = import.meta.env.VITE_YIJIE_MARKET_LOCAL_ACCEPTANCE;
const router = useRouter();
const permissionStore = usePermissionStore();
const chatStore = useChatStore();
const connectors = useMarketConnectorStore();
if (marketConnectorsEnabled) useMarketConnectorBinding(computed(() => chatStore.context?.contextId ?? null));
const theme = useThemeStore();
const uiZoomPercent = ref(UI_ZOOM_DEFAULT_PERCENT);
const themeOverrides = ref<GlobalThemeOverrides>();
let disconnectTheme: (() => void) | undefined;
let permissionLifecycle: PermissionLifecycle | undefined;
let routeSelectionEpoch = 0;
const opaqueSessionIdPattern = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-8][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const chatPermissionLifecycle = createChatPermissionLifecycle(chatStore, localChatUiEnabled);
provide(CHAT_AUTHORITY_RETRY_KEY, () => chatPermissionLifecycle.retry());
provide(CHAT_EXECUTION_PREPARE_KEY, () => chatPermissionLifecycle.prepareExecution());

const permissionSnapshot = computed(() => ({
  enabled: authoritativePermissionUiEnabled,
  ready: permissionStore.isReady,
  chatUiEnabled: localChatUiEnabled,
  skillMarketplaceUiEnabled,
  storeShowcaseUiEnabled,
  workflowShowcaseUiEnabled,
  connectorsUiEnabled: marketConnectorsEnabled,
  hasCapability: permissionStore.hasCapability,
}));

async function synchronizeChatAuthority(): Promise<void> {
  await chatPermissionLifecycle.synchronize({
    ready: permissionStore.isReady,
    tenantId: permissionStore.selectedTenantId,
    authorizationRevision: permissionStore.authorizationRevision,
    expiresAt: permissionStore.expiresAt,
    capabilities: permissionStore.capabilities,
    canCreateTask: permissionStore.hasCapability("task.create"),
    canReadTask: permissionStore.hasCapability("task.read"),
    canReadSchedule: permissionStore.hasCapability("schedule.read"),
    canReadConnector: permissionStore.hasCapability("connector.read"),
    managementOnly: route.path === "/scheduled-tasks" || route.path === "/connectors",
  });
}

async function synchronizeChatRoute(routeChanged: boolean): Promise<void> {
  if (!localChatUiEnabled || chatStore.context === null) return;
  const epoch = routeSelectionEpoch;
  if (route.path === "/chat") {
    if (!routeChanged && (chatStore.selectedSessionId !== null || !chatStore.isReady)) return;
    const newDraftAlreadySelected =
      chatStore.selectedSessionId === null &&
      chatStore.draftTarget?.type === "new" &&
      chatStore.draftTargetReady;
    if (!newDraftAlreadySelected) {
      await chatStore.clearSelectedSession();
    }
    return;
  }
  if (!chatStore.isReady) return;
  if (!route.path.startsWith("/chat/")) return;
  const sessionId = typeof route.params.sessionId === "string" ? route.params.sessionId : "";
  if (!opaqueSessionIdPattern.test(sessionId)) {
    await router.replace("/chat");
    return;
  }
  if (chatStore.selectedSessionId !== sessionId) {
    await chatStore.selectSession(sessionId);
  }
  if (epoch !== routeSelectionEpoch) return;
  if (chatStore.lastErrorCode === "chat_capability_denied") {
    await router.replace({ path: "/access-denied", query: { from: route.path } });
  } else if (
    chatStore.lastErrorCode === "chat_resource_not_found" ||
    chatStore.lastErrorCode === "chat_project_invalid"
  ) {
    await router.replace("/chat");
  } else if (chatStore.lastErrorCode === "chat_context_invalid" && !personalLoginEnabled) {
    await router.replace("/settings");
  }
}
const canRenderCurrentRoute = computed(() =>
  canRenderProtectedPath(route.path, permissionSnapshot.value),
);

function applyColorScheme(appearance: "dark" | "light"): void {
  document.documentElement.dataset.theme = appearance;
  const rootStyles = getComputedStyle(document.documentElement);
  themeOverrides.value = createNaiveThemeOverrides((name) => rootStyles.getPropertyValue(name));
}

function applyUiZoom(percent: number): void {
  const windowMinimum = uiZoomedWindowMinimumCss(percent);
  const viewport = uiZoomedViewportCss(percent);
  document.documentElement.style.setProperty("zoom", uiZoomCssValue(percent));
  document.documentElement.style.setProperty("--yj-ui-scale", uiZoomCssValue(percent));
  document.documentElement.style.setProperty("--yj-layout-window-min-width", windowMinimum.width);
  document.documentElement.style.setProperty("--yj-layout-window-min-height", windowMinimum.height);
  document.documentElement.style.setProperty("--yj-ui-viewport-width", viewport.width);
  document.documentElement.style.setProperty("--yj-ui-viewport-height", viewport.height);
  document.documentElement.dataset.uiZoomPercent = String(percent);
}

function handleUiZoomShortcut(event: KeyboardEvent): void {
  const nextPercent = nextUiZoomPercent(uiZoomPercent.value, event);
  if (nextPercent === null) return;
  event.preventDefault();
  uiZoomPercent.value = nextPercent;
  applyUiZoom(nextPercent);
}

watch(
  [
    () => route.path,
    () => permissionStore.phase,
    () => permissionStore.authorizationRevision,
    () => permissionStore.expiresAt,
    () => permissionStore.capabilities,
  ],
  async () => {
    const requiredCapability = requiredCapabilityForPath(route.path);
    if (requiredCapability === null || canRenderCurrentRoute.value) {
      return;
    }
    // The personal login guide owns workspace recovery and session expiry.
    if (personalLoginEnabled && !permissionStore.isReady) return;
    // A normal permission refresh may outlive the previous projection (for
    // example after the window sleeps). Keep the route while it is checked;
    // canRenderCurrentRoute still hides protected content until it is valid.
    if (
      authoritativePermissionUiEnabled &&
      (permissionStore.phase === "discovering" || permissionStore.phase === "loading")
    ) {
      return;
    }
    if (authoritativePermissionUiEnabled && permissionStore.isReady) {
      await router.replace({
        path: "/access-denied",
        query: { from: route.path },
      });
      return;
    }
    await router.replace("/settings");
  },
  { flush: "sync" },
);

watch(
  [
    () => route.path,
    () => route.params.sessionId,
    () => chatStore.context?.contextId,
    () => chatStore.phase,
  ],
  (current, previous) => {
    const routeChanged = current[0] !== previous[0] || current[1] !== previous[1];
    const contextChanged = current[2] !== previous[2];
    if (routeChanged || contextChanged) routeSelectionEpoch += 1;
    void synchronizeChatRoute(routeChanged);
  },
  { flush: "post" },
);

watch(
  () => chatStore.deleteDisposition,
  async (disposition) => {
    if (
      disposition?.kind === "navigate" &&
      route.path === `/chat/${disposition.deletedSessionId}` &&
      route.path !== disposition.path
    ) {
      await router.replace(disposition.path);
    }
  },
  { flush: "post" },
);

watch(
  [
    () => route.path === "/scheduled-tasks" || route.path === "/connectors",
    () => permissionStore.phase,
    () => permissionStore.selectedTenantId,
    () => permissionStore.authorizationRevision,
    () => permissionStore.capabilities,
  ],
  () => { void synchronizeChatAuthority(); },
  { flush: "sync", immediate: true },
);

onBeforeMount(() => {
  disconnectTheme = theme.connect();
  watch(() => theme.appearance, applyColorScheme, { immediate: true, flush: "sync" });
});

onMounted(() => {
  // Startup recovery must finish even when the app initially opens behind
  // another window. The store only polls existing operations with a bounded budget.
  if (marketConnectorsEnabled) connectors.setOperationObservation(true, "app");
  applyUiZoom(uiZoomPercent.value);
  window.addEventListener("keydown", handleUiZoomShortcut);

  if (authoritativePermissionUiEnabled) {
    permissionLifecycle = createPermissionLifecycle(
      permissionStore,
      document,
      !demoFastLocalProfileEnabled,
    );
    void permissionLifecycle.start();
  }
});

onBeforeUnmount(() => {
  if (marketConnectorsEnabled) connectors.setOperationObservation(false, "app");
  disconnectTheme?.();
  window.removeEventListener("keydown", handleUiZoomShortcut);
  document.documentElement.style.removeProperty("zoom");
  document.documentElement.style.removeProperty("--yj-ui-scale");
  document.documentElement.style.removeProperty("--yj-layout-window-min-width");
  document.documentElement.style.removeProperty("--yj-layout-window-min-height");
  document.documentElement.style.removeProperty("--yj-ui-viewport-width");
  document.documentElement.style.removeProperty("--yj-ui-viewport-height");
  delete document.documentElement.dataset.uiZoomPercent;
  permissionLifecycle?.stop();
  void chatPermissionLifecycle.stop();
});
</script>

<template>
  <n-config-provider :theme="theme.appearance === 'dark' ? darkTheme : null" :theme-overrides="themeOverrides">
    <p
      class="app-zoom-announcement"
      role="status"
      aria-live="polite"
      aria-atomic="true"
    >界面缩放 {{ uiZoomPercent }}%</p>
    <n-message-provider>
      <n-dialog-provider>
        <n-notification-provider>
          <ScheduledUpdates v-if="localChatUiEnabled" />
          <ChatDeletionUpdates v-if="localChatUiEnabled" />
          <YjAppShell>
            <p v-if="marketAcceptance" role="status" class="market-acceptance-notice">本地连接器验收 · 独立数据 · {{ marketAcceptance }}</p>
            <RouterView v-slot="{ Component }">
              <KeepAlive v-if="canRenderCurrentRoute" :include="workflowShowcaseUiEnabled ? ['WorkflowPage'] : []" :max="1">
                <component :is="Component" />
              </KeepAlive>
            </RouterView>
          </YjAppShell>
        </n-notification-provider>
      </n-dialog-provider>
    </n-message-provider>
  </n-config-provider>
</template>

<style scoped>
.app-zoom-announcement {
  position: fixed;
  width: 1px;
  height: 1px;
  padding: 0;
  border: 0;
  margin: -1px;
  clip-path: inset(50%);
  overflow: hidden;
  white-space: nowrap;
}
</style>
