// @vitest-environment happy-dom
import { enableAutoUnmount, mount } from "@vue/test-utils";
import { afterEach, expect, it } from "vitest";
import type { CatalogEntry } from "../../domain/experts-v2.generated";
import { expertDisplay, expertEntry } from "../../test/expert-fixture";
import ChatExpertControl from "./ChatExpertControl.vue";

enableAutoUnmount(afterEach);
const ready = { ...expertEntry, state: "ready" as const };
const secondReady = { ...ready, display: { ...expertDisplay, expertId: "second", displayName: "第二位专家" } };
const available = { ...expertEntry, display: { ...expertDisplay, expertId: "another", displayName: "待准备专家" } };
function setup(entries: readonly CatalogEntry[] = [available, ready, secondReady]) {
  return mount(ChatExpertControl, { attachTo: document.body, props: {
    entries, selected: null, disabled: false, loading: false,
    error: null, executionAvailable: true, busyKeys: new Set<string>(), operationErrors: {}, pendingKeys: [],
  } });
}
it("lists only prepared experts and marks the confirmed selection", async () => {
  const view = setup();
  expect(view.findAll('[role="radio"]').map(option => option.text())).toEqual([ready.display.displayName, secondReady.display.displayName]);
  await view.findAll('[role="radio"]')[1]!.trigger("click");
  expect(view.emitted("select")).toEqual([[secondReady]]);
  expect(view.find('[aria-checked="true"]').exists()).toBe(false);
  expect(view.emitted("close")).toBeUndefined();
  await view.setProps({ selected: secondReady.display });
  expect(view.findAll('[aria-checked="true"]')).toHaveLength(1);
  expect(view.get('[aria-checked="true"]').text()).toContain(secondReady.display.displayName);
  expect(view.get('[aria-checked="true"] .chat-resource-check svg').attributes("width")).toBe("14");
});
it("shows the empty state for a fresh account until its catalog reports a prepared expert", async () => {
  const states = ["available", "preparing", "unavailable", "incompatible"] as const;
  const entries = states.map(state => ({ ...expertEntry, state, display: { ...expertDisplay, expertId: state } }));
  const view = setup(entries);
  expect(view.find('[role="radio"]').exists()).toBe(false);
  expect(view.get(".expert-menu__empty").text()).toBe("暂无已召唤的专家");
  expect(view.emitted("refresh")).toEqual([[]]);
  await view.get("input").setValue(expertDisplay.displayName);
  expect(view.find('[role="radio"]').exists()).toBe(false);
  const prepared = { ...entries[0]!, state: "ready" as const };
  await view.setProps({ entries: [prepared, ...entries.slice(1)] });
  expect(view.get('[role="radio"]').text()).toBe(expertDisplay.displayName);
  await view.setProps({ entries, selected: prepared.display });
  expect(view.find('[role="radio"]').exists()).toBe(false);
  expect(view.emitted("select")).toBeUndefined();
  await view.get("footer button").trigger("click");
  expect(view.emitted("manage")).toEqual([[]]);
});
it("defaults to the first seven prepared experts and searches all prepared experts", async () => {
  const view = setup();
  const entries = Array.from({ length: 10 }, (_, index) => ({ ...ready, display: { ...ready.display, expertId: `expert-${index}`, displayName: `合成专家 ${index + 1}` } }));
  await view.setProps({ entries: [available, ...entries], selected: entries[9]!.display });
  expect(view.findAll('[role="radio"]').map(option => option.text())).toEqual(entries.slice(0, 7).map(entry => entry.display.displayName));
  expect(view.find('[aria-checked="true"]').exists()).toBe(false);
  const input = view.get('input[aria-label="搜索专家"]');
  await input.setValue(available.display.displayName);
  expect(view.find('[role="radio"]').exists()).toBe(false);
  expect(view.text()).toContain("没有找到匹配的专家");
  await input.setValue('合成专家');
  expect(view.findAll('[role="radio"]')).toHaveLength(10);
  await input.setValue('合成专家 10');
  expect(view.findAll('[role="radio"]')).toHaveLength(1);
  expect(view.get('[role="radio"]').attributes('aria-checked')).toBe('true');
  await view.get('[role="radio"]').trigger('click');
  expect(view.emitted('select')).toEqual([[entries[9]]]);
  await input.setValue('   ');
  expect(view.findAll('[role="radio"]')).toHaveLength(7);
  expect(view.emitted('select')).toHaveLength(1);
});
it("searches the full list, preserves it during refresh, and handles no matches and failures", async () => {
  const view = setup();
  const list = view.get('[role="radiogroup"]').element;
  await view.setProps({ refreshing: true });
  expect(view.get('[role="radiogroup"]').element).toBe(list);
  expect(view.find('.expert-menu__notice').exists()).toBe(false);
  await view.get('input[aria-label="搜索专家"]').setValue(secondReady.display.displayName);
  expect(view.findAll('[role="radio"]')).toHaveLength(1);
  await view.get("input").setValue("不存在的专家");
  expect(view.text()).toContain("没有找到匹配的专家");
  await view.findAll("button").find(b => b.text() === "清空搜索")!.trigger("click");
  expect(view.findAll('[role="radio"]')).toHaveLength(2);
  await view.setProps({ refreshing: false, entries: [], error: "读取失败" });
  expect(view.get('[role="alert"]').text()).toContain("读取失败");
  await view.findAll("button").find(b => b.text() === "重试")!.trigger("click");
  expect(view.emitted("refresh")).toHaveLength(2);
  await view.get("footer button").trigger("click");
  expect(view.emitted("manage")).toHaveLength(1);
  expect(view.emitted("close")).toHaveLength(1);
});
it("blocks selection during unresolved operations, busy tasks or an unavailable service", async () => {
  const view = setup();
  await view.setProps({ pendingKeys: [`${ready.display.expertId}@${ready.display.version}`] });
  expect(view.findAll('[role="radio"]')[0]!.text()).toContain("状态待确认");
  await view.findAll('[role="radio"]')[0]!.trigger("click");
  expect(view.emitted("select")).toBeUndefined();
  await view.setProps({ pendingKeys: [], disabled: true });
  expect(view.findAll('[role="radio"]:disabled')).toHaveLength(2);
  await view.setProps({ disabled: false, executionAvailable: false });
  expect(view.findAll('[role="radio"]:disabled')).toHaveLength(2);
});
it("supports keyboard navigation and leaves selection until explicit activation", async () => {
  const view = setup();
  const options = view.findAll<HTMLButtonElement>('[role="radio"]');
  options[0]!.element.focus();
  await options[0]!.trigger("keydown", { key: "End" });
  expect(document.activeElement).toBe(options[1]!.element);
  expect(view.emitted("select")).toBeUndefined();
  await options[1]!.trigger("click");
  expect(view.emitted("select")).toEqual([[secondReady]]);
});
