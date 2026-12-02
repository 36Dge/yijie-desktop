// @vitest-environment happy-dom
import { mount, flushPromises } from "@vue/test-utils";
import { afterEach, expect, it, vi } from "vitest";
import Login from "./PersonalLoginApp.vue";

const { invoke, usePermissionStore, replace } = vi.hoisted(() => ({
  invoke: vi.fn(), usePermissionStore: vi.fn(), replace: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../../App.vue", () => ({ default: { template: "<main>新建任务</main>" } }));
vi.mock("../../router", () => ({ router: { install() {}, replace, isReady: async () => {} } }));
vi.mock("../../stores/permission.store", () => ({ usePermissionStore }));
afterEach(() => { vi.resetAllMocks(); });

it("opens a fresh login in the browser and ignores a response after cancellation", async () => {
  let finish!: () => void;
  invoke.mockImplementation((op: string) => {
    if (op === "personal_qualification_enabled") return Promise.resolve(false);
    if (op === "personal_login") return new Promise<void>(resolve => { finish = resolve; });
    if (op === "personal_cancel_login") return Promise.resolve();
    throw new Error("unexpected business request before login");
  });
  const wrapper = mount(Login);
  await flushPromises();
  expect(wrapper.get("h1").text()).toBe("登录易界");
  expect(invoke).toHaveBeenCalledWith("personal_login");
  expect(wrapper.findAll("button").some(button => button.text() === "重新打开登录页")).toBe(false);
  const cancel = wrapper.findAll("button").find(button => button.text() === "取消");
  expect(cancel).toBeDefined();
  await cancel!.trigger("click");
  finish(); await flushPromises();
  expect(wrapper.get('[role="status"]').text()).toContain("已取消");
  expect(wrapper.findAll("button").some(button => button.text() === "重新打开登录页")).toBe(true);
  expect(invoke.mock.calls.map(([op]) => op)).not.toContain("personal_open_workspace");
  wrapper.unmount();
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
  const wrapper = mount(Login);
  try {
    await vi.waitFor(() => expect(replace).toHaveBeenCalledWith("/chat"));
    expect(permissions.selectTenant).toHaveBeenCalledExactlyOnceWith(tenant);
    expect(invoke).toHaveBeenCalledWith("personal_open_workspace", { selected: null });
  } finally {
    wrapper.unmount();
  }
});

it("lets a receiver retry the workspace after handover with the existing login", async () => {
  const workspace = { tenant_id: "2cb364ee-f10a-4c2f-a15f-ceb238b01a3d", user_id: "0ae94c93-4285-4539-ab57-656f41dfbd5b" };
  let pending = true;
  invoke.mockImplementation(async (action: string) => {
    if (action === "personal_open_workspace") {
      if (pending) throw { code: "native_auth_handover_pending" };
      return workspace;
    }
    if (action === "personal_qualification_enabled") return false;
    return null;
  });
  usePermissionStore.mockReturnValue({ ensureInitialized: vi.fn(), isReady: true,
    selectedTenantId: workspace.tenant_id, hasCapability: () => true });
  const wrapper = mount(Login);
  try {
    await flushPromises();
    expect(wrapper.get('[role="status"]').text()).toContain("你的资料正在交接");
    expect(wrapper.findAll("button").some(button => button.text() === "切换账号")).toBe(true);
    expect(replace).not.toHaveBeenCalled();
    pending = false;
    await wrapper.get("button").trigger("click");
    await vi.waitFor(() => expect(replace).toHaveBeenCalledWith("/chat"));
    expect(invoke.mock.calls.filter(([op]) => op === "personal_login")).toHaveLength(1);
  } finally {
    wrapper.unmount();
  }
});
