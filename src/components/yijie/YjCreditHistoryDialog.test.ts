// @vitest-environment happy-dom
import { flushPromises, mount } from "@vue/test-utils";
import { afterEach, expect, it, vi } from "vitest";
import { defineComponent, h } from "vue";
import Dialog from "./YjCreditHistoryDialog.vue";

const { readPostings, readPricingLines } = vi.hoisted(() => ({ readPostings: vi.fn(), readPricingLines: vi.fn() }));
vi.mock("../../api/personal-credit-history", () => ({ readPostings, readPricingLines }));
const modal = defineComponent({
  props: { show: Boolean },
  setup(props, { slots }) { return () => props.show ? h("section", slots.default?.()) : null; },
});
function element(tag: string) {
  return defineComponent({ setup(_, { slots }) { return () => h(tag, slots.default?.()); } });
}
const stubs = { Modal: modal, NModal: modal, Button: element("button"), NButton: element("button"),
  ButtonGroup: element("div"), NButtonGroup: element("div") };
const item = { posting_id: "6c5dfefe-a889-4758-8ec5-b04b3e628476", kind: "turn_charge", revision: 2, delta_hundredths: -20 };
afterEach(() => vi.resetAllMocks());

it("shows the original journal and its recorded pricing details separately from the account balance", async () => {
  readPostings.mockResolvedValueOnce({ items: [] }).mockResolvedValueOnce({ items: [item] });
  readPricingLines.mockResolvedValue({ coverage: "partial", items: [{ meter: "kimi.k31.input", tariff: "recorded", basis: "supplier", quantity: 1000, unit_nano_cny: 13000 }] });
  const wrapper = mount(Dialog, { props: { show: true }, global: { stubs } });
  await flushPromises();
  expect(wrapper.text()).toContain("暂无积分流水");
  await wrapper.findAll("button").find(b => b.text() === "迁入前流水")!.trigger("click");
  await flushPromises();
  expect(readPostings).toHaveBeenLastCalledWith("imported", undefined);
  expect(wrapper.text()).toContain("−0.20");
  await wrapper.get(".posting").trigger("click");
  await flushPromises();
  expect(readPricingLines).toHaveBeenCalledWith(item.posting_id, undefined);
  expect(wrapper.text()).toContain("部分计价依据");
  expect(wrapper.text()).toContain("kimi.k31.input");
  wrapper.unmount();
});

it("ignores an older book response and permits a clean retry", async () => {
  let finish!: (value: unknown) => void;
  readPostings.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockRejectedValueOnce(Error("unavailable")).mockResolvedValueOnce({ items: [] });
  const wrapper = mount(Dialog, { props: { show: true }, global: { stubs } });
  await wrapper.findAll("button").find(b => b.text() === "迁入前流水")!.trigger("click");
  await flushPromises();
  finish({ items: [item] }); await flushPromises();
  expect(wrapper.find(".posting").exists()).toBe(false);
  await wrapper.get('[role="alert"] button').trigger("click"); await flushPromises();
  expect(wrapper.text()).toContain("暂无迁入前流水");
  wrapper.unmount();
});
