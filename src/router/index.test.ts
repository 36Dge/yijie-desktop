import { defineComponent } from "vue";
import { createMemoryHistory } from "vue-router";
import { describe, expect, it, vi } from "vitest";
import type { KnownCapability } from "../domain/permissions";
import {
  APP_ROUTE_RECORDS,
  createAppRouteRecords,
  createAppRouter,
  focusRouteHeading,
  syncRouteTitle,
  type AppPageLoaders,
  type RouterPermissionBoundary,
} from "./index";

function boundary(
  capabilities: readonly KnownCapability[],
  options: { enabled?: boolean; ready?: boolean } = {},
): RouterPermissionBoundary {
  return {
    enabled: options.enabled ?? true,
    ready: options.ready ?? true,
    ensureInitialized: vi.fn(async () => undefined),
    hasCapability: (capability) => capabilities.includes(capability),
  };
}

function pageLoaders(): {
  loaders: AppPageLoaders;
  chat: ReturnType<typeof vi.fn>;
  store: ReturnType<typeof vi.fn>;
  workflows: ReturnType<typeof vi.fn>;
} {
  const page = defineComponent({ template: "<h1>test page</h1>" });
  const chat = vi.fn(async () => page);
  const store = vi.fn(async () => page);
  const workflows = vi.fn(async () => page);
  return {
    chat,
    store,
    workflows,
    loaders: {
      chat,
      store,
      workflows,
      plugins: async () => page,
      settings: async () => page,
      accessDenied: async () => page,
    },
  };
}

describe("app router", () => {
  it.each([
    [["task.create", "task.read"] as const, "/chat", "chat"],
    [["task.read"] as const, "/settings", "settings"],
    [[] as const, "/settings", "settings"],
  ])("ROUTE-001 resolves the root policy for %j", async (capabilities, path, name) => {
    // This case verifies routing policy. Loading the entire chat page makes a
    // cold Vite transform consume its timeout; page rendering has its own tests.
    const router = createAppRouter(createMemoryHistory(), boundary(capabilities), pageLoaders().loaders, true);

    await router.push("/");
    await router.isReady();

    expect(router.currentRoute.value.path).toBe(path);
    expect(router.currentRoute.value.name).toBe(name);
  });

  it("ROUTE-002 keeps the default-off build on Settings core", async () => {
    const { loaders, chat } = pageLoaders();
    const router = createAppRouter(
      createMemoryHistory(),
      boundary(["task.create", "task.read"]),
      loaders,
      false,
    );

    await router.push("/");
    await router.isReady();
    expect(router.currentRoute.value.path).toBe("/settings");

    await router.push("/chat");
    expect(router.currentRoute.value.path).toBe("/settings");
    expect(chat).not.toHaveBeenCalled();
  });

  it("ROUTE-003 gives a session deep link task.read capability and never task.create", async () => {
    const router = createAppRouter(createMemoryHistory(), boundary(["task.read"]), undefined, true);
    const sessionId = "019c1a00-0000-7000-8000-000000000005";
    await router.push(`/chat/${sessionId}`);
    await router.isReady();
    expect(router.currentRoute.value.name).toBe("chat-session");
  });

  it.each([
    ["/chat", "chat", ["task.create"] as const],
    ["/settings", "settings", [] as const],
  ])("ROUTE-003 resolves the allowed direct entry %s", async (path, name, capabilities) => {
    const router = createAppRouter(createMemoryHistory(), boundary(capabilities), undefined, true);

    await router.push(path);
    await router.isReady();

    expect(router.currentRoute.value.path).toBe(path);
    expect(router.currentRoute.value.name).toBe(name);
  });

  it("ROUTE-004 redirects a denied deep link before its business page is instantiated", async () => {
    const { loaders, chat } = pageLoaders();
    const router = createAppRouter(createMemoryHistory(), boundary(["task.read"]), loaders, true);

    await router.push("/chat");
    await router.isReady();

    expect(router.currentRoute.value.path).toBe("/access-denied");
    expect(router.currentRoute.value.query).toEqual({ from: "/chat" });
    expect(chat).not.toHaveBeenCalled();
  });

  it("ROUTE-005 routes non-ready permission state to recovery without loading business pages", async () => {
    const { loaders, chat } = pageLoaders();
    const router = createAppRouter(
      createMemoryHistory(),
      boundary(["task.create"], { ready: false }),
      loaders,
      true,
    );

    await router.push("/chat");
    await router.isReady();

    expect(router.currentRoute.value.path).toBe("/settings");
    expect(chat).not.toHaveBeenCalled();
  });

  it("keeps personal account redirects and old settings links out of the diagnostic page", async () => {
    vi.stubEnv("VITE_YIJIE_ENV", "local");
    vi.stubEnv("VITE_YIJIE_LOGIN_PROFILE", "phone_sms");
    vi.stubEnv("VITE_YIJIE_LOCAL_PROFILE", "");
    vi.resetModules();
    try {
      const { createAppRouter: accountRouter } = await import("./index");
      const { loaders, chat } = pageLoaders();
      const settings = vi.fn(loaders.settings);
      const pages = { ...loaders, settings };
      const active = accountRouter(createMemoryHistory(), boundary(["task.create"]), pages, true);
      await active.push("/settings");
      expect(active.currentRoute.value.path).toBe("/chat");
      chat.mockClear();
      const closed = accountRouter(createMemoryHistory(), boundary([], { ready: false }), pages, true);
      await closed.push("/chat");
      expect(closed.currentRoute.value.path).toBe("/access-denied");
      await closed.push("/settings");
      expect(closed.currentRoute.value.path).toBe("/access-denied");
      expect(chat).not.toHaveBeenCalled();
      expect(settings).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllEnvs();
      vi.resetModules();
    }
  });

  it("ROUTE-006 exposes no route for unpublished business modules", () => {
    expect(APP_ROUTE_RECORDS.map((route) => route.path)).toEqual([
      "/",
      "/scheduled-tasks",
      "/settings",
      "/access-denied",
    ]);
    expect(APP_ROUTE_RECORDS.map((route) => route.path)).not.toEqual(
      expect.arrayContaining(["/tasks", "/store", "/workflows", "/plugins", "/knowledge"]),
    );
  });

  it("FEAT-150 registers and protects the local store showcase", async () => {
    const deniedPages = pageLoaders();
    const allowed = createAppRouter(
      createMemoryHistory(),
      boundary(["store.read"]),
      undefined,
      true,
      true,
      true,
    );
    await allowed.push("/store");
    await allowed.isReady();
    expect(allowed.currentRoute.value).toMatchObject({
      path: "/store",
      name: "store",
      meta: { navKey: "store", documentTitle: "我的店铺 · 易界 AI" },
    });

    const denied = createAppRouter(
      createMemoryHistory(),
      boundary(["task.read"]),
      deniedPages.loaders,
      true,
      true,
      true,
    );
    await denied.push("/store");
    await denied.isReady();
    expect(denied.currentRoute.value.path).toBe("/access-denied");
    expect(deniedPages.store).not.toHaveBeenCalled();
  });

  it("FEAT-150 keeps /store closed outside the exact local feature profile", async () => {
    const router = createAppRouter(
      createMemoryHistory(),
      boundary(["store.read"]),
      undefined,
      true,
      true,
      false,
    );
    await router.push("/store");
    await router.isReady();
    expect(router.currentRoute.value.path).toBe("/settings");
  });

  it("FEAT-151 registers and protects the local workflow showcase", async () => {
    const deniedPages = pageLoaders();
    const allowed = createAppRouter(
      createMemoryHistory(),
      boundary(["workspace.use"]),
      undefined,
      true,
      true,
      true,
      true,
    );
    await allowed.push("/workflows");
    await allowed.isReady();
    expect(allowed.currentRoute.value).toMatchObject({
      path: "/workflows",
      name: "workflows",
      meta: { navKey: "workspace", documentTitle: "工作流 · 易界 AI" },
    });

    const denied = createAppRouter(
      createMemoryHistory(),
      boundary(["task.read"]),
      deniedPages.loaders,
      true,
      true,
      true,
      true,
    );
    await denied.push("/workflows");
    await denied.isReady();
    expect(denied.currentRoute.value.path).toBe("/access-denied");
    expect(deniedPages.workflows).not.toHaveBeenCalled();
  });

  it("FEAT-151 keeps /workflows closed outside the exact local feature profile", async () => {
    const router = createAppRouter(
      createMemoryHistory(),
      boundary(["workspace.use"]),
      undefined,
      true,
      true,
      true,
      false,
    );
    await router.push("/workflows");
    await router.isReady();
    expect(router.currentRoute.value.path).toBe("/settings");
  });

  it("FEAT-129 protects the local Skill marketplace with plugin.read", async () => {
    const allowed = createAppRouter(
      createMemoryHistory(),
      boundary(["plugin.read"]),
      undefined,
      true,
      true,
    );
    await allowed.push("/plugins");
    await allowed.isReady();
    expect(allowed.currentRoute.value.name).toBe("plugins");

    const denied = createAppRouter(
      createMemoryHistory(),
      boundary(["plugin.manage"]),
      undefined,
      true,
      true,
    );
    await denied.push("/plugins");
    await denied.isReady();
    expect(denied.currentRoute.value.path).toBe("/access-denied");
  });

  it("FEAT-129 keeps /plugins closed outside the exact local feature profile", async () => {
    const router = createAppRouter(
      createMemoryHistory(),
      boundary(["plugin.read"]),
      undefined,
      true,
      false,
    );
    await router.push("/plugins");
    await router.isReady();
    expect(router.currentRoute.value.path).toBe("/settings");
  });

  it("ROUTE-007 keeps route names, navigation keys, and document titles aligned", () => {
    expect(
      createAppRouteRecords(undefined, true).filter((route) => route.path !== "/").map((route) => ({
        path: route.path,
        name: route.name,
        navKey: route.meta?.navKey,
        documentTitle: route.meta?.documentTitle,
      })),
    ).toEqual([
      {
        path: "/chat",
        name: "chat",
        navKey: "newTask",
        documentTitle: "新建任务 · 易界 AI",
      },
      {
        path: "/chat/:sessionId",
        name: "chat-session",
        navKey: "newTask",
        documentTitle: "任务对话 · 易界 AI",
      },
      {
        path: "/scheduled-tasks",
        name: "scheduled-tasks",
        navKey: "scheduledTask",
        documentTitle: "定时任务 · 易界 AI",
      },
      {
        path: "/settings",
        name: "settings",
        navKey: "settings",
        documentTitle: "设置 · 易界 AI",
      },
      {
        path: "/access-denied",
        name: "access-denied",
        navKey: undefined,
        documentTitle: "无权访问 · 易界 AI",
      },
    ]);
  });

  it("FEAT-129 registers the local marketplace title and navigation key", () => {
    expect(createAppRouteRecords(undefined, true, true).find((route) => route.path === "/plugins"))
      .toMatchObject({
        name: "plugins",
        meta: { navKey: "plugin", documentTitle: "Skill 广场 · 易界 AI" },
      });
  });

  it("FEAT-150 registers the store title and navigation key", () => {
    expect(createAppRouteRecords(undefined, true, true, true).find((route) => route.path === "/store"))
      .toMatchObject({
        name: "store",
        meta: { navKey: "store", documentTitle: "我的店铺 · 易界 AI" },
      });
  });

  it("FEAT-151 registers the workflow title and navigation key", () => {
    expect(createAppRouteRecords(undefined, true, true, true, true).find((route) => route.path === "/workflows"))
      .toMatchObject({
        name: "workflows",
        meta: { navKey: "workspace", documentTitle: "工作流 · 易界 AI" },
      });
  });

  it("ROUTE-008 synchronizes the title and focuses the route heading", () => {
    const focus = vi.fn();
    const heading = { focus, tabIndex: 0 };
    const routeDocument = {
      title: "",
      querySelector: vi.fn(() => heading),
    } as unknown as Document;

    syncRouteTitle({ documentTitle: "任务对话 · 易界 AI" }, routeDocument);
    focusRouteHeading(routeDocument);

    expect(routeDocument.title).toBe("任务对话 · 易界 AI");
    expect(routeDocument.querySelector).toHaveBeenCalledWith("main h1");
    expect(heading.tabIndex).toBe(-1);
    expect(focus).toHaveBeenCalledWith({ preventScroll: true });
  });
});
