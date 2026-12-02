// @vitest-environment happy-dom
import { mount, flushPromises } from "@vue/test-utils";
import { createPinia } from "pinia";
import { afterEach, expect, it, vi } from "vitest";
import Login from "./PersonalLoginApp.vue";
import { personalPageReloadEvent } from "../../authorization/personal-profile";
import { personalAccountLabel } from "../../authorization/personal-workspace";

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

it("shows the welcome title and keeps both policy labels inert", async () => {
  invoke.mockResolvedValue(false);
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
    if (op === "personal_login") throw { code: "native_auth_login_cancelled" };
    return false;
  });
  const wrapper = mountLogin();
  try {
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
