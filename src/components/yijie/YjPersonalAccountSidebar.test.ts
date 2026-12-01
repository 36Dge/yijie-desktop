// @vitest-environment happy-dom
import { shallowMount } from "@vue/test-utils";
import { expect, it, vi } from "vitest";
import YjSidebar from "./YjSidebar.vue";
import YjCreditPopover from "./YjCreditPopover.vue";

vi.mock("../../authorization/personal-profile", () => ({ personalLoginEnabled: true }));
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
