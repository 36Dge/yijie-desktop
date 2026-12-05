// @vitest-environment happy-dom

import { mount } from "@vue/test-utils";
import { defineComponent, inject, nextTick, ref } from "vue";
import { afterEach, describe, expect, it, vi } from "vitest";
import { holdChatAutoFollowKey, useChatScroll } from "./useChatScroll";

const Harness = defineComponent({
  setup() {
    const element = ref<HTMLElement | null>(null);
    return { element, ...useChatScroll(element) };
  },
  template: '<div ref="element" tabindex="-1"><slot /></div>',
});

afterEach(() => vi.unstubAllGlobals());

describe("useChatScroll", () => {
  it("cancels pending follow while a viewer holds the reading position and respects the distance on release", async () => {
    const request = vi.fn(() => 1), cancel = vi.fn();
    vi.stubGlobal("requestAnimationFrame", request);
    vi.stubGlobal("cancelAnimationFrame", cancel);
    const Viewer = defineComponent({
      setup: () => ({ hold: inject(holdChatAutoFollowKey)! }),
      template: "<span />",
    });
    const wrapper = mount(Harness, { slots: { default: Viewer } });
    await nextTick();
    const element = wrapper.get("div").element as HTMLElement;
    let height = 1000;
    Object.defineProperties(element, { scrollHeight: { get: () => height }, clientHeight: { value: 400 } });
    element.scrollTop = 600;
    await wrapper.vm.followNewContent();
    expect(request).toHaveBeenCalledOnce();
    const resume = wrapper.getComponent(Viewer).vm.hold();
    expect(cancel).toHaveBeenCalledWith(1);
    height += 240;
    await wrapper.vm.followNewContent();
    expect(request).toHaveBeenCalledOnce();
    resume();
    expect(wrapper.vm.following).toBe(false);
    element.scrollTop = 840;
    wrapper.vm.update();
    await wrapper.vm.followNewContent();
    expect(request).toHaveBeenCalledTimes(2);
    wrapper.unmount();
  });

  it("positions a newly sent turn above the composer without moving input focus and resumes following", async () => {
    const wrapper = mount(Harness, { attachTo: document.body });
    await nextTick();
    const element = wrapper.get("div").element as HTMLElement;
    const anchor = document.createElement("section");
    const input = document.createElement("textarea");
    element.append(anchor); document.body.append(input); input.focus();
    let top = 300;
    element.style.scrollPaddingTop = "32px"; element.style.scrollPaddingBottom = "80px";
    Object.defineProperties(element, {
      clientHeight: { value: 500 }, offsetHeight: { value: 500 },
      scrollTop: { get: () => top, set: value => { top = Number(value); } },
      scrollHeight: { get: () => 1000 + Math.max(100, Number.parseFloat(anchor.style.minHeight) || 0) + 80 },
    });
    vi.spyOn(element, "getBoundingClientRect").mockReturnValue({ top: 80, height: 500 } as DOMRect);
    vi.spyOn(anchor, "getBoundingClientRect").mockImplementation(() => ({ top: 80 + 1000 - top } as DOMRect));
    wrapper.vm.scrollToSubmittedTurn(anchor);
    expect(anchor.style.minHeight).toBe("388px");
    expect(top).toBe(968);
    expect(document.activeElement).toBe(input);
    expect(wrapper.vm.following).toBe(true);
    element.dispatchEvent(new WheelEvent("wheel", { deltaY: -20 }));
    expect(wrapper.vm.following).toBe(false);
    wrapper.unmount(); input.remove();
    expect(anchor.style.minHeight).toBe("");
  });

  it("follows at 48px and shows the bottom control only beyond 160px", async () => {
    const wrapper = mount(Harness);
    await nextTick();
    const element = wrapper.get("div").element as HTMLElement;
    let scrollTop = 552;
    Object.defineProperties(element, {
      scrollHeight: { configurable: true, get: () => 1000 },
      clientHeight: { configurable: true, get: () => 400 },
      scrollTop: { configurable: true, get: () => scrollTop, set: (value) => { scrollTop = value as number; } },
    });

    wrapper.vm.update();
    expect(wrapper.vm.following).toBe(true);
    expect(wrapper.vm.showBottomButton).toBe(false);

    element.dispatchEvent(new Event("pointerdown"));
    scrollTop = 439;
    wrapper.vm.update();
    document.dispatchEvent(new Event("pointerup"));
    expect(wrapper.vm.following).toBe(false);
    expect(wrapper.vm.showBottomButton).toBe(true);
  });

  it("uses immediate scrolling when reduced motion is requested", () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true }));
    const wrapper = mount(Harness);
    const element = wrapper.get("div").element as HTMLElement;
    const scrollTo = vi.fn();
    Object.defineProperties(element, {
      scrollHeight: { configurable: true, value: 1200 },
      scrollTo: { configurable: true, value: scrollTo },
    });

    wrapper.vm.scrollToBottom();
    expect(scrollTo).toHaveBeenCalledWith({ top: 1200, behavior: "auto" });
  });

  it("preserves the visible anchor when older history is prepended", async () => {
    const wrapper = mount(Harness);
    const element = wrapper.get("div").element as HTMLElement;
    let scrollHeight = 1000;
    let scrollTop = 180;
    Object.defineProperties(element, {
      scrollHeight: { configurable: true, get: () => scrollHeight },
      clientHeight: { configurable: true, value: 400 },
      scrollTop: { configurable: true, get: () => scrollTop, set: (value) => { scrollTop = value as number; } },
    });
    await wrapper.vm.preservePositionWhile(async () => { scrollHeight = 1320; });
    expect(scrollTop).toBe(500);
  });

  it("anchors a long latest turn without allowing pending or subsequent content updates to pull it to the bottom", async () => {
    const callbacks = new Map<number, FrameRequestCallback>();
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => { callbacks.set(1, callback); return 1; });
    vi.stubGlobal("cancelAnimationFrame", (id: number) => callbacks.delete(id));
    const wrapper = mount(Harness, { attachTo: document.body });
    await nextTick();
    const element = wrapper.get("div").element as HTMLElement;
    const anchor = document.createElement("div");
    anchor.tabIndex = -1;
    element.append(anchor);
    const scroll = vi.fn();
    Object.defineProperty(anchor, "scrollIntoView", { value: scroll });
    let top = 1000;
    Object.defineProperties(element, {
      scrollHeight: { value: 2400 }, clientHeight: { value: 400 },
      offsetHeight: { value: 400 },
      scrollTop: { configurable: true, get: () => top, set: value => { top = Number(value); } },
    });
    element.style.scrollPaddingTop = "32px";
    vi.spyOn(element, "getBoundingClientRect").mockReturnValue({ top: 96, height: 400 } as DOMRect);
    vi.spyOn(anchor, "getBoundingClientRect").mockReturnValue({ top: 500 } as DOMRect);
    await wrapper.vm.followNewContent();
    expect(callbacks.size).toBe(1);
    wrapper.vm.scrollToAnchor(anchor);
    expect(top).toBe(1372);
    expect(scroll).not.toHaveBeenCalled();
    expect(callbacks.size).toBe(0);
    await wrapper.vm.followNewContent();
    expect(callbacks.size).toBe(0);
    expect(wrapper.vm.following).toBe(false);
    wrapper.unmount();
  });

  it.each([0.8, 1, 1.4, 2])("keeps outer scroll positions and aligns the target inside a conversation at %s zoom", scale => {
    const wrapper = mount(Harness, { attachTo: document.body });
    const element = wrapper.get("div").element as HTMLElement;
    const anchor = document.createElement("section");
    anchor.tabIndex = -1;
    anchor.style.scrollMarginTop = "8px";
    element.style.scrollPaddingTop = "32px";
    element.append(anchor);
    const parent = element.parentElement!;
    parent.scrollTop = 90;
    let top = 200;
    Object.defineProperties(element, {
      scrollHeight: { value: 2400 }, clientHeight: { value: 400 },
      offsetHeight: { value: 404 }, clientTop: { value: 2 },
      scrollTop: { get: () => top, set: value => { top = Number(value); } },
    });
    vi.spyOn(element, "getBoundingClientRect").mockReturnValue({ top: 24 * scale, height: 404 * scale } as DOMRect);
    vi.spyOn(anchor, "getBoundingClientRect").mockReturnValue({ top: (24 + 2 + 32 + 8 + 500) * scale } as DOMRect);
    wrapper.vm.scrollToAnchor(anchor);
    expect(top).toBeCloseTo(700);
    expect(parent.scrollTop).toBe(90);
    expect(document.activeElement).toBe(anchor);
    expect(wrapper.vm.following).toBe(false);
    wrapper.unmount();
  });
});


it("keeps each new line at the bottom before paint and leaves a reader who scrolled up in place", async () => {
  const observers = new Map<Element, () => void>();
  vi.stubGlobal("ResizeObserver", class {
    constructor(private callback: () => void) {}
    observe(element: Element) { observers.set(element, this.callback); }
    disconnect() {}
  });
  const wrapper = mount(defineComponent({
    setup() {
      const viewport = ref<HTMLElement | null>(null), content = ref<HTMLElement | null>(null);
      return {viewport, content, ...useChatScroll(viewport, content)};
    },
    template: '<div ref="viewport"><section ref="content"/></div>',
  }));
  await nextTick();
  const viewport = wrapper.get("div").element as HTMLElement;
  const resized = observers.get(wrapper.get("section").element)!;
  let height = 1000;
  Object.defineProperties(viewport, {scrollHeight: {get: () => height}, clientHeight: {value: 400}});
  viewport.scrollTop = 600;
  wrapper.vm.update();
  height += 26;
  resized();
  expect(viewport.scrollTop).toBe(626);
  viewport.dispatchEvent(new WheelEvent("wheel", {deltaY: -20}));
  viewport.scrollTop = 590;
  height += 26;
  resized();
  expect(viewport.scrollTop).toBe(590);
  wrapper.unmount();
});

it("coalesces automatic follow into one frame and cancels it on upward reading input", async () => {
  const callbacks = new Map<number, FrameRequestCallback>(); let id = 0;
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => { callbacks.set(++id, callback); return id; });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => callbacks.delete(id));
  const wrapper = mount(Harness); await nextTick();
  const element = wrapper.get("div").element as HTMLElement;
  const smooth = vi.fn(); let top = 600; let height = 1000;
  const writeTop = vi.fn((value: number) => { top = value; });
  Object.defineProperties(element, {
    scrollHeight: {configurable: true, get: () => height}, clientHeight: {configurable: true, value: 400},
    scrollTop: {configurable: true, get: () => top, set: writeTop},
    scrollTo: {configurable: true, value: smooth},
  });
  wrapper.vm.update(); height = 1400; wrapper.vm.update();
  expect(wrapper.vm.following).toBe(true);
  await wrapper.vm.followNewContent(); await wrapper.vm.followNewContent();
  expect(callbacks.size).toBe(1);
  for (const callback of callbacks.values()) callback(16); callbacks.clear();
  expect(top).toBe(1000); expect(smooth).not.toHaveBeenCalled();
  await wrapper.vm.followNewContent();
  for (const callback of callbacks.values()) callback(32); callbacks.clear();
  expect(writeTop).toHaveBeenCalledTimes(1);
  await wrapper.vm.followNewContent();
  element.dispatchEvent(new WheelEvent("wheel", {deltaY: -1}));
  expect(callbacks.size).toBe(0); expect(wrapper.vm.following).toBe(false);
  top = 990; wrapper.vm.update(); expect(wrapper.vm.following).toBe(false);
  top = 1000; wrapper.vm.update(); expect(wrapper.vm.following).toBe(true);
  await wrapper.vm.followNewContent(); wrapper.unmount(); expect(callbacks.size).toBe(0);
});


it("retains follow intent across layout-driven scroll events while the live turn grows and folds", async () => {
  const wrapper = mount(Harness); await nextTick();
  const element = wrapper.get("div").element as HTMLElement;
  let height = 1100;
  Object.defineProperties(element, {scrollHeight: {get: () => height}, clientHeight: {value: 400}});
  element.scrollTop = 700;
  wrapper.vm.update();
  height += 320;
  element.scrollTop += 12;
  wrapper.vm.update();
  expect(wrapper.vm.following).toBe(true);
  height -= 125;
  element.scrollTop -= 60;
  wrapper.vm.update();
  expect(wrapper.vm.following).toBe(true);
  await nextTick();
  element.scrollTop -= 60;
  wrapper.vm.update(new Event("scroll"));
  expect(wrapper.vm.following).toBe(true);
  await nextTick();
  expect(element.scrollTop).toBe(height - element.clientHeight);
  element.dispatchEvent(new WheelEvent("wheel", {deltaY: -5}));
  expect(wrapper.vm.following).toBe(false);
  wrapper.unmount();
});

it("keeps following while explicit smooth navigation is still far from the bottom", async () => {
  const wrapper = mount(Harness); await nextTick();
  const element = wrapper.get("div").element as HTMLElement;
  let top = 100;
  Object.defineProperties(element, {
    scrollHeight: {configurable: true, value: 2400}, clientHeight: {configurable: true, value: 400},
    scrollTop: {configurable: true, get: () => top}, scrollTo: {configurable: true, value: vi.fn()},
  });
  wrapper.vm.scrollToBottom(true); top = 200; wrapper.vm.update();
  expect(wrapper.vm.following).toBe(true);
  element.dispatchEvent(new WheelEvent("wheel", {deltaY: -10}));
  expect(wrapper.vm.following).toBe(false);
  wrapper.unmount();
});
