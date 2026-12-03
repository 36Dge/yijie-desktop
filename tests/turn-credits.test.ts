// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { DOMWrapper, flushPromises, mount } from "@vue/test-utils";
import { nextTick } from "vue";
import { createMemoryHistory, createRouter } from "vue-router";
import { createPinia } from "pinia";
import { Storage as TestStorage } from "happy-dom";
import { THEME_STORAGE_KEY } from "../src/api/desktop-theme";
import { desktopRelease, desktopVersionLabel } from "../src/data/desktop-release";
import { navigationIconStrokeWidth } from "../src/icons/registry";
import YjCreditPopover from "../src/components/yijie/YjCreditPopover.vue";
import ChatTurnGroup from "../src/components/chat/ChatTurnGroup.vue";
import { traceTurn } from "../src/domain/conversation-activity-fixtures";
import ChatTurnCredits from "../src/components/chat/ChatTurnCredits.vue";
import { formatCredits, readCredits } from "../src/api/turn-credits";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({invoke}));
vi.mock("../src/authorization/local-profile", async importOriginal => ({
  ...await importOriginal<typeof import("../src/authorization/local-profile")>(),
  demoFastLocalProfileEnabled:true,
}));
vi.mock("../src/stores/chat.store", () => ({
  useChatStore: () => ({context: {contextId:"demo-context"}, selectedSessionId:"chat", hasAction: () => true}),
}));

function returnView(state: "settled" | "pending" | "unmetered", amount: number | null, balance: number) {
  invoke.mockImplementation(async (_command, {request}) => ({
    schemaVersion:1, requestId:request.requestId,
    data:{state, points_hundredths:amount, balance_hundredths:balance, revision:4},
  }));
}

function mountAccountPanel(collapsed = false) {
  const page = { render: () => null };
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: "/", component: page }, { path: "/settings", component: page }],
  });
  const wrapper = mount(YjCreditPopover, {
    attachTo: document.body,
    props: { collapsed },
    global: { plugins: [createPinia(), router] },
  });
  return { wrapper, router };
}

function moveMouse(element: Element, clientX: number, clientY: number) {
  element.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerType: "mouse", clientX, clientY }));
}

async function enterWithMouse(element: Element, clientX: number, clientY: number) {
  const pointer = { pointerType: "mouse", clientX, clientY };
  element.dispatchEvent(new PointerEvent("pointerover", { ...pointer, bubbles: true }));
  element.dispatchEvent(new PointerEvent("pointerenter", pointer));
  moveMouse(element, clientX, clientY);
  await nextTick();
}

describe("local Demo credits", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    invoke.mockReset();
  });
  it("formats integer hundredths including zero and debt", () => {
    expect(formatCredits(1_000_000_000)).toBe("10,000,000.00");
    expect(formatCredits(0)).toBe("0.00");
    expect(formatCredits(-150)).toBe("−1.50");
  });
  it.each([false, true])("opens the account menu above Settings (collapsed=%s)", async collapsed => {
    returnView("unmetered",null,999_997_818);
    const { wrapper } = mountAccountPanel(collapsed);
    const button = wrapper.get("button");
    const gear = button.get("svg");
    expect(gear.attributes("width")).toBe("18");
    expect(gear.attributes("stroke-width")).toBe(String(navigationIconStrokeWidth));
    const anchor = new DOMRect(12, 680, collapsed ? 48 : 232, 40);
    vi.spyOn(button.element, "getBoundingClientRect").mockReturnValue(anchor);
    expect(invoke).not.toHaveBeenCalled();
    await button.trigger("click");await flushPromises();
    const panel=document.querySelector<HTMLElement>('section[aria-label="本地账户"]')!;
    expect(panel).toBeTruthy();
    expect(button.attributes("aria-controls")).toBe(panel.id);
    const follower = panel.closest<HTMLElement>("[v-placement]");
    expect(follower?.getAttribute("v-placement")).toBe("top-start");
    expect(follower?.style.getPropertyValue("--v-target-width")).toBe(`${anchor.width}px`);
    expect(panel.firstElementChild?.textContent).toContain("本地用户");
    const leadingIcons = [...panel.querySelectorAll<SVGSVGElement>(".credit-row > svg:first-child")];
    expect(leadingIcons).toHaveLength(4);
    for (const icon of leadingIcons) {
      expect(icon.classList.contains("yj-icon--primary")).toBe(true);
      expect(icon.getAttribute("width")).toBe("16");
      expect(Number(icon.getAttribute("stroke-width")) * 16).toBe(navigationIconStrokeWidth * 18);
      expect(icon.querySelector('[stroke="none"]')).toBeNull();
    }
    expect(Array.from(panel.querySelectorAll("hr"), divider => divider.nextElementSibling?.querySelector("span")?.textContent))
      .toEqual(["积分余额", "偏好设置", "检测更新"]);
    expect(panel.textContent?.replace(/\s/g,"")).toContain("积分余额9,999,978.18");
    expect(Array.from(panel.querySelectorAll("a,button"), item => item.textContent?.trim()))
      .toEqual(["偏好设置", "检测更新", "关于"]);
    expect(document.activeElement).toBe(panel.querySelector('[aria-haspopup="menu"]'));
    panel.querySelector("strong")!.click();
    await nextTick();
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke.mock.calls[0][0]).toBe("chat_read_credits_v1");
    expect(invoke.mock.calls[0][1].request.payload).toBeNull();
    document.body.dispatchEvent(new KeyboardEvent("keydown",{key:"Escape",bubbles:true}));
    await nextTick();
    expect(wrapper.get("button").attributes("aria-expanded")).toBe("false");
    expect(document.activeElement).toBe(button.element);
    wrapper.unmount();
  });
  it("opens preferences in place, keeps unavailable options disabled and saves the selected theme", async () => {
    vi.stubGlobal("localStorage", new TestStorage());
    returnView("unmetered", null, 1_000_000_000);
    const { wrapper, router } = mountAccountPanel();
    await wrapper.get("button").trigger("click");
    await flushPromises();
    document.querySelector<HTMLButtonElement>('.credit-popover [aria-haspopup="menu"]')!.click();
    await flushPromises();
    const menu = document.querySelector<HTMLElement>('[role="menu"][aria-label="偏好设置"]')!;
    const unavailable = [...menu.querySelectorAll<HTMLButtonElement>('[aria-disabled="true"]')];
    expect(unavailable.map(item => item.getAttribute("aria-label"))).toEqual(["语言", "缩放", "对话宽度"]);
    expect(unavailable.every(item => item.dataset.yjTooltip === "即将支持")).toBe(true);
    unavailable[0].click();
    expect(menu.querySelector('[role="menuitemradio"]')).toBeNull();
    menu.querySelector<HTMLButtonElement>('[aria-label="主题"]')!.click();
    await flushPromises();
    const modes = [...menu.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]')];
    expect(modes.map(item => item.textContent?.trim())).toEqual(["亮色", "暗色", "自动"]);
    expect(modes[2].getAttribute("aria-checked")).toBe("true");
    modes[1].click();
    await flushPromises();
    expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");
    expect(router.currentRoute.value.path).toBe("/");
    expect(wrapper.get("button").attributes("aria-expanded")).toBe("false");
    wrapper.unmount();
  });
  it("keeps hover-open menus usable in their flyouts and cancels a brief exit", async () => {
    vi.useFakeTimers();
    returnView("unmetered", null, 1_000_000_000);
    const { wrapper } = mountAccountPanel();
    const point = (element: Element, type: string, pointerType = "mouse") =>
      element.dispatchEvent(new PointerEvent(type, { pointerType }));
    const move = (element: Element, clientX: number) =>
      element.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, pointerType: "mouse", clientX }));
    try {
      await wrapper.get("button").trigger("click");
      await flushPromises();
      const panel = document.querySelector<HTMLElement>(".credit-popover")!;
      const preferences = panel.querySelector<HTMLButtonElement>('button[aria-haspopup="menu"]')!;
      const initialFocus = document.activeElement;
      point(preferences, "pointerenter", "touch");
      await nextTick();
      expect(preferences.getAttribute("aria-expanded")).toBe("false");
      point(preferences, "pointerenter");
      await nextTick();
      const submenu = panel.querySelector<HTMLElement>('[role="menu"][aria-label="偏好设置"]')!;
      const theme = submenu.querySelector<HTMLButtonElement>('[aria-label="主题"]')!;
      expect(document.activeElement).toBe(initialFocus);
      preferences.click();
      await flushPromises();
      expect(submenu.isConnected).toBe(true);
      expect(document.activeElement).toBe(theme);

      point(theme, "pointerenter");
      await nextTick();
      const choices = submenu.querySelector<HTMLElement>('[role="menu"][aria-label="主题"]')!;
      point(theme, "pointerleave");
      const option = choices.querySelector('[role="menuitemradio"]')!;
      point(option, "pointerenter");
      move(option, 580);
      await vi.advanceTimersByTimeAsync(300);
      expect(choices.isConnected).toBe(true);

      point(panel, "pointerleave");
      move(document.body, 700);
      await vi.advanceTimersByTimeAsync(60);
      point(panel, "pointerenter");
      move(option, 580);
      await vi.advanceTimersByTimeAsync(300);
      expect(choices.isConnected).toBe(true);
      point(panel, "pointerleave");
      move(document.body, 700);
      await vi.advanceTimersByTimeAsync(300);
      expect(submenu.isConnected).toBe(false);
      expect(choices.isConnected).toBe(false);
      expect(preferences.getAttribute("aria-expanded")).toBe("false");
      expect(document.activeElement).toBe(preferences);
      expect(wrapper.get("button").attributes("aria-expanded")).toBe("true");
    } finally {
      wrapper.unmount();
    }
  });
  it("closes the theme branch on each preference sibling and the preference branch on each main sibling", async () => {
    returnView("unmetered", null, 1_000_000_000);
    const { wrapper } = mountAccountPanel();
    try {
      await wrapper.get("button").trigger("click");
      await flushPromises();
      const panel = document.querySelector<HTMLElement>(".credit-popover")!;
      const opener = panel.querySelector<HTMLButtonElement>('[aria-haspopup="menu"]')!;
      await enterWithMouse(opener, 100, 100);
      const prefs = panel.querySelector<HTMLElement>('.settings-preferences')!;
      const theme = prefs.querySelector<HTMLButtonElement>('[aria-label="主题"]')!;
      for (const label of ["语言", "缩放", "对话宽度"]) {
        await enterWithMouse(theme, 350, 170);
        expect(theme.getAttribute("aria-expanded")).toBe("true");
        const sibling = prefs.querySelector<HTMLElement>(`[aria-label="${label}"]`)!;
        await enterWithMouse(sibling, 350, label === "语言" ? 135 : 220);
        expect(theme.getAttribute("aria-expanded")).toBe("false");
        expect(prefs.isConnected).toBe(true);
        expect(sibling.dataset.yjTooltip).toBe("即将支持");
      }
      const mainSiblings = [...panel.querySelectorAll<HTMLElement>(":scope > [data-settings-row]")].filter(row => row !== opener);
      expect(mainSiblings).toHaveLength(4);
      for (const sibling of mainSiblings) {
        await enterWithMouse(opener, 100, 100);
        await enterWithMouse(panel.querySelector('[aria-label="主题"]')!, 350, 170);
        await enterWithMouse(sibling, 100, 200);
        expect(panel.querySelector('[role="menu"]')).toBeNull();
        expect(opener.getAttribute("aria-expanded")).toBe("false");
      }
      expect(wrapper.get("button").attributes("aria-expanded")).toBe("true");
    } finally {
      wrapper.unmount();
    }
  });
  it.each(["right", "left"])("protects diagonal travel to the %s flyouts, then closes on a stationary sibling", async side => {
    vi.useFakeTimers();
    returnView("unmetered", null, 1_000_000_000);
    const { wrapper } = mountAccountPanel();
    const x = (value: number) => side === "right" ? value : 1000 - value;
    const box = (near: number, top: number, width: number, height: number) =>
      new DOMRect(Math.min(x(near), x(near + width)), top, width, height);
    try {
      await wrapper.get("button").trigger("click");
      await flushPromises();
      const panel = document.querySelector<HTMLElement>(".credit-popover")!;
      const opener = panel.querySelector<HTMLButtonElement>('[aria-haspopup="menu"]')!;
      await enterWithMouse(opener, x(100), 100);
      const prefs = panel.querySelector<HTMLElement>(".settings-preferences")!;
      vi.spyOn(prefs, "getBoundingClientRect").mockReturnValue(box(300, 80, 240, 240));
      const mainSibling = panel.querySelector(".credit-row")!;
      await enterWithMouse(mainSibling, x(160), 123);
      await vi.advanceTimersByTimeAsync(75);
      moveMouse(mainSibling, x(200), 145);
      await vi.advanceTimersByTimeAsync(75);
      expect(prefs.isConnected).toBe(true);

      const theme = prefs.querySelector<HTMLButtonElement>('[aria-label="主题"]')!;
      const zoom = prefs.querySelector<HTMLButtonElement>('[aria-label="缩放"]')!;
      await enterWithMouse(theme, x(340), 150);
      const choices = prefs.querySelector<HTMLElement>(".settings-themes")!;
      vi.spyOn(choices, "getBoundingClientRect").mockReturnValue(box(550, 136, 192, 140));
      await enterWithMouse(zoom, x(410), 178);
      await vi.advanceTimersByTimeAsync(75);
      moveMouse(zoom, x(460), 193);
      await vi.advanceTimersByTimeAsync(75);
      expect(choices.isConnected).toBe(true);
      await enterWithMouse(choices.querySelector('[role="menuitemradio"]')!, x(600), 210);
      await vi.advanceTimersByTimeAsync(250);
      expect(choices.isConnected).toBe(true);

      await enterWithMouse(theme, x(340), 150);
      await enterWithMouse(zoom, x(410), 178);
      await vi.advanceTimersByTimeAsync(110);
      expect(choices.isConnected).toBe(false);
      expect(prefs.isConnected).toBe(true);
      await enterWithMouse(opener, x(100), 100);
      await enterWithMouse(mainSibling, x(160), 123);
      await vi.advanceTimersByTimeAsync(110);
      expect(prefs.isConnected).toBe(false);
    } finally {
      wrapper.unmount();
    }
  });
  it("returns just one keyboard level when a flyout disappears under a stationary pointer", async () => {
    vi.useFakeTimers();
    returnView("unmetered", null, 1_000_000_000);
    const { wrapper } = mountAccountPanel();
    try {
      await wrapper.get("button").trigger("click");
      await flushPromises();
      const panel = document.querySelector<HTMLElement>(".credit-popover")!;
      const preferences = panel.querySelector<HTMLButtonElement>('[aria-haspopup="menu"]')!;
      await new DOMWrapper(preferences).trigger("keydown", { key: "ArrowRight" });
      await flushPromises();
      const theme = panel.querySelector<HTMLButtonElement>('[role="menuitem"][aria-haspopup="menu"]')!;
      expect(document.activeElement).toBe(theme);
      await new DOMWrapper(theme).trigger("keydown", { key: "ArrowRight" });
      await flushPromises();
      const checked = panel.querySelector<HTMLButtonElement>('[role="menuitemradio"][aria-checked="true"]')!;
      expect(document.activeElement).toBe(checked);
      const pointer = { pointerType: "mouse", clientX: 336, clientY: 654, bubbles: true };
      checked.dispatchEvent(new PointerEvent("pointermove", pointer));
      await new DOMWrapper(checked).trigger("keydown", { key: "ArrowLeft" });
      panel.dispatchEvent(new PointerEvent("pointerleave", { ...pointer, bubbles: false, relatedTarget: document.body }));
      document.body.dispatchEvent(new PointerEvent("pointermove", pointer));
      await vi.advanceTimersByTimeAsync(300);
      expect(checked.isConnected).toBe(false);
      expect(document.activeElement).toBe(theme);
      await new DOMWrapper(theme).trigger("keydown", { key: "Escape" });
      expect(document.activeElement).toBe(preferences);
    } finally {
      wrapper.unmount();
    }
  });
  it("moves one hover highlight across the profile and every row at reading zoom", async () => {
    returnView("unmetered", null, 1_000_000_000);
    const { wrapper } = mountAccountPanel();
    try {
      await wrapper.get("button").trigger("click");
      await flushPromises();
      const panel = document.querySelector<HTMLElement>(".credit-popover")!;
      const rows = panel.querySelectorAll<HTMLElement>(".credit-profile, .credit-row");
      expect(rows).toHaveLength(5);
      // happy-dom has no layout. Supply the panel and row bounds at 200% zoom.
      vi.spyOn(panel, "offsetWidth", "get").mockReturnValue(252);
      vi.spyOn(panel, "getBoundingClientRect").mockReturnValue(new DOMRect(24, 180, 504, 479));
      const tops = [8, 68.5, 115, 161.5, 197.5];
      let highlight: HTMLElement | null = null;
      for (const [index, row] of Array.from(rows).entries()) {
        const height = index === 0 ? 48 : 34;
        vi.spyOn(row, "getBoundingClientRect").mockReturnValue(new DOMRect(40, 180 + tops[index] * 2, 472, height * 2));
        row.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, pointerType: "mouse" }));
        await nextTick();
        const active = panel.querySelector<HTMLElement>(".credit-highlight.is-visible")!;
        if (highlight) expect(active).toBe(highlight);
        highlight = active;
        expect(active.style.transform).toBe(`translateY(${tops[index]}px)`);
        expect(active.style.height).toBe(`${height}px`);
      }
      panel.dispatchEvent(new PointerEvent("pointerleave", { pointerType: "mouse" }));
      await nextTick();
      expect(highlight?.classList.contains("is-visible")).toBe(false);
      expect(wrapper.get("button").attributes("aria-expanded")).toBe("true");
    } finally {
      wrapper.unmount();
    }
  });
  it("shows the desktop release in the About dialog", async () => {
    returnView("unmetered", null, 1_000_000_000);
    const { wrapper } = mountAccountPanel();
    await wrapper.get("button").trigger("click");
    await flushPromises();
    const buttons = document.querySelectorAll<HTMLButtonElement>(".credit-popover button");
    Array.from(buttons).find(button => button.textContent?.trim() === "关于")!.click();
    await flushPromises();
    expect(wrapper.get("button").attributes("aria-expanded")).toBe("false");
    const dialog = document.querySelector('[role="dialog"][aria-label="关于易界 AI"]')!;
    expect([...dialog.querySelectorAll("dd")].map(row => row.textContent)).toEqual([desktopVersionLabel, desktopRelease.commit, "2026年11月29日"]);
    wrapper.unmount();
  });
  it.each([
    ["1.1.7", "当前已是最新版本（1.1.7 Main）"],
    ["1.10.0", "有新版本（1.10.0 Main）"],
    [null, "暂时无法检测更新"],
  ])("shows a closable update toast from the Main channel index (%s)", async (version, expected) => {
    const fetchIndex = vi.fn().mockResolvedValue({ ok: !!version, json: async () => ({ channel: "Main", version }) });
    vi.stubGlobal("fetch", fetchIndex);
    returnView("unmetered", null, 1_000_000_000);
    const { wrapper } = mountAccountPanel();
    await wrapper.get("button").trigger("click");
    await flushPromises();
    const buttons = [...document.querySelectorAll<HTMLButtonElement>(".credit-popover button")];
    buttons.find(button => button.textContent?.trim() === "检测更新")!.click();
    await flushPromises();
    expect(fetchIndex).toHaveBeenCalledOnce();
    const toast = document.querySelector<HTMLElement>(".yj-settings-toast")!;
    expect(toast.textContent).toContain(expected);
    toast.querySelector("button")!.click();
    await nextTick();
    expect(document.querySelector(".yj-settings-toast")).toBeNull();
    wrapper.unmount();
  });
  it("updates pending in place and hides unmetered history",async () => {
    vi.useFakeTimers();
    returnView("pending",null,1_000_000_000);
    const wrapper=mount(ChatTurnCredits,{props:{turnId:"current"}});await flushPromises();
    expect(wrapper.text()).toBe("积分待结算");
    returnView("settled",2182,999_997_818);
    await vi.advanceTimersByTimeAsync(1500); await nextTick();
    expect(wrapper.text()).toContain("21.82");
    expect(wrapper.attributes("aria-label")).toBe("本轮共消耗 21.82 积分");
    returnView("unmetered",null,999_997_818);
    await wrapper.setProps({turnId:"older"});await flushPromises();
    expect(wrapper.text()).toBe("");wrapper.unmount();
  });
  it("refreshes a settled footer after a late posting adjusts the original turn",async()=>{
    vi.useFakeTimers();
    returnView("settled",11340,999988660);
    const wrapper=mount(ChatTurnCredits,{props:{turnId:"video"}});await flushPromises();
    expect(wrapper.text()).toContain("113.40");
    invoke.mockImplementation(async (_command,{request})=>({
      schemaVersion:1,requestId:request.requestId,data:{revision:5,balance_hundredths:999999580,
        state:request.payload?"settled":"unmetered",points_hundredths:request.payload?420:null},
    }));
    await vi.advanceTimersByTimeAsync(5000);await nextTick();
    expect(wrapper.text()).toContain("4.20");wrapper.unmount();
  });
  it("shows a single charge for a stopped turn with no final message",async()=>{
    returnView("settled",65,999999935);
    const turn={...traceTurn([],false),domainStatus:"interrupted" as const};
    const wrapper=mount(ChatTurnGroup,{props:{turn}});
    await flushPromises();
    expect(wrapper.findAll('[aria-label="本轮共消耗 0.65 积分"]')).toHaveLength(1);
    wrapper.unmount();
  });
  it("refreshes an already open balance after a different turn settles",async()=>{
    vi.useFakeTimers();
    returnView("unmetered",null,1_000_000_000);
    const { wrapper } = mountAccountPanel();
    await wrapper.get("button").trigger("click");await flushPromises();
    expect(document.body.textContent).toContain("10,000,000.00");
    returnView("unmetered",null,999_999_943);
    await vi.advanceTimersByTimeAsync(1500);await nextTick();
    expect(document.body.textContent).toContain("9,999,999.43");
    wrapper.unmount();
  });
  it("rejects a pending amount and a different request correlation",async()=>{
    returnView("pending",0,100);
    await expect(readCredits("ctx",null)).rejects.toThrow();
    invoke.mockResolvedValue({requestId:"stale",schemaVersion:1,data:{}});
    await expect(readCredits("ctx",null)).rejects.toThrow();
  });
});
