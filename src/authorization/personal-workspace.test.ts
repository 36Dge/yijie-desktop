import { Window } from "happy-dom";
import { afterEach, expect, it, vi } from "vitest";
import { bindPersonalWorkspace, clearPersonalWorkspace, personalAccountLabel, workspaceStorage } from "./personal-workspace";

vi.mock("./personal-profile", () => ({ personalLoginEnabled: true }));

afterEach(() => {
  clearPersonalWorkspace();
  vi.unstubAllEnvs();
});

it("isolates two first-use runs for the same account from each other and from daily preferences", () => {
  const store = new Window({url: "https://workspace.invalid/"}).localStorage;
  const open = (run: string) => {
    clearPersonalWorkspace();
    vi.stubEnv("VITE_YIJIE_FIRST_FULL_ACCESS_RUN", run);
    bindPersonalWorkspace("account-a", "space-a");
    return workspaceStorage(store);
  };
  open("").setItem("sort", "daily");
  const first = open("11223344-5566-4778-8aab-ccddeeff0011");
  expect(first.getItem("sort")).toBeNull();
  first.setItem("sort", "first");
  expect(open("11223344-5566-4778-8aab-ccddeeff0022").getItem("sort")).toBeNull();
  expect(open("").getItem("sort")).toBe("daily");
});

it("isolates A and B preferences and invalidates every storage handle on logout", () => {
  const store = new Window({url: "https://workspace.invalid/"}).localStorage;
  store.setItem("demo-sort", "oldest");
  expect(() => workspaceStorage(store)).toThrow("locked");
  bindPersonalWorkspace("account-a", "space-a", "用户(138****0001)");
  expect(personalAccountLabel()).toBe("用户(138****0001)");
  const a = workspaceStorage(store);
  a.setItem("sort", "newest");
  expect(() => bindPersonalWorkspace("account-b", "space-b")).toThrow("changed");
  clearPersonalWorkspace();
  expect(personalAccountLabel()).toBe("");
  expect(() => a.getItem("sort")).toThrow("locked");

  bindPersonalWorkspace("account-b", "space-b", "用户(159****8765)");
  expect(personalAccountLabel()).toBe("用户(159****8765)");
  const b = workspaceStorage(store);
  expect(b.length).toBe(0);
  b.setItem("sort", "oldest");
  expect(() => a.setItem("sort", "wrong")).toThrow("locked");
  b.clear();
  clearPersonalWorkspace();
  bindPersonalWorkspace("account-a", "space-a");
  expect(personalAccountLabel()).toBe("用户");
  expect(() => a.clear()).toThrow("locked");
  const restored = workspaceStorage(store);
  expect(restored.getItem("sort")).toBe("newest");
  expect(restored.key(0)).toBe("sort");
  expect(store.getItem("demo-sort")).toBe("oldest");
});
