// @vitest-environment happy-dom
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { defineComponent, h } from "vue";
import { NDatePicker } from "naive-ui";
import type { UsagePage } from "../../api/personal-credit-history";
import Dialog from "./YjCreditHistoryDialog.vue";

const { claimCredits, messages, readCreditOverview, readCreditUsage, readPostings, readPricingLines } = vi.hoisted(() => ({
  claimCredits: vi.fn(), messages: { success: vi.fn(), warning: vi.fn() },
  readCreditOverview: vi.fn(), readCreditUsage: vi.fn(), readPostings: vi.fn(), readPricingLines: vi.fn(),
}));
vi.mock("naive-ui", async original => ({ ...await original<typeof import("naive-ui")>(), useMessage: () => messages }));
vi.mock("../../api/personal-credit-history", () => ({ claimCredits, readCreditOverview, readCreditUsage, readPostings, readPricingLines }));
const modal = defineComponent({
  props: { show: Boolean },
  setup(props, { slots }) { return () => props.show ? h("section", slots.default?.()) : null; },
});
function open() {
  return mount(Dialog, { props: { show: true }, global: { stubs: { Modal: modal, NModal: modal } } });
}
const items: UsagePage["items"] = Array.from({ length: 23 }, (_, i) => ({
  posting_id: '00000000-0000-4000-8000-' + String(i + 1).padStart(12, '0'),
  occurred_at: '2026-12-03T08:20:00Z', points_hundredths: 432, model: "kimi-k3-1-pro-high-v1", task_title: '库存复核 ' + (i + 1),
}));
enableAutoUnmount(afterEach);
const allowance = { amount_hundredths: 5000, claimed_count: 0, lifetime_limit: 4, threshold_hundredths: 1000 };
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(2026, 11, 3, 15));
  readCreditOverview.mockResolvedValue({
    balanceHundredths: 123456, revision: 27, allowance, debitCount: 23, latestDatedDebit: { pointsHundredths: 432, at: items[0]!.occurred_at },
  });
  readCreditUsage.mockImplementation(async (_dates, page, size) => ({
    items: items.slice((page - 1) * size, page * size), revision: 27, total: items.length,
  }));
});
afterEach(() => { vi.useRealTimers(); vi.resetAllMocks(); });

it("opens on the live account overview each time and loads usage on selection", async () => {
  const wrapper = open();
  await flushPromises();
  expect(wrapper.findAll('[role=tab]').map(t => t.text())).toEqual(["积分概览", "消耗明细"]);
  expect(wrapper.get('[role=tab][aria-selected=true]').text()).toBe("积分概览");
  expect(readCreditUsage).not.toHaveBeenCalled();
  const panel = wrapper.get('[role=tabpanel]');
  expect(readCreditOverview).toHaveBeenCalledOnce();
  expect(panel.findAll("dl strong").map(value => value.text())).toEqual(["1,234.56", "23", "4.32"]);
  expect(panel.get("time").attributes("datetime")).toBe(items[0]!.occurred_at);
  expect(panel.text()).not.toMatch(/套餐|月度|查看历史积分/);
  const purchase = panel.findAll("button").find(button => button.text() === "购买积分")!;
  expect(purchase.attributes("disabled")).toBeDefined();
  const purchaseHint = panel.get('[role="group"][aria-label="购买积分"]');
  await purchaseHint.trigger("mouseenter");
  await flushPromises();
  const description = document.getElementById(purchaseHint.attributes("aria-describedby")!);
  expect(description?.textContent).toBe("积分购买需要企业资质接通支付，您可以先申领积分");
  await purchaseHint.trigger("mouseleave");
  expect(purchaseHint.attributes("aria-describedby")).toBeUndefined();
  expect(wrapper.find("nav, table, .usage-filters").exists()).toBe(false);
  await wrapper.findAll('[role=tab]')[1]!.trigger("click");
  await flushPromises();
  expect(wrapper.findAll("th").map(t => t.text())).toEqual(["时间", "积分消耗", "模型", "请求"]);
  expect(wrapper.findAll("tbody tr")).toHaveLength(10);
  const row = wrapper.get("tbody tr");
  expect(row.findAll("td").slice(1).map(cell => cell.text())).toEqual(["4.32", "Kimi K3.1 Pro", "库存复核 1"]);
  expect(row.find("button, a, [tabindex]").exists()).toBe(false);
  await row.trigger("click");
  expect(wrapper.find("table").exists()).toBe(true);
  expect(wrapper.text()).not.toMatch(/迁入前流水|产品|导出|使用端|00000000/);
  expect(readPostings).not.toHaveBeenCalled();
  expect(readPricingLines).not.toHaveBeenCalled();
  await wrapper.setProps({ show: false });
  await wrapper.setProps({ show: true });
  await flushPromises();
  expect(wrapper.get('[role=tab][aria-selected=true]').text()).toBe("积分概览");
  expect(readCreditOverview).toHaveBeenCalledTimes(2);
});

it("offers a retry for an unavailable overview and shows a new account's empty usage", async () => {
  readCreditOverview.mockRejectedValueOnce({ code: "native_auth_tenant_invalid" })
    .mockResolvedValueOnce({ balanceHundredths: 3000, allowance, debitCount: 0, latestDatedDebit: null });
  const wrapper = open();
  await flushPromises();
  expect(wrapper.get('[role=alert]').text()).toContain("无权查看积分概览");
  expect(wrapper.find(".credit-metrics").exists()).toBe(false);
  await wrapper.get('[role=alert] button').trigger("click");
  await flushPromises();
  expect(wrapper.get(".balance strong").text()).toBe("30.00");
  expect(wrapper.get(".metric-empty").text()).toBe("暂无消耗");
});

it("uses the latest overview after leaving and reopening the tab", async () => {
  let finish!: (value: unknown) => void;
  readCreditOverview.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  const wrapper = open();
  const [account, usage] = wrapper.findAll('[role=tab]');
  expect(wrapper.text()).toContain("正在读取账户积分");
  await usage!.trigger("click");
  await account!.trigger("click");
  await flushPromises();
  finish({ balanceHundredths: 0, debitCount: 0, latestDatedDebit: null });
  await flushPromises();
  expect(wrapper.get(".balance strong").text()).toBe("1,234.56");
});

it.each([
  [1000, 0, "低于 10 积分时可申领"],
  [900, 4, "已达到每人累计 4 次的申领上限"],
])("explains ineligibility and disables confirmation at balance %s and count %s", async (balance, count, reason) => {
  readCreditOverview.mockResolvedValueOnce({ balanceHundredths: balance, debitCount: 0, latestDatedDebit: null, allowance: { ...allowance, claimed_count: count } });
  const wrapper = open();
  await flushPromises();
  await wrapper.get(".acquire-actions .claim-action").trigger("click");
  const dialog = wrapper.get('[role=alertdialog]');
  expect(dialog.text()).toContain(reason);
  expect(dialog.get(".claim-action").attributes("disabled")).toBeDefined();
  await dialog.get(".cancel-claim").trigger("click");
  expect(claimCredits).not.toHaveBeenCalled();
});

it("can cancel, retries the same claim after a network error, and announces only a committed grant", async () => {
  const account = { balanceHundredths: 999, revision: 2, debitCount: 1, latestDatedDebit: null, allowance };
  readCreditOverview.mockResolvedValueOnce(account).mockResolvedValueOnce({
    ...account, balanceHundredths: 5999, revision: 3, allowance: { ...allowance, claimed_count: 1 },
  });
  let finish!: (value: unknown) => void;
  claimCredits.mockRejectedValueOnce({ code: "native_auth_transport_failed" })
    .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  const wrapper = open();
  await flushPromises();
  const button = wrapper.get(".acquire-actions .claim-action");
  await button.trigger("click");
  await wrapper.get(".cancel-claim").trigger("click");
  expect(claimCredits).not.toHaveBeenCalled();
  await button.trigger("click");
  await wrapper.get(".confirm-actions .claim-action").trigger("click");
  await flushPromises();
  expect(wrapper.get('[role=alert]').text()).toContain("可重试本次申领");
  const confirm = wrapper.get(".confirm-actions .claim-action");
  await confirm.trigger("click");
  expect(confirm.attributes("disabled")).toBeDefined();
  expect(claimCredits.mock.calls[0]).toEqual(claimCredits.mock.calls[1]);
  expect(messages.success).not.toHaveBeenCalled();
  finish({ amount_hundredths: 5000 });
  await flushPromises();
  expect(messages.success).toHaveBeenCalledWith("申领成功，50 积分已到账");
  expect(wrapper.find('[role=alertdialog]').exists()).toBe(false);
  expect(wrapper.get(".balance strong").text()).toBe("59.99");
  expect(wrapper.get(".acquire-card .claim-count").text()).toBe("已申领 1 / 4 次");
});

it("keeps keyboard focus on the pagination controls inside the modal", async () => {
  mount(Dialog, { attachTo: document.body, props: { show: true }, global: { stubs: { transition: false } } });
  await flushPromises();
  document.querySelectorAll<HTMLButtonElement>('[role=tab]')[1]!.click();
  await flushPromises();
  const nav = document.querySelector<HTMLElement>('nav[aria-label="消耗明细分页"]')!;
  const size = nav.querySelector("select")!;
  const current = nav.querySelector<HTMLButtonElement>('button[aria-current="page"]')!;
  size.focus();
  expect(document.activeElement).toBe(size);
  current.focus();
  expect(document.activeElement).toBe(current);
});

it("pages at the same ledger revision and restarts on a size or date change", async () => {
  const wrapper = open();
  await wrapper.findAll('[role=tab]')[1]!.trigger("click");
  await flushPromises();
  const today = new Date(2026, 11, 3).getTime();
  const week = [new Date(2026, 10, 26).getTime(), today];
  expect(readCreditUsage).toHaveBeenLastCalledWith(week, 1, 10, undefined);
  expect(wrapper.get('[aria-label=上一页]').attributes("disabled")).toBeDefined();
  await wrapper.get('[aria-label=下一页]').trigger("click");
  await flushPromises();
  expect(readCreditUsage).toHaveBeenLastCalledWith(week, 2, 10, 27);
  expect(wrapper.get("tbody tr").text()).toContain("库存复核 11");
  await wrapper.get("select").setValue("50");
  await flushPromises();
  expect(readCreditUsage).toHaveBeenLastCalledWith(week, 1, 50, undefined);
  expect(wrapper.findAll("tbody tr")).toHaveLength(23);
  expect(wrapper.get('[aria-label=下一页]').attributes("disabled")).toBeDefined();
  expect(wrapper.findAll("option").map(o => o.text())).toEqual(["10条/页", "50条/页", "100条/页"]);
  await wrapper.findAll(".usage-presets button")[0]!.trigger("click");
  await flushPromises();
  expect(readCreditUsage).toHaveBeenLastCalledWith([today, today], 1, 50, undefined);
  const dates = [new Date(2026, 0, 8).getTime(), new Date(2026, 1, 9).getTime()];
  wrapper.getComponent(NDatePicker).vm.$emit("update:value", dates);
  await flushPromises();
  expect(readCreditUsage).toHaveBeenLastCalledWith(dates, 1, 50, undefined);
  expect(wrapper.find('.usage-presets [aria-pressed=true]').exists()).toBe(false);
  wrapper.getComponent(NDatePicker).vm.$emit("update:value", null);
  await flushPromises();
  expect(readCreditUsage).toHaveBeenLastCalledWith(null, 1, 50, undefined);
});

it("discards a late result and retries an unavailable account statement", async () => {
  let finish!: (page: UsagePage) => void;
  readCreditUsage.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockRejectedValueOnce({ code: "native_auth_tenant_invalid" })
    .mockResolvedValueOnce({ items: [], revision: 27, total: 0 });
  const wrapper = open();
  await wrapper.findAll('[role=tab]')[1]!.trigger("click");
  await wrapper.findAll(".usage-presets button")[2]!.trigger("click");
  await flushPromises();
  finish({ items, revision: 27, total: 23 });
  await flushPromises();
  expect(wrapper.get('[role=alert]').text()).toContain("无权");
  expect(wrapper.find("tbody tr").exists()).toBe(false);
  await wrapper.get('[role=alert] button').trigger("click");
  await flushPromises();
  expect(wrapper.text()).toContain("所选日期内暂无积分消耗");
  expect(wrapper.text()).toContain("共 0 条数据");
});
