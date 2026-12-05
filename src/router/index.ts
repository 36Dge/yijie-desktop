import { nextTick, type Component } from "vue";
import {
  createMemoryHistory,
  createRouter,
  createWebHistory,
  type RouteLocationNormalized,
  type RouteMeta,
  type RouteRecordRaw,
  type RouterHistory,
} from "vue-router";
import {
  requiredCapabilityForPath,
  resolveRootRoute,
  type PermissionPolicySnapshot,
} from "../authorization/app-permission-policy";
import { authoritativePermissionUiEnabled } from "../authorization/permission-ui-config";
import { localChatUiEnabled } from "../authorization/chat-ui-config";
import { skillMarketplaceUiEnabled } from "../authorization/skill-marketplace-ui-config";
import { expertsUiEnabled } from "../authorization/experts-ui-config";
import { storeShowcaseUiEnabled } from "../authorization/store-showcase-ui-config";
import { workflowShowcaseUiEnabled } from "../authorization/workflow-showcase-ui-config";
import { personalLoginEnabled } from "../authorization/personal-profile";
import { marketConnectorsEnabled } from "../api/market-connectors-client";
import type { KnownCapability } from "../domain/permissions";
import { usePermissionStore } from "../stores/permission.store";

const RootRoutePage: Component = { render: () => null };

export interface AppPageLoaders {
  scheduledTasks?: () => Promise<Component>;
  chat: () => Promise<Component>;
  store: () => Promise<Component>;
  workflows: () => Promise<Component>;
  workflowEditor?: () => Promise<Component>;
  plugins: () => Promise<Component>;
  connectors?: () => Promise<Component>;
  settings?: () => Promise<Component>;
  accessDenied: () => Promise<Component>;
}

const APP_PAGE_LOADERS: AppPageLoaders = {
  scheduledTasks: async () => (await import("../pages/schedules/ScheduledTasksPage.vue")).default,
  chat: async () => (await import("../pages/chat/upcoming/ChatVersionsPage.vue")).default,
  store: async () => personalLoginEnabled
    ? (await import("../pages/store/PersonalStorePage.vue")).default
    : (await import("../pages/store/StorePage.vue")).default,
  workflows: async () => (await import("../pages/workflows/WorkflowPage.vue")).default,
  workflowEditor: async () => (await import("../pages/workflows/WorkflowEditorPage.vue")).default,
  plugins: async () => expertsUiEnabled
    ? (await import("../pages/plugins/ExtensionsPage.vue")).default
    : (await import("../pages/plugins/SkillMarketplacePage.vue")).default,
  connectors: async () => (await import("../pages/connectors/ConnectorPage.vue")).default,
  accessDenied: async () => (await import("../pages/access/AccessDeniedPage.vue")).default,
};

export interface RouterPermissionBoundary {
  readonly enabled: boolean;
  readonly ready: boolean;
  ensureInitialized(): Promise<void>;
  hasCapability(capability: KnownCapability): boolean;
}

const productionPermissionBoundary: RouterPermissionBoundary = {
  get enabled() {
    return authoritativePermissionUiEnabled;
  },
  get ready() {
    return usePermissionStore().isReady;
  },
  async ensureInitialized() {
    await usePermissionStore().ensureInitialized();
  },
  hasCapability(capability) {
    return usePermissionStore().hasCapability(capability);
  },
};

function policySnapshot(boundary: RouterPermissionBoundary): PermissionPolicySnapshot {
  return {
    enabled: boundary.enabled,
    ready: boundary.ready,
    hasCapability: (capability) => boundary.hasCapability(capability),
  };
}

export function createAppRouteRecords(
  pageLoaders: AppPageLoaders = APP_PAGE_LOADERS,
  chatUiEnabled = localChatUiEnabled,
  skillUiEnabled = skillMarketplaceUiEnabled,
  storeUiEnabled = storeShowcaseUiEnabled,
  workflowUiEnabled = workflowShowcaseUiEnabled,
  connectorsUiEnabled = marketConnectorsEnabled,
): readonly RouteRecordRaw[] {
  const records: RouteRecordRaw[] = [
    {
      path: "/",
      name: "root",
      component: RootRoutePage,
      meta: { documentTitle: "易界 AI" },
    },
  ];
  if (chatUiEnabled) records.push(
    {
      path: "/chat",
      name: "chat",
      component: pageLoaders.chat,
      meta: {
        navKey: "newTask",
        documentTitle: "新建任务 · 易界 AI",
      },
    },
    {
      path: "/chat/:sessionId",
      name: "chat-session",
      component: pageLoaders.chat,
      meta: {
        navKey: "newTask",
        documentTitle: "任务对话 · 易界 AI",
      },
    },
  );
  records.push({ path: "/scheduled-tasks", name: "scheduled-tasks", component: pageLoaders.scheduledTasks ?? APP_PAGE_LOADERS.scheduledTasks!, meta: { navKey: "scheduledTask", documentTitle: "定时任务 · 易界 AI" } });
  if (skillUiEnabled) records.push({
    path: "/plugins",
    name: "plugins",
    component: pageLoaders.plugins,
    meta: {
      navKey: "plugin",
      documentTitle: expertsUiEnabled ? "扩展 · 易界 AI" : "Skill 广场 · 易界 AI",
    },
  });
  if (connectorsUiEnabled) records.push({
    path: "/connectors",
    name: "connectors",
    component: pageLoaders.connectors ?? APP_PAGE_LOADERS.connectors!,
    meta: { navKey: "connectors", documentTitle: "连接器 · 易界 AI" },
  });
  if (storeUiEnabled) records.push({
    path: "/store",
    name: "store",
    component: pageLoaders.store,
    meta: {
      navKey: "store",
      documentTitle: "我的店铺 · 易界 AI",
    },
  });
  if (workflowUiEnabled) records.push({
    path: "/workflows",
    name: "workflows",
    component: pageLoaders.workflows,
    meta: {
      navKey: "workspace",
      documentTitle: "工作流 · 易界 AI",
    },
  });
  if (workflowUiEnabled) records.push({ path: "/workflows/new", redirect: { path: "/workflows", query: { create: "1" } } });
  if (workflowUiEnabled) records.push({
    path: "/workflows/:workflowId",
    name: "workflow-editor",
    component: pageLoaders.workflowEditor ?? APP_PAGE_LOADERS.workflowEditor!,
    props: true,
    meta: { navKey: "workspace", documentTitle: "编辑工作流 · 易界 AI" },
  });
  records.push(
    // Match the entry point at build time so the account bundle omits the diagnostic page.
    import.meta.env.VITE_YIJIE_LOGIN_PROFILE === "phone_sms" ? { path: "/settings", name: "settings", redirect: "/" } : {
      path: "/settings",
      name: "settings",
      component: pageLoaders.settings ?? (async () => (await import("../pages/settings/SettingsPage.vue")).default),
      meta: {
        navKey: "settings",
        documentTitle: "设置 · 易界 AI",
      },
    },
    {
      path: "/access-denied",
      name: "access-denied",
      component: pageLoaders.accessDenied,
      meta: { documentTitle: "无权访问 · 易界 AI" },
    },
  );
  return records;
}

export const APP_ROUTE_RECORDS = createAppRouteRecords();

export function syncRouteTitle(routeMeta: RouteMeta, routeDocument: Document): void {
  if (typeof routeMeta.documentTitle === "string") {
    routeDocument.title = routeMeta.documentTitle;
  }
}

export function focusRouteHeading(routeDocument: Document): void {
  const heading = routeDocument.querySelector<HTMLElement>("main h1");

  if (!heading) {
    return;
  }

  heading.tabIndex = -1;
  heading.focus({ preventScroll: true });
}

function isExtensionTabNavigation(to: RouteLocationNormalized, from: RouteLocationNormalized): boolean {
  if (to.path !== "/plugins" || from.path !== to.path || to.hash !== from.hash) return false;
  if (to.query.tab !== "skills" && to.query.tab !== "experts") return false;
  if (from.query.tab !== undefined && from.query.tab !== "skills" && from.query.tab !== "experts") return false;
  const keys = new Set([...Object.keys(to.query), ...Object.keys(from.query)]);
  return [...keys].every(key => key === "tab" || JSON.stringify(to.query[key]) === JSON.stringify(from.query[key]));
}

export function createAppRouter(
  history: RouterHistory,
  permissionBoundary: RouterPermissionBoundary = productionPermissionBoundary,
  pageLoaders: AppPageLoaders = APP_PAGE_LOADERS,
  chatUiEnabled = localChatUiEnabled,
  skillUiEnabled = skillMarketplaceUiEnabled,
  storeUiEnabled = storeShowcaseUiEnabled,
  workflowUiEnabled = workflowShowcaseUiEnabled,
  connectorsUiEnabled = marketConnectorsEnabled,
) {
  const appRouter = createRouter({
    history,
    routes: createAppRouteRecords(
      pageLoaders,
      chatUiEnabled,
      skillUiEnabled,
      storeUiEnabled,
      workflowUiEnabled,
      connectorsUiEnabled,
    ),
  });

  appRouter.beforeEach(async (route) => {
    if (route.path === "/") {
      if (permissionBoundary.enabled) {
        await permissionBoundary.ensureInitialized();
      }
      const home = resolveRootRoute({ ...policySnapshot(permissionBoundary), chatUiEnabled });
      return personalLoginEnabled && home === "/settings" ? "/access-denied" : home;
    }

    if (!chatUiEnabled && (route.path === "/chat" || route.path.startsWith("/chat/"))) {
      return { path: "/settings", replace: true };
    }
    if (!skillUiEnabled && route.path === "/plugins") {
      return { path: "/settings", replace: true };
    }
    if (!storeUiEnabled && route.path === "/store") {
      return { path: "/settings", replace: true };
    }
    if (!workflowUiEnabled && (route.path === "/workflows" || route.path.startsWith("/workflows/"))) {
      return { path: "/settings", replace: true };
    }
    if (!connectorsUiEnabled && route.path === "/connectors") return { path: "/settings", replace: true };

    const requiredCapability = requiredCapabilityForPath(route.path);
    if (requiredCapability === null) {
      return true;
    }
    if (!permissionBoundary.enabled) {
      return { path: "/settings", replace: true };
    }

    await permissionBoundary.ensureInitialized();
    if (!permissionBoundary.ready) {
      return { path: "/settings", replace: true };
    }
    if (!permissionBoundary.hasCapability(requiredCapability)) {
      return {
        path: "/access-denied",
        query: { from: route.path },
        replace: true,
      };
    }
    return true;
  });

  appRouter.afterEach((route, from, failure) => {
    if (failure || typeof document === "undefined") {
      return;
    }

    syncRouteTitle(route.meta, document);
    // The page-owned tab control already manages focus for this in-page change.
    // Context/deep-link changes and all other navigation still focus the heading.
    if (expertsUiEnabled && isExtensionTabNavigation(route, from)) return;
    void nextTick(() => focusRouteHeading(document));
  });

  return appRouter;
}

const defaultHistory =
  typeof window === "undefined" ? createMemoryHistory() : createWebHistory();

export const router = createAppRouter(defaultHistory);
