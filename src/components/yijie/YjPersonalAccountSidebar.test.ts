// @vitest-environment happy-dom
import { flushPromises, mount, shallowMount } from "@vue/test-utils";
import { createPinia } from "pinia";
import { expect, it, vi } from "vitest";
import { personalLogoutEvent } from "../../authorization/personal-logout";
import { bindPersonalWorkspace, clearPersonalWorkspace } from "../../authorization/personal-workspace";
import YjSidebar from "./YjSidebar.vue";
import YjCreditPopover from "./YjCreditPopover.vue";

vi.mock("../../authorization/personal-profile", () => ({ personalLoginEnabled: true }));
vi.mock("../../stores/chat.store", () => ({ useChatStore: () => ({}) }));
vi.mock("../../api/turn-credits", async importOriginal => ({
  ...await importOriginal<typeof import("../../api/turn-credits")>(),
  readCredits: async () => ({ state: "unmetered", balance_hundredths: 2276, revision: 1 }),
}));
vi.mock("../../authorization/local-profile", async importOriginal => ({
  ...await importOriginal<typeof import("../../authorization/local-profile")>(), demoFastLocalProfileEnabled: false,
}));

it("mounts the personal account and credit statement entry in the signed-in sidebar", () => {
  const sidebar = shallowMount(YjSidebar, { props: {
    collapsed: false, currentPath: "/chat",
    entries: [{ kind: "item", key: "settings", label: "设置", icon: "settings", placement: "bottom", disabled: false, to: "/settings" }],
  } });
  expect(sidebar.findComponent(YjCreditPopover).exists()).toBe(true);
  sidebar.unmount();
});

it("shows the verified account profile and places logout after About", async () => {
  bindPersonalWorkspace("menu-user", "menu-tenant", "用户(157****2186)");
  const logout = vi.fn();
  window.addEventListener(personalLogoutEvent, logout);
  const wrapper = mount(YjCreditPopover, {
    attachTo: document.body, props: { collapsed: false }, global: { plugins: [createPinia()] },
  });
  try {
    await wrapper.get("button").trigger("click");
    await flushPromises();
    const panel = document.querySelector<HTMLElement>(".credit-popover")!;
    expect(panel.querySelector(".credit-profile strong")?.textContent).toBe("用户(157****2186)");
    expect(panel.querySelector(".credit-profile-text > span")?.textContent).toBe("个人免费版 · 邀请测试");
    expect(panel.querySelector(".credit-avatar img")?.getAttribute("src")).toContain("otter-operator.webp");
    const actions = Array.from(panel.querySelectorAll<HTMLButtonElement>(":scope > button"));
    expect(actions.map(button => button.querySelector("span")?.textContent))
      .toEqual(["积分明细", "偏好设置", "检测更新", "关于", "退出账号"]);
    const last = actions[actions.length - 1];
    expect(last.previousElementSibling?.tagName).toBe("HR");
    expect(last.querySelector(".yj-icon--error")).toBeTruthy();
    last.click();
    expect(logout).toHaveBeenCalledOnce();
  } finally {
    wrapper.unmount();
    window.removeEventListener(personalLogoutEvent, logout);
    clearPersonalWorkspace();
  }
});
