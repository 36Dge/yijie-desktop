// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vitest";
import type { KnownCapability } from "../domain/permissions";
import { canRenderProtectedPath, resolveNavigationVisibility } from "./app-permission-policy";

afterEach(() => {
  vi.unstubAllEnvs();
  vi.resetModules();
});

it("registers the daily product routes for a local personal account and respects its current grants", async () => {
  vi.stubEnv("VITE_YIJIE_ENV", "local");
  vi.stubEnv("VITE_YIJIE_LOCAL_PROFILE", "");
  vi.stubEnv("VITE_YIJIE_LOGIN_PROFILE", "phone_sms");
  vi.stubEnv("VITE_YIJIE_ACCOUNT_CANDIDATE", "true");
  for (const key of ["CHAT_LOCAL_UI", "SKILL_MARKETPLACE_UI", "WORKFLOW", "MARKET_CONNECTORS"]) {
    vi.stubEnv(`VITE_YIJIE_${key}_ENABLED`, "true");
  }
  const [{ createAppRouteRecords }, { storeShowcaseUiEnabled }, { workflowShowcaseUiEnabled },
    { marketConnectorsEnabled }, { skillMarketplaceUiEnabled }, { localChatUiEnabled }] = await Promise.all([
    import("../router"), import("./store-showcase-ui-config"), import("./workflow-showcase-ui-config"),
    import("../api/market-connectors-client"), import("./skill-marketplace-ui-config"), import("./chat-ui-config"),
  ]);
  const grants = new Set<KnownCapability>(["task.create", "task.read", "workspace.use", "store.read", "schedule.read", "plugin.read", "connector.read"]);
  const policy = { enabled: true, ready: true, chatUiEnabled: localChatUiEnabled, skillMarketplaceUiEnabled,
    storeShowcaseUiEnabled, workflowShowcaseUiEnabled, connectorsUiEnabled: marketConnectorsEnabled,
    hasCapability: (key: KnownCapability) => grants.has(key) };
  const routes = createAppRouteRecords().map(route => route.path);
  for (const path of ["/chat", "/store", "/workflows", "/plugins", "/connectors", "/scheduled-tasks"]) {
    expect(routes, path).toContain(path);
    expect(canRenderProtectedPath(path, policy), path).toBe(true);
  }
  expect(Object.values(resolveNavigationVisibility(policy)).every(Boolean)).toBe(true);
  grants.delete("workspace.use");
  grants.delete("connector.read");
  const menu = resolveNavigationVisibility(policy);
  expect(menu.store).toBe(true);
  expect(menu.workspace).toBe(false);
  expect(menu.connectors).toBe(false);
  for (const path of ["/workflows", "/workflows/example", "/connectors"]) {
    expect(canRenderProtectedPath(path, policy), path).toBe(false);
  }
});
