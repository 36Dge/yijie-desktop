// @vitest-environment happy-dom
import { mount, flushPromises } from "@vue/test-utils";
import { createPinia } from "pinia";
import { afterEach, expect, it, vi } from "vitest";
import Login from "./PersonalLoginApp.vue";
import { personalPageReloadEvent } from "../../authorization/personal-profile";
import { personalLogoutEvent } from "../../authorization/personal-logout";
import { personalAccountLabel } from "../../authorization/personal-workspace";
import { PermissionClientError } from "../../api/permission-client";

const { invoke, usePermissionStore, replace } = vi.hoisted(() => ({
  invoke: vi.fn(), usePermissionStore: vi.fn(), replace: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke, Channel: class {} }));
vi.mock("../../App.vue", () => ({ default: { template: "<main>新建任务</main>" } }));
vi.mock("../../router", () => ({ router: { install() {}, replace, isReady: async () => {} } }));
vi.mock("../../stores/permission.store", () => ({ usePermissionStore }));
afterEach(() => { vi.resetAllMocks(); });

const pageMayReload = () => window.dispatchEvent(new Event(personalPageReloadEvent, { cancelable: true }));
const mountLogin = () => mount(Login, { global: { plugins: [createPinia()] } });

function pendingRestore() {
  type Session = { nickname: string | null };
  let resolve!: (session: Session) => void;
  const promise = new Promise<Session>(done => { resolve = done; });
  return { promise, resolve };
}

it("shows the welcome title and keeps both policy labels inert", async () => {
  invoke.mockImplementation(async op => op === "personal_restore_session" ? null : false);
  const wrapper = mountLogin();
  try {
    await flushPromises();
    expect(wrapper.get("h1").text()).toBe("欢迎来到易界 AI");
    const footer = wrapper.get("footer");
    const labels = footer.findAll(".policy-label");
    expect(labels.map(label => label.text())).toEqual(["隐私政策", "服务条款"]);
    expect(footer.find("button, a, [tabindex], [role=button], [role=link]").exists()).toBe(false);
    const callsBeforeClick = invoke.mock.calls.length;
    for (const label of labels) {
      await label.trigger("click");
      expect(wrapper.find("dialog, [role=dialog]").exists()).toBe(false);
      expect(wrapper.get("button.primary").text()).toBe("登录");
      expect(invoke).toHaveBeenCalledTimes(callsBeforeClick);
    }
  } finally {
    wrapper.unmount();
  }
});

it("waits for a click, copies the pending link, and retires old attempts on restart or cancel", async () => {
  const attempts: { ready: (id: number) => void; finish: () => void }[] = [];
  invoke.mockImplementation((op: string, args) => {
    if (op === "personal_restore_session") return Promise.resolve(null);
    if (op === "personal_qualification_enabled") return Promise.resolve(false);
    if (op === "personal_login") return new Promise<void>(finish => {
      attempts.push({ ready: args.onLinkReady.onmessage, finish });
    });
    if (op === "personal_cancel_login" || op === "personal_copy_login_link") return Promise.resolve();
    throw new Error("unexpected business request before login");
  });
  const wrapper = mountLogin();
  const button = (name: string) => wrapper.findAll("button").find(item => item.text() === name)!;
  try {
    await flushPromises();
    expect(attempts).toHaveLength(0);
    expect(pageMayReload()).toBe(true);
    expect(wrapper.get("img").attributes("alt")).toBe("易界水獭");
    await button("登录").trigger("click");
    expect(button("登录中…").element.disabled).toBe(true);
    expect(pageMayReload()).toBe(false);
    expect(button("复制登录链接").element.disabled).toBe(true);
    attempts[0].ready(1);
    await flushPromises();
    await button("复制登录链接").trigger("click");
    expect(invoke).toHaveBeenCalledWith("personal_copy_login_link", { attempt: 1 });
    expect(wrapper.get('[role="status"]').text()).toContain("已复制");
    await button("重新发起登录").trigger("click");
    await flushPromises();
    expect(attempts).toHaveLength(2);
    attempts[0].ready(1);
    attempts[0].finish();
    await flushPromises();
    expect(button("复制登录链接").element.disabled).toBe(true);
    attempts[1].ready(2);
    await flushPromises();
    await button("复制登录链接").trigger("click");
    expect(invoke).toHaveBeenCalledWith("personal_copy_login_link", { attempt: 2 });
    await button("取消登录").trigger("click");
    attempts[1].finish();
    await flushPromises();
    expect(wrapper.get('[role="status"]').text()).toContain("已取消");
    expect(button("登录").element.disabled).toBe(false);
    expect(pageMayReload()).toBe(true);
    expect(invoke.mock.calls.map(([op]) => op)).not.toContain("personal_open_workspace");
  } finally {
    wrapper.unmount();
  }
});

it("returns to the guide when the user goes back from the browser", async () => {
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session") return null;
    if (op === "personal_login") throw { code: "native_auth_login_cancelled" };
    return false;
  });
  const wrapper = mountLogin();
  try {
    await flushPromises();
    await wrapper.get("button").trigger("click");
    await flushPromises();
    expect(wrapper.get('[role="status"]').text()).toContain("已取消");
    expect(wrapper.get("button").text()).toBe("登录");
  } finally {
    wrapper.unmount();
  }
});

it("opens the verified personal workspace when the account has several memberships", async () => {
  const tenant = "2cb364ee-f10a-4c2f-a15f-ceb238b01a3d";
  const workspace = { tenant_id: tenant, user_id: "0ae94c93-4285-4539-ab57-656f41dfbd5b" };
  invoke.mockImplementation(async (action: string) => {
    if (action === "personal_restore_session") return null;
    if (action === "personal_qualification_enabled") return false;
    if (action === "personal_read_transfer_preview" || action === "personal_migration_preferences") return null;
    if (action === "personal_login") return;
    if (action === "personal_open_workspace") return workspace;
    throw Error("unexpected account operation");
  });
  const permissions = {
    phase: "tenant-selection-required", isReady: false, selectedTenantId: "",
    ensureInitialized: async () => {}, hasCapability: (key: string) => key === "task.create",
    selectTenant: vi.fn(async (id: string) => {
      permissions.selectedTenantId = id;
      permissions.isReady = true;
    }),
  };
  usePermissionStore.mockReturnValue(permissions);
  const wrapper = mountLogin();
  try {
    await flushPromises();
    await wrapper.get("button").trigger("click");
    await vi.waitFor(() => expect(replace).toHaveBeenCalledWith("/chat"));
    expect(permissions.selectTenant).toHaveBeenCalledExactlyOnceWith(tenant);
    expect(pageMayReload()).toBe(false);
    expect(personalAccountLabel()).toBe("用户");
    expect(invoke).toHaveBeenCalledWith("personal_open_workspace", { selected: null });
  } finally {
    wrapper.unmount();
  }
});

it("lets a receiver retry the workspace after handover with the existing login", async () => {
  const workspace = { tenant_id: "2cb364ee-f10a-4c2f-a15f-ceb238b01a3d", user_id: "0ae94c93-4285-4539-ab57-656f41dfbd5b" };
  let pending = true;
  invoke.mockImplementation(async (action: string) => {
    if (action === "personal_login") return "用户(138****0001)";
    if (action === "personal_open_workspace") {
      if (pending) throw { code: "native_auth_handover_pending" };
      return workspace;
    }
    if (action === "personal_qualification_enabled") return false;
    return null;
  });
  usePermissionStore.mockReturnValue({ ensureInitialized: vi.fn(), isReady: true,
    selectedTenantId: workspace.tenant_id, hasCapability: () => true });
  const wrapper = mountLogin();
  try {
    await flushPromises();
    await wrapper.get("button").trigger("click");
    await flushPromises();
    expect(wrapper.get('[role="status"]').text()).toContain("你的资料正在交接");
    expect(pageMayReload()).toBe(false);
    expect(wrapper.findAll("button").some(button => button.text() === "切换账号")).toBe(true);
    expect(replace).not.toHaveBeenCalled();
    pending = false;
    await wrapper.get("button").trigger("click");
    await vi.waitFor(() => expect(replace).toHaveBeenCalledWith("/chat"));
    expect(personalAccountLabel()).toBe("用户(138****0001)");
    expect(invoke).toHaveBeenCalledWith("personal_login", expect.objectContaining({includeNickname: true}));
    expect(invoke.mock.calls.filter(([op]) => op === "personal_login")).toHaveLength(1);
  } finally {
    wrapper.unmount();
  }
});

it("resumes a saved account through the verified workspace without opening the browser", async () => {
  const workspace = { tenant_id: "2cb364ee-f10a-4c2f-a15f-ceb238b01a3d", user_id: "0ae94c93-4285-4539-ab57-656f41dfbd5b" };
  const restored = pendingRestore();
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session") return restored.promise;
    if (op === "personal_open_workspace") return workspace;
    if (op === "personal_qualification_enabled") return false;
    if (op === "personal_read_transfer_preview" || op === "personal_migration_preferences") return null;
    throw Error("unexpected account operation");
  });
  usePermissionStore.mockReturnValue({ ensureInitialized: vi.fn(), isReady: true,
    selectedTenantId: workspace.tenant_id, hasCapability: (key: string) => key === "task.create" });
  const wrapper = mountLogin();
  try {
    expect(wrapper.get('[role="status"]').text()).toBe("正在恢复登录…");
    expect(wrapper.find("button").exists()).toBe(false);
    expect(pageMayReload()).toBe(false);
    expect(invoke).not.toHaveBeenCalledWith("personal_open_workspace", expect.anything());
    restored.resolve({ nickname: "用户(138****0001)" });
    await vi.waitFor(() => expect(replace).toHaveBeenCalledWith("/chat"));
    expect(personalAccountLabel()).toBe("用户(138****0001)");
    expect(invoke).toHaveBeenCalledWith("personal_open_workspace", { selected: null });
    expect(invoke.mock.calls.map(([op]) => op)).not.toContain("personal_login");
  } finally {
    wrapper.unmount();
  }
});

it.each([
  ["native_auth_transport_failed", "账号服务"],
  ["native_auth_secure_storage_unavailable", "钥匙串"],
])("retries session restoration after %s", async (code, reason) => {
  let attempts = 0;
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session" && ++attempts === 1) throw { code };
    return null;
  });
  const wrapper = mountLogin();
  try {
    await flushPromises();
    expect(wrapper.get('[role="status"]').text()).toContain(reason);
    const retry = wrapper.get("button.primary");
    expect(retry.text()).toBe("重试恢复登录");
    await retry.trigger("click");
    await flushPromises();
    expect(attempts).toBe(2);
    expect(wrapper.get("button.primary").text()).toBe("登录");
    const operations = invoke.mock.calls.map(([op]) => op);
    expect(operations).not.toContain("personal_login");
    expect(operations).not.toContain("personal_logout");
    expect(operations).not.toContain("personal_open_workspace");
  } finally {
    wrapper.unmount();
  }
});

it("keeps the workspace closed when logout overtakes startup restoration", async () => {
  const restored = pendingRestore();
  invoke.mockImplementation(async (op: string) => op === "personal_restore_session" ? restored.promise : null);
  const wrapper = mountLogin();
  try {
    window.dispatchEvent(new Event(personalLogoutEvent));
    restored.resolve({ nickname: null });
    await flushPromises();
    expect(invoke).toHaveBeenCalledWith("personal_logout");
    expect(invoke.mock.calls.map(([op]) => op)).not.toContain("personal_open_workspace");
    expect(personalAccountLabel()).toBe("");
    expect(replace).not.toHaveBeenCalled();
  } finally {
    wrapper.unmount();
  }
});

const workspace = { tenant_id: "2cb364ee-f10a-4c2f-a15f-ceb238b01a3d", user_id: "0ae94c93-4285-4539-ab57-656f41dfbd5b" };

it("returns a signed-in window to the welcome page and opens a different account from its login button", async () => {
  const second = { tenant_id: "e27ac03b-8ce5-42f3-bf97-1c54d542d64c", user_id: "96033b8a-0cfe-448e-bff8-f2ea53639189" };
  let active = workspace;
  let finishLogout!: () => void;
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session") return { nickname: "第一个账号" };
    if (op === "personal_open_workspace") return active;
    if (op === "personal_logout") return new Promise<void>(resolve => { finishLogout = resolve; });
    if (op === "personal_login") {
      active = second;
      return "第二个账号";
    }
    return null;
  });
  usePermissionStore.mockImplementation(() => ({ phase: "ready", ensureInitialized: vi.fn(), isReady: true,
    selectedTenantId: active.tenant_id, hasCapability: () => true }));
  const wrapper = mountLogin();
  try {
    await vi.waitFor(() => expect(wrapper.text()).toContain("新建任务"));
    expect(personalAccountLabel()).toBe("第一个账号");
    window.history.replaceState(null, "", "/chat");
    window.dispatchEvent(new Event(personalLogoutEvent));
    window.dispatchEvent(new Event(personalLogoutEvent));
    await flushPromises();
    expect(wrapper.text()).not.toContain("新建任务");
    expect(wrapper.get('[role="status"]').text()).toContain("正在安全退出账号");
    expect(wrapper.find("button.primary").exists()).toBe(false);
    expect(personalAccountLabel()).toBe("");

    finishLogout();
    await flushPromises();
    expect(window.location.pathname).toBe("/login");
    expect(wrapper.get("h1").text()).toBe("欢迎来到易界 AI");
    expect(wrapper.get("button.primary").text()).toBe("登录");
    expect(invoke.mock.calls.filter(([op]) => op === "personal_logout")).toHaveLength(1);
    expect(invoke.mock.calls.map(([op]) => op)).not.toContain("personal_login");
    await wrapper.get("button.primary").trigger("click");
    await vi.waitFor(() => expect(wrapper.text()).toContain("新建任务"));
    expect(personalAccountLabel()).toBe("第二个账号");
    expect(usePermissionStore).toHaveBeenCalledTimes(2);
  } finally {
    wrapper.unmount();
  }
});

it.each(["restored", "interactive"])("opens a %s workspace without an interrupting action", async entry => {
  let finishOpening!: (value: typeof workspace) => void;
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session") return entry === "restored" ? { nickname: null } : null;
    if (op === "personal_open_workspace") return new Promise<typeof workspace>(resolve => { finishOpening = resolve; });
    return null;
  });
  usePermissionStore.mockReturnValue({ phase: "ready", ensureInitialized: vi.fn(), isReady: true,
    selectedTenantId: workspace.tenant_id, hasCapability: () => true });
  const wrapper = mountLogin();
  try {
    await flushPromises();
    if (entry === "interactive") await wrapper.get("button.primary").trigger("click");
    await flushPromises();
    expect(wrapper.get('[role="status"]').text()).toBe("正在打开个人工作空间…");
    expect(wrapper.find("button").exists()).toBe(false);
    expect(document.querySelector('[role="alertdialog"]')).toBeNull();
    finishOpening(workspace);
    await vi.waitFor(() => expect(wrapper.text()).toContain("新建任务"));
    expect(invoke).not.toHaveBeenCalledWith("personal_cancel_login");
    expect(invoke).not.toHaveBeenCalledWith("personal_logout");
  } finally {
    wrapper.unmount();
  }
});

it("asks before switching accounts after workspace opening fails", async () => {
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session") return { nickname: null };
    if (op === "personal_open_workspace") throw { code: "native_auth_transport_failed" };
    return null;
  });
  const wrapper = mountLogin();
  const dialog = () => {
    const element = document.querySelector<HTMLElement>('[role="alertdialog"]');
    return element && getComputedStyle(element).display !== "none" ? element : null;
  };
  const clickSwitch = () => wrapper.get('button[aria-haspopup="dialog"]').trigger("click");
  try {
    await flushPromises();
    await clickSwitch();
    await vi.waitFor(() => expect(dialog()).not.toBeNull());
    dialog()!.querySelector<HTMLButtonElement>(".logout-dialog__cancel")!.click();
    await vi.waitFor(() => expect(dialog()).toBeNull());
    expect(invoke).not.toHaveBeenCalledWith("personal_logout");
    expect(wrapper.get("button.primary").text()).toBe("重试打开工作空间");
    await clickSwitch();
    await vi.waitFor(() => expect(dialog()).not.toBeNull());
    dialog()!.querySelector<HTMLButtonElement>(".logout-dialog__confirm")!.click();
    await flushPromises();
    expect(invoke).toHaveBeenCalledWith("personal_logout");
    expect(replace).not.toHaveBeenCalled();
  } finally {
    wrapper.unmount();
  }
});

async function restoredAccountPermissions() {
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session") return { nickname: null };
    if (op === "personal_open_workspace") return workspace;
    return null;
  });
  const { createPermissionStoreDefinition } =
    await vi.importActual<typeof import("../../stores/permission.store")>("../../stores/permission.store");
  const getMyCapabilities = vi.fn(async () => {
    const expiresAtEpochMs = Date.now() + 120_000;
    return { tenantId: workspace.tenant_id, authorizationRevision: 1, expiresAtEpochMs,
      expiresAt: new Date(expiresAtEpochMs).toISOString(), capabilities: ["task.create"] as const };
  });
  const usePermissions = createPermissionStoreDefinition({
    listMyTenants: async () => [{ tenantId: workspace.tenant_id, displayName: "个人空间" }],
    getMyCapabilities,
  });
  let store: ReturnType<typeof usePermissions>;
  usePermissionStore.mockImplementation(pinia => (store = usePermissions(pinia)));
  return { getMyCapabilities, refresh: () => store.refresh() };
}

it.each(["initialization", "navigation", "refresh"])("returns to login on confirmed session expiry during %s", async stage => {
  const access = await restoredAccountPermissions();
  const expired = new PermissionClientError("unauthorized", 401);
  let finishNavigation: (() => void) | undefined;
  if (stage === "initialization") access.getMyCapabilities.mockRejectedValueOnce(expired);
  if (stage === "navigation") replace.mockImplementationOnce(() => new Promise<void>(done => { finishNavigation = done; }));
  const wrapper = mountLogin();
  try {
    if (stage !== "initialization") {
      await vi.waitFor(() => expect(replace).toHaveBeenCalledWith("/chat"));
      if (stage === "refresh") expect(wrapper.text()).toContain("新建任务");
      access.getMyCapabilities.mockRejectedValueOnce(expired);
      await access.refresh();
    }
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("personal_logout"));
    finishNavigation?.();
    await flushPromises();
    expect(wrapper.get("button.primary").text()).toBe("登录");
    expect(wrapper.get('[role="status"]').text()).toBe("");
    expect(wrapper.text()).not.toContain("新建任务");
    expect(wrapper.text()).not.toContain("重新读取权限");
    expect(personalAccountLabel()).toBe("");
    expect(invoke.mock.calls.filter(([op]) => op === "personal_logout")).toHaveLength(1);
  } finally {
    wrapper.unmount();
  }
});

it("keeps a valid session during a temporary outage and retries lost workspace access from the welcome guide", async () => {
  const access = await restoredAccountPermissions();
  const wrapper = mountLogin();
  try {
    await vi.waitFor(() => expect(wrapper.text()).toContain("新建任务"));
    access.getMyCapabilities.mockRejectedValueOnce(new PermissionClientError("unavailable", 503));
    await access.refresh();
    expect(wrapper.text()).toContain("新建任务");
    access.getMyCapabilities.mockRejectedValueOnce(new PermissionClientError("tenant-access-denied", 403));
    await access.refresh();
    await flushPromises();
    expect(wrapper.text()).not.toContain("新建任务");
    expect(wrapper.get("button.primary").text()).toBe("重试打开工作空间");
    await wrapper.get("button.primary").trigger("click");
    await vi.waitFor(() => expect(wrapper.text()).toContain("新建任务"));
    expect(invoke.mock.calls.map(([op]) => op)).not.toContain("personal_login");
    expect(invoke).not.toHaveBeenCalledWith("personal_logout");
  } finally {
    wrapper.unmount();
  }
});

it("keeps an expired workspace closed while retrying an incomplete sign-out", async () => {
  let logoutAttempts = 0;
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session") return { nickname: null };
    if (op === "personal_open_workspace") throw { code: "native_auth_session_expired" };
    if (op === "personal_logout" && ++logoutAttempts === 1) throw { code: "native_auth_transport_failed" };
    return null;
  });
  const wrapper = mountLogin();
  try {
    await flushPromises();
    expect(wrapper.get("button").text()).toBe("重试退出");
    await wrapper.get("button").trigger("click");
    await flushPromises();
    expect(logoutAttempts).toBe(2);
    expect(wrapper.get("button.primary").text()).toBe("登录");
    expect(usePermissionStore).not.toHaveBeenCalled();
    expect(replace).not.toHaveBeenCalled();
    expect(personalAccountLabel()).toBe("");
  } finally {
    wrapper.unmount();
  }
});

it("keeps interactive login available on a native build predating session restoration", async () => {
  invoke.mockImplementation(async (op: string) => {
    if (op === "personal_restore_session") throw "Command personal_restore_session not found";
    return false;
  });
  const wrapper = mountLogin();
  try {
    await flushPromises();
    expect(wrapper.get("button.primary").text()).toBe("登录");
    expect(invoke.mock.calls.map(([op]) => op)).not.toContain("personal_login");
  } finally {
    wrapper.unmount();
  }
});
