// @vitest-environment happy-dom
import { mount, flushPromises } from "@vue/test-utils";
import { afterEach, expect, it, vi } from "vitest";
import Login from "./PersonalLoginApp.vue";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(() => { invoke.mockReset(); });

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
  const cancel = wrapper.findAll("button").find(button => button.text() === "取消");
  expect(cancel).toBeDefined();
  await cancel!.trigger("click");
  finish(); await flushPromises();
  expect(wrapper.get('[role="status"]').text()).toContain("已取消");
  expect(invoke.mock.calls.map(([op]) => op)).not.toContain("personal_open_workspace");
  wrapper.unmount();
});
