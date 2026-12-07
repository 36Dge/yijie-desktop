// @vitest-environment happy-dom
import { mount, flushPromises, DOMWrapper } from "@vue/test-utils";
import { defineComponent, h } from "vue";
import { createPinia, setActivePinia } from "pinia";
import { createMemoryHistory, createRouter, RouterView } from "vue-router";
import { NDialogProvider, NMessageProvider } from "naive-ui";
import { afterEach, expect, it, vi } from "vitest";
import ScheduledTasksPage from "./ScheduledTasksPage.vue";
import { useChatStore } from "../../stores/chat.store";
import { usePermissionStore } from "../../stores/permission.store";
import type { PlanSummary, Requests, RecordDetail } from "../../api/generated/scheduled-task-ipc-v2.gen";
import { CHAT_EXECUTION_PREPARE_KEY } from "../../authorization/chat-authority-recovery";
import type { GrantView, RunView } from "../../domain/scheduled-execution.generated";
import type { PlanView, TimePreview } from "../../domain/scheduled-plan-v2.generated";
import { timeLabel } from "../../domain/scheduled-task-ui";
import * as personalSends from "../../api/personal-sends";
import * as personalProfile from "../../authorization/personal-profile";

const native = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
const disposers: (() => void)[] = [];
afterEach(() => { disposers.splice(0).forEach(f => f()); document.body.innerHTML = ""; vi.restoreAllMocks(); });

interface PageOptions {
  emptyLists?: boolean;
  beforeListRead?: () => Promise<void> | undefined;
  failToggle?: boolean;
  manualReady?: boolean;
  failRun?: boolean | "operation_unknown";
  state?: PlanView["state"];
  targetState?: PlanView["target_state"];
  rule?: PlanView["definition"]["rule"];
  previewTime?: () => TimePreview | Promise<TimePreview>;
}

async function page({ emptyLists = false, beforeListRead, failToggle = false, manualReady = false, failRun = false, state = "paused", targetState = "unbound", previewTime,
  rule = { frequency: "daily", time_zone: "Asia/Shanghai", local_time: "23:00" } }: PageOptions = {}) {
  const plan: PlanView = { plan_id: crypto.randomUUID(), revision: 1, schedule_epoch: 1, definition: { name: "午夜闹铃", content: "整理每日摘要", rule, target: { mode: "dedicated_chat" } }, state, target_state: targetState, effective_from: 1790000000, rule_version: 1, tzdb_version: "2026b" };
  const summary: PlanSummary = { plan_id: plan.plan_id, name: plan.definition.name, revision: 1, raw_state: state, effective_state: state, target_mode: plan.definition.target.mode, target_state: targetState };
  const grant: GrantView = { grant_id: crypto.randomUUID(), plan_id: plan.plan_id, plan_revision: 1, authorization_revision: 1, definition_digest: "a".repeat(64), workspace: { source: "managed_schedule", resource_id: plan.plan_id }, max_runs: 1, occupied_runs: 0, expires_at: Math.floor(Date.now() / 1000) + 600, state: "active" };
  const run: RunView = { run_id: crypto.randomUUID(), request_id: crypto.randomUUID(), plan_id: plan.plan_id, plan_revision: 1, schedule_epoch: 1, grant_id: grant.grant_id, operation_id: crypto.randomUUID(), trigger: "manual", workspace: grant.workspace, permission_mode: "ask", snapshot_digest: "b".repeat(64), delivery_state: "reserved", native_outcome: "unobserved", needs_attention: false };
  const detail: RecordDetail = { record: { kind: "run", key: { kind: "run", run_id: run.run_id }, plan: summary, run, conversation: { status: "unavailable" }, timing: { execution_time: "unknown", duration: "unknown", source: "no_execution_clock" }, attention: "none", business_result: "not_evaluated" }, configuration: { name: plan.definition.name, content: plan.definition.content, rule: plan.definition.rule, target_mode: plan.definition.target.mode } };
  let finishRun: (() => void) | undefined;
  const calls: { command: string; request: Requests[keyof Requests] }[] = [];
  let finishDelete: (() => void) | undefined;
  native.invoke.mockImplementation(async (command: string, args: { request: Requests[keyof Requests] }) => {
    const { request } = args; calls.push({ command, request });
    if (beforeListRead && (command === "schedule_list_plan_cards_v1" || command === "schedule_list_record_rows_v1")) await beforeListRead();
    let data: unknown;
    switch (command) {
      case "schedule_operation_capabilities_v1": data = Object.fromEntries(["read", "save", "manual", "automatic", "draft", "single_run"].map(k => [k, { available: k === "read" || k === "save" || (k === "single_run" && manualReady), reason: k === "read" || k === "save" || (k === "single_run" && manualReady) ? "ready" : "candidate_disabled" }])); break;
      case "schedule_list_plan_cards_v1": data = { items: emptyLists || plan.state === "deleted" ? [] : [{ summary, content_preview: plan.definition.content, rule: plan.definition.rule, created_at: plan.effective_from }] }; break;
      case "schedule_list_record_rows_v1": data = { items: emptyLists ? [] : [{ record: detail.record, name: plan.definition.name, content_preview: plan.definition.content, source: detail.record.kind === "run" ? "run_snapshot" : "current_plan_reference" }] }; break;
      case "schedule_list_plans_v1": data = { items: [summary] }; break;
      case "schedule_preview_rerun_v1": data = { confirmation: { original_run_id: run.run_id, original_snapshot_digest: run.snapshot_digest, plan_id: plan.plan_id, revision: plan.revision, definition_digest: "c".repeat(64) }, original: plan.definition, current: plan.definition }; break;
      case "schedule_confirm_single_run_v1": data = { grant, kind: "manual" }; break;
      case "schedule_manual_run_v1":
        await new Promise<void>(resolve => { finishRun = resolve; });
        if (failRun) throw { schemaVersion: 1, requestId: request.requestId, code: typeof failRun === "string" ? failRun : "reservation_busy" };
        data = run; break;
      case "schedule_get_record_v1": data = detail; break;
      case "schedule_get_plan_v1": data = { plan, summary }; break;
      case "schedule_preview_time_v1": data = previewTime ? await previewTime() : { skipped_slots: [], candidates_examined: 1, rule_version: 1, tzdb_version: "2026b" }; break;
      case "schedule_enable_plan_v1":
      case "schedule_pause_plan_v1":
        if (failToggle) throw { schemaVersion: 1, requestId: request.requestId, code: "revision_conflict" };
        plan.state = command === "schedule_enable_plan_v1" ? "enabled" : "paused"; plan.revision++;
        summary.raw_state = plan.state; summary.effective_state = plan.state; summary.revision = plan.revision;
        data = plan; break;
      case "schedule_delete_plan_v1":
        await new Promise<void>(resolve => { finishDelete = resolve; });
        plan.state = "deleted"; plan.revision++; data = plan; break;
      default: throw new Error(`Unexpected native call: ${command}`);
    }
    return { schemaVersion: 1, requestId: request.requestId, data };
  });
  const pinia = createPinia(); setActivePinia(pinia);
  const permission = usePermissionStore(); permission.phase = "ready"; permission.selectedTenantId = crypto.randomUUID(); permission.authorizationRevision = 1;
  vi.spyOn(permission, "hasCapability").mockReturnValue(true);
  const chat = useChatStore(); chat.phase = "ready"; chat.context = { contextId: crypto.randomUUID(), expiresAtEpochSeconds: 2_000_000_000, allowedActions: ["read_sessions"] };
  const router = createRouter({ history: createMemoryHistory(), routes: [
    { path: "/scheduled-tasks", component: ScheduledTasksPage },
    { path: "/settings", component: defineComponent(() => () => h("div", "设置")) },
  ] });
  await router.push("/scheduled-tasks"); await router.isReady();
  const root = mount(defineComponent({ setup: () => () => h(NDialogProvider, null, { default: () => h(NMessageProvider, null, { default: () => h(RouterView) }) }) }), { attachTo: document.body, global: { plugins: [pinia, router], provide: { [CHAT_EXECUTION_PREPARE_KEY as symbol]: async () => true } } });
  disposers.push(() => root.unmount()); await flushPromises();
  return { root, router, calls, detail, run, finishRun: () => finishRun?.(), finishDelete: () => finishDelete?.() };
}

function dialogButton(label: string) {
  return Array.from(document.querySelectorAll<HTMLButtonElement>('[role="alertdialog"] button')).find(b => b.textContent === label)!;
}

function dailyPreview(date: string) {
  const slot = `${date}T09:00`;
  return { logical_slot: slot, next_at: new Date(slot).getTime() / 1000, skipped_slots: [], candidates_examined: 1, rule_version: 1, tzdb_version: "2026b" } satisfies TimePreview;
}

it("opens the form from the header or empty list with expanded settings and a prepared time that refreshes at the execution boundary", async () => {
  const today = dailyPreview("2026-11-25"), tomorrow = dailyPreview("2026-11-26");
  const clock = vi.spyOn(Date, "now").mockReturnValue((today.next_at - 60) * 1000);
  const previewTime = vi.fn().mockResolvedValueOnce(today).mockResolvedValueOnce(tomorrow);
  const { root } = await page({ emptyLists: true, previewTime });
  const body = new DOMWrapper(document.body);
  const headerButtons = root.get("header").findAll("button");
  expect(headerButtons.map(button => button.text())).toEqual(["新建定时任务"]);
  const [create] = headerButtons;
  expect(previewTime).toHaveBeenCalledOnce();
  for (const trigger of [root.get(".schedule-empty button"), create]) {
    await trigger.trigger("click");
    expect(body.get(".schedule-form__preview").attributes("data-state")).toBe("ready");
    expect(body.get(".schedule-form__next strong").text()).toBe(timeLabel(today.next_at));
    expect(previewTime).toHaveBeenCalledOnce();
    const settings = body.get<HTMLDetailsElement>("details.schedule-form__settings");
    expect(settings.element.open).toBe(true);
    await settings.get("summary").trigger("click");
    expect(settings.element.open).toBe(false);
    await body.get('button[aria-label="关闭弹窗"]').trigger("click");
  }
  clock.mockReturnValue(today.next_at * 1000);
  await create.trigger("click");
  await flushPromises();
  expect(previewTime).toHaveBeenCalledTimes(2);
  expect(body.get(".schedule-form__next strong").text()).toBe(timeLabel(tomorrow.next_at));
});

it("opens immediately during a pending native preview and fills the time into the same visible panel", async () => {
  let finish!: (result: TimePreview) => void;
  const previewTime = vi.fn(() => new Promise<TimePreview>(resolve => { finish = resolve; }));
  const { root } = await page({ emptyLists: true, previewTime });
  await root.get(".schedule-empty button").trigger("click");
  const body = new DOMWrapper(document.body);
  const panel = body.get(".schedule-form__preview");
  const heading = panel.get(".schedule-form__next-meta").element;
  expect(heading.textContent).toContain("启用后预计执行");
  expect(heading.textContent).toContain(Intl.DateTimeFormat().resolvedOptions().timeZone);
  expect(panel.attributes("aria-busy")).toBe("true");
  await body.get('input[aria-label="任务名称"]').setValue("巡检");
  await body.get('textarea[aria-label="任务内容"]').setValue("核对商品信息");
  expect(body.get<HTMLButtonElement>('button[type="submit"]').element.disabled).toBe(true);
  expect(previewTime).toHaveBeenCalledOnce();
  finish(dailyPreview("2026-11-26"));
  await flushPromises();
  expect(panel.get(".schedule-form__next-meta").element).toBe(heading);
  expect(panel.attributes("aria-busy")).toBe("false");
  expect(body.get<HTMLButtonElement>('button[type="submit"]').element.disabled).toBe(false);
  expect(previewTime).toHaveBeenCalledOnce();
});

it("retries a failed preload on click and refreshes a slot that passes while that read is pending", async () => {
  const today = dailyPreview("2026-11-25"), tomorrow = dailyPreview("2026-11-26");
  const clock = vi.spyOn(Date, "now").mockReturnValue(today.next_at * 1000 - 1000);
  let finish!: (result: TimePreview) => void;
  const previewTime = vi.fn()
    .mockRejectedValueOnce(new Error("Preview unavailable"))
    .mockImplementationOnce(() => new Promise<TimePreview>(resolve => { finish = resolve; }))
    .mockResolvedValueOnce(tomorrow);
  const { root } = await page({ emptyLists: true, previewTime });
  expect(previewTime).toHaveBeenCalledOnce();
  await root.get(".schedule-empty button").trigger("click");
  expect(previewTime).toHaveBeenCalledTimes(2);
  clock.mockReturnValue(today.next_at * 1000);
  finish(today);
  await flushPromises();
  expect(previewTime).toHaveBeenCalledTimes(3);
  expect(new DOMWrapper(document.body).get(".schedule-form__next strong").text()).toBe(timeLabel(tomorrow.next_at));
});

it("offers the first plan form from the empty list and waits for results when switching to empty history", async () => {
  const { root, calls } = await page({ emptyLists: true });
  const empty = () => root.get(".schedule-empty");
  expect(empty().get("h2").text()).toBe("还没有定时任务");
  await empty().get("button").trigger("click");
  await flushPromises();
  const editor = new DOMWrapper(document.body).get('[role="dialog"][aria-label="新建定时任务"]');
  await editor.findAll("button").find(button => button.text() === "取消")!.trigger("click");

  await root.get("#scheduled-panel-tab-records").trigger("click");
  expect(root.get("#scheduled-panel").attributes("aria-busy")).toBe("true");
  expect(root.find(".schedule-empty").exists()).toBe(false);
  await vi.waitFor(() => expect(empty().get("h2").text()).toBe("还没有执行记录"));
  expect(empty().get("button").text()).toBe("查看定时任务");
  await empty().get("button").trigger("click");
  await vi.waitFor(() => expect(empty().get("h2").text()).toBe("还没有定时任务"));
  expect(calls.some(call => call.command === "schedule_save_active_plan_v1" || call.command === "schedule_manual_run_v1")).toBe(false);
});

it.each([true, false])("keeps both previously read tabs visible during navigation and revalidation (empty=%s)", async emptyLists => {
  let gate: Promise<void> | undefined;
  let release!: () => void;
  const hold = () => { gate = new Promise<void>(resolve => { release = resolve; }); };
  const { root, router, calls } = await page({ emptyLists, beforeListRead: () => gate });
  const panel = () => root.get("#scheduled-panel");
  const expectContent = (tab: "plans" | "records") => {
    expect(panel().find(".n-skeleton").exists()).toBe(false);
    if (emptyLists) expect(panel().get("h2").text()).toBe(tab === "plans" ? "还没有定时任务" : "还没有执行记录");
    else expect(panel().get(tab === "plans" ? ".schedule-plan-card" : ".scheduled-records__row").text()).toContain("午夜闹铃");
  };
  expectContent("plans");
  hold();
  await root.get("#scheduled-panel-tab-records").trigger("click");
  await flushPromises();
  expect(panel().find(".n-skeleton").exists()).toBe(true);
  release(); await flushPromises();
  expectContent("records");

  hold();
  await root.get("#scheduled-panel-tab-plans").trigger("click"); await flushPromises();
  expectContent("plans");
  await root.get("#scheduled-panel-tab-records").trigger("click"); await flushPromises();
  expectContent("records");
  await router.push("/settings"); await router.push("/scheduled-tasks"); await flushPromises();
  expectContent("plans");
  await root.get("#scheduled-panel-tab-records").trigger("click"); await flushPromises();
  expectContent("records");
  expect(panel().attributes("aria-busy")).toBe("true");
  release(); await flushPromises();
  expect(panel().attributes("aria-busy")).toBe("false");
  expect(calls.filter(call => call.command === "schedule_list_record_rows_v1")).toHaveLength(3);
});

it("keeps credit-only execution history visible while the account records refresh", async () => {
  vi.spyOn(personalProfile, "personalLoginEnabled", "get").mockReturnValue(true);
  const row = { request_id: crypto.randomUUID(), plan_id: crypto.randomUUID(), plan_name: "晨间巡检", balance_hundredths: 0, recorded_at: 1790000000 };
  const credits = vi.spyOn(personalSends, "readScheduleCreditRefusals").mockResolvedValue([row]);
  const { root } = await page({ emptyLists: true });
  await root.get("#scheduled-panel-tab-records").trigger("click"); await flushPromises();
  const history = () => root.get('[aria-label="积分不足的运行记录"]');
  expect(history().text()).toContain("晨间巡检");
  await root.get("#scheduled-panel-tab-plans").trigger("click"); await flushPromises();
  let release!: (rows: typeof row[]) => void;
  credits.mockImplementationOnce(() => new Promise(resolve => { release = resolve; }));
  await root.get("#scheduled-panel-tab-records").trigger("click"); await flushPromises();
  expect(history().text()).toContain("晨间巡检");
  expect(root.find(".n-skeleton").exists()).toBe(false);
  expect(root.find(".schedule-empty").exists()).toBe(false);
  release([]); await flushPromises();
  expect(root.get(".schedule-empty h2").text()).toBe("还没有执行记录");
});

it("keeps confirmed empty records visible when the supplementary history is unavailable", async () => {
  vi.spyOn(personalProfile, "personalLoginEnabled", "get").mockReturnValue(true);
  vi.spyOn(personalSends, "readScheduleCreditRefusals").mockRejectedValue(new Error("暂时无法读取"));
  const beforeListRead = vi.fn<() => Promise<void> | undefined>();
  const { root } = await page({ emptyLists: true, beforeListRead });
  const records = root.get("#scheduled-panel-tab-records");
  await records.trigger("click"); await flushPromises();
  expect(root.get("#scheduled-panel").text()).toContain("暂时无法读取积分不足的运行记录");
  await root.get("#scheduled-panel-tab-plans").trigger("click"); await flushPromises();
  let release!: () => void;
  beforeListRead.mockReturnValueOnce(new Promise(resolve => { release = resolve; }));
  await records.trigger("click"); await flushPromises();
  expect(root.get(".schedule-empty h2").text()).toBe("还没有执行记录");
  expect(root.find(".n-skeleton").exists()).toBe(false);
  release(); await flushPromises();
});

it("shows a clear-filter action for an empty search and restores the first-use action after clearing", async () => {
  const { root } = await page({ emptyLists: true });
  const search = root.get<HTMLInputElement>('input[aria-label="搜索任务名称或内容"]');
  await search.setValue("明日巡检");
  await vi.waitFor(() => expect(root.get(".schedule-empty h2").text()).toBe("没有匹配的记录"));
  const clear = root.get(".schedule-empty button");
  expect(clear.text()).toBe("清空筛选");
  await clear.trigger("click");
  await vi.waitFor(() => expect(root.get(".schedule-empty button").text()).toBe("创建第一个任务"));
  expect(search.element.value).toBe("");
});

it("shows the task name and retained-history explanation, and cancels without deleting", async () => {
  const { root, calls } = await page();
  await root.get('[aria-label="删除任务"]').trigger("click"); await flushPromises();
  const modal = document.querySelector('[role="alertdialog"]')!;
  expect(modal.textContent).toContain("删除定时任务？");
  expect(modal.textContent).toContain("确定要删除「午夜闹铃」吗？此操作无法撤销。删除后不再自动执行，已有执行对话和运行日志会保留。");
  dialogButton("取消").click(); await flushPromises();
  expect(new DOMWrapper(document.querySelector('[role="alertdialog"]')!).isVisible()).toBe(false);
  expect(root.findAll(".schedule-plan-card")).toHaveLength(1);
  expect(calls.some(c => c.command === "schedule_delete_plan_v1")).toBe(false);
});

it("submits deletion once, blocks repeated clicks while saving, and leaves only the updated list", async () => {
  const { root, calls, finishDelete } = await page();
  await root.get('[aria-label="删除任务"]').trigger("click"); await flushPromises();
  dialogButton("删除").click(); await flushPromises();
  expect(dialogButton("取消").disabled).toBe(true);
  expect(dialogButton("删除").disabled).toBe(true);
  dialogButton("删除").click();
  expect(calls.filter(c => c.command === "schedule_delete_plan_v1")).toHaveLength(1);
  finishDelete(); await flushPromises();
  expect(new DOMWrapper(document.querySelector('[role="alertdialog"]')!).isVisible()).toBe(false);
  expect(root.findAll(".schedule-plan-card")).toHaveLength(0);
  expect(root.text()).toContain("还没有定时任务");
  expect(root.text()).not.toContain("计划已删除，历史记录已保留");
  expect(root.find('[aria-label="已查证的计划"]').exists()).toBe(false);
  expect(root.text()).not.toContain("当前版本");
  expect(root.text()).not.toContain("午夜闹铃");
});


it("switches on and off directly and announces both successful changes", async () => {
  const { root, calls } = await page();
  await root.get('[role="switch"]').trigger("click"); await flushPromises();
  expect(root.get('[role="switch"]').attributes("aria-checked")).toBe("true");
  expect(document.body.textContent).toContain("定时任务已开启");
  expect(root.text()).not.toContain("确认自动运行");
  await root.get('[role="switch"]').trigger("click"); await flushPromises();
  expect(root.get('[role="switch"]').attributes("aria-checked")).toBe("false");
  expect(document.body.textContent).toContain("定时任务已关闭");
  expect(calls.filter(c => c.command === "schedule_enable_plan_v1")).toHaveLength(1);
  expect(calls.filter(c => c.command === "schedule_pause_plan_v1")).toHaveLength(1);
  expect(calls.some(c => c.command === "schedule_confirm_enable_v1")).toBe(false);
});

it("keeps the switch off and reports the error if enabling fails", async () => {
  const { root } = await page({ failToggle: true });
  await root.get('[role="switch"]').trigger("click"); await flushPromises();
  expect(root.get('[role="switch"]').attributes("aria-checked")).toBe("false");
  expect(document.body.textContent).not.toContain("定时任务已开启");
  expect(root.find('[role="alert"]').exists()).toBe(true);
});

it("groups edit and the switch above the matching history, run and delete icons", async () => {
  const { root } = await page({ manualReady: true });
  const card = root.get(".schedule-plan-card");
  const controls = card.get(".schedule-card__controls");
  expect(controls.findAll('button, [role="switch"]').map(control => control.attributes("aria-label"))).toEqual([
    "编辑 午夜闹铃", "开启 午夜闹铃",
  ]);
  const actions = card.get('[role="group"][aria-label="任务操作"]');
  const labels = ["查看历史记录", "立即执行", "删除任务"];
  expect(actions.findAll("button").map(button => button.attributes("aria-label"))).toEqual(labels);
  for (const label of labels) {
    const svg = actions.get(`button[aria-label="${label}"] svg`);
    expect(svg.attributes()).toMatchObject({
      width: "16", height: "16", viewBox: "0 0 24 24",
      fill: "none", stroke: "currentColor", "stroke-width": "1.6875",
      "stroke-linecap": "round", "stroke-linejoin": "round",
    });
  }
  expect(actions.find('button[aria-label="立即执行"] circle').exists()).toBe(false);
});

it("opens the editor only from the card's edit button", async () => {
  const { root, calls } = await page();
  const card = root.get(".schedule-plan-card");
  await card.trigger("click");
  await card.get("h2").trigger("click");
  await card.get(".schedule-card__content").trigger("click");
  await flushPromises();
  expect(calls.some(call => call.command === "schedule_get_plan_v1")).toBe(false);
  expect(document.querySelector('[role="dialog"]')).toBeNull();

  const editButton = card.get<HTMLButtonElement>('button[aria-label="编辑 午夜闹铃"]');
  await editButton.trigger("mouseenter");
  editButton.element.focus();
  await flushPromises();
  expect(document.activeElement).toBe(editButton.element);
  expect(document.querySelector(".n-tooltip, [role=tooltip]")).toBeNull();
  expect(editButton.attributes("title")).toBeUndefined();
  await editButton.trigger("click");
  await flushPromises();
  const editor = new DOMWrapper(document.body).get('[role="dialog"][aria-label="编辑定时任务"]');
  expect(editor.get<HTMLInputElement>('input[aria-label="任务名称"]').element.value).toBe("午夜闹铃");
  expect(editor.get<HTMLDetailsElement>("details.schedule-form__settings").element.open).toBe(false);
  expect(calls.filter(call => call.command === "schedule_get_plan_v1")).toHaveLength(1);
});

it("explains a finished one-time schedule without submitting an enable request", async () => {
  const { root, calls } = await page({ state: "completed", rule: { frequency: "once", local_date: "2026-11-25", local_time: "13:05", time_zone: "Asia/Shanghai" } });
  const toggle = root.get('[role="switch"]');
  await toggle.trigger("click");
  const notice = new DOMWrapper(document.body).get('[role="dialog"][aria-label="一次性任务已结束"]');
  expect(notice.text()).toContain("原定的执行时间已过");
  expect(notice.text()).toContain("编辑时间");
  expect(toggle.attributes("aria-checked")).toBe("false");
  await notice.findAll("button").find(button => button.text() === "关闭")!.trigger("click");
  await flushPromises();
  expect(notice.isVisible()).toBe(false);
  expect(root.find('[role="alert"]').exists()).toBe(false);
  expect(calls.some(call => call.command === "schedule_enable_plan_v1" || call.command === "schedule_get_plan_v1")).toBe(false);
});

it("allows a pending one-time schedule to be enabled directly", async () => {
  const { root, calls } = await page({ rule: { frequency: "once", local_date: "2099-01-01", local_time: "13:05", time_zone: "Asia/Shanghai" } });
  await root.get('[role="switch"]').trigger("click");
  await flushPromises();
  expect(calls.filter(call => call.command === "schedule_enable_plan_v1")).toHaveLength(1);
  expect(document.querySelector('[aria-label="一次性任务已结束"]')).toBeNull();
});

it("shows why a missing dedicated chat disables the switch and keeps editing available", async () => {
  const { root, calls } = await page({ targetState: "missing" });
  const card = root.get(".schedule-plan-card");
  const toggle = card.get('[role="switch"]');
  expect(toggle.attributes("aria-disabled")).toBe("true");
  const status = card.get(`[id="${toggle.attributes("aria-describedby")}"]`);
  expect(status.text()).toContain("已关闭");
  expect(status.text()).toContain("专属聊天已删除");
  await toggle.trigger("click");
  expect(calls.some(call => call.command === "schedule_enable_plan_v1")).toBe(false);
  expect(card.get('button[aria-label="编辑 午夜闹铃"]').attributes("disabled")).toBeUndefined();
});


it("starts immediately without a dialog and shows a closable toast after native acceptance", async () => {
  const { root, calls, finishRun } = await page({ manualReady: true });
  await root.get('[aria-label="立即执行"]').trigger("click"); await flushPromises();
  expect(document.querySelector('[aria-label="确认运行一次"]')).toBeNull();
  expect(document.body.textContent).not.toContain("任务已开始执行");
  expect(root.get('[aria-label="立即执行"]').attributes("disabled")).toBeDefined();
  await root.get('[aria-label="立即执行"]').trigger("click"); await flushPromises();
  expect(calls.filter(c => c.command === "schedule_manual_run_v1")).toHaveLength(1);
  finishRun(); await flushPromises();
  expect(document.body.textContent).toContain("任务已开始执行");
  expect(document.querySelector('.n-message .n-base-close')).not.toBeNull();
  expect(root.find('[aria-label="本次运行记录"]').exists()).toBe(false);
  expect(root.text()).not.toContain("授权已保存");
});

it("reports a rejected immediate run without a success toast or confirmation dialog", async () => {
  const { root, calls, finishRun } = await page({ manualReady: true, failRun: true });
  await root.get('[aria-label="立即执行"]').trigger("click"); await flushPromises();
  finishRun(); await flushPromises();
  expect(document.body.textContent).not.toContain("任务已开始执行");
  const alert = root.get('[aria-label="执行操作提示"]');
  expect(alert.text()).toContain("执行通道暂被占用");
  expect(alert.text()).toContain("后台清理");
  expect(root.findAll('[role="alert"]')).toHaveLength(1);
  expect(document.querySelector('.n-message--error')).toBeNull();
  expect(document.body.textContent).not.toContain("本次执行未获受理");
  expect(document.body.textContent).not.toContain("已有聊天正在排队");
  expect(document.querySelector('[aria-label="确认运行一次"]')).toBeNull();
  await alert.findAll('button').find(b => b.text() === "刷新列表")!.trigger("click"); await flushPromises();
  expect(root.find('[aria-label="执行操作提示"]').exists()).toBe(false);
  expect(calls.filter(c => c.command === "schedule_manual_run_v1")).toHaveLength(1);
});

it("removes stale rejection feedback after deleting the last task", async () => {
  const { root, finishRun, finishDelete } = await page({ manualReady: true, failRun: true });
  await root.get('[aria-label="立即执行"]').trigger("click"); await flushPromises();
  finishRun(); await flushPromises();
  expect(root.find('[aria-label="执行操作提示"]').exists()).toBe(true);
  await root.get('[aria-label="删除任务"]').trigger("click"); await flushPromises();
  dialogButton("删除").click(); await flushPromises(); finishDelete(); await flushPromises();
  expect(root.text()).toContain("还没有定时任务");
  expect(root.find('[aria-label="执行操作提示"]').exists()).toBe(false);
  expect(root.text()).not.toContain("本次执行未获受理");
});

it("allows dismissing a resolved error without changing tasks or submitting again", async () => {
  const { root, calls, finishRun } = await page({ manualReady: true, failRun: true });
  await root.get('[aria-label="立即执行"]').trigger("click"); await flushPromises();
  finishRun(); await flushPromises();
  await root.get('[aria-label="执行操作提示"] .n-alert__close').trigger("click"); await flushPromises();
  expect(root.find('[aria-label="执行操作提示"]').exists()).toBe(false);
  expect(root.findAll('.schedule-plan-card')).toHaveLength(1);
  expect(calls.filter(c => c.command === "schedule_manual_run_v1")).toHaveLength(1);
});

it("keeps uncertainty in one non-dismissible recovery alert across list refreshes", async () => {
  const { root, calls, finishRun } = await page({ manualReady: true, failRun: "operation_unknown" });
  await root.get('[aria-label="立即执行"]').trigger("click"); await flushPromises();
  finishRun(); await flushPromises();
  const alert = root.get('[aria-label="本次运行待查证"]');
  expect(root.findAll('[role="alert"]')).toHaveLength(1);
  expect(alert.text()).toContain("查证本次原请求");
  expect(alert.find('.n-alert__close').exists()).toBe(false);
  await root.get('#scheduled-panel-tab-records').trigger("click");
  await vi.waitFor(() => expect(root.find('.scheduled-records__row').exists()).toBe(true));
  expect(root.find('[aria-label="本次运行待查证"]').exists()).toBe(true);
  expect(calls.filter(c => c.command === "schedule_manual_run_v1")).toHaveLength(1);
});


it("opens a compact record dialog from the record row or its title without a view-record action", async () => {
  const { root, detail, run } = await page({ manualReady: true });
  run.delivery_state = "terminal"; run.native_outcome = "completed";
  detail.record.timing = { execution_time: "known", duration: "known", source: "runtime_read", started_at: 1790151297, duration_ms: 2505, time_zone: "Asia/Shanghai" };
  await root.get('#scheduled-panel-tab-records').trigger("click");
  await vi.waitFor(() => expect(root.find('.scheduled-records__row').exists()).toBe(true));
  expect(root.findAll('button').some(button => button.text() === "查看记录")).toBe(false);
  const list = root.get('table[aria-label="执行记录"]');
  expect(list.findAll('thead th').map(header => header.text())).toEqual(["执行时间", "任务名称", "执行状态", "耗时", "操作"]);
  expect(list.get('.scheduled-records__date').text()).toBe("2026-09-23");
  expect(list.get('.scheduled-records__clock').text()).toBe("16:14");
  expect(list.get('.scheduled-records__status').text()).toBe("已结束");
  expect(list.get('.scheduled-records__status').attributes("data-yj-tooltip")).toBeUndefined();
  expect(list.get('.scheduled-records__duration').text()).toBe("耗时 3 秒");
  for (const text of ["业务结果尚未评估", "聊天关联", "运行时快照", "计划当前", "整理每日摘要", "GMT+"]) expect(list.text()).not.toContain(text);
  await root.get('.scheduled-records__row').trigger("click"); await flushPromises();
  const modal = new DOMWrapper(document.querySelector('[aria-label="执行记录详情"]')!);
  expect(modal.findAll('dt').map(label => label.text())).toEqual(["任务名称", "执行状态", "触发方式", "执行时间", "执行耗时"]);
  expect(modal.text()).toContain("午夜闹铃"); expect(modal.text()).toContain("手动触发");
  expect(modal.text()).toContain("2026-09-23 16:14"); expect(modal.text()).toContain("3 秒");
  expect(modal.text()).not.toContain("整理每日摘要"); expect(modal.text()).not.toContain("业务结果尚未评估");
  expect(modal.find('[data-yj-tooltip*="Asia/Shanghai"]').exists()).toBe(false);
  expect(modal.findAll('button').find(button => button.text() === "查看完整对话")?.attributes("disabled")).toBeDefined();
  await modal.get('.n-card-header__close').trigger("click"); await flushPromises();
  await root.get('.scheduled-records__row .scheduled-records__title').trigger("click"); await flushPromises();
  expect(new DOMWrapper(document.querySelector('[aria-label="执行记录详情"]')!).isVisible()).toBe(true);
});

it("keeps row actions separate from opening record details", async () => {
  const { root, calls } = await page({ manualReady: true });
  await root.get('#scheduled-panel-tab-records').trigger("click");
  await vi.waitFor(() => expect(root.find('.scheduled-records__row').exists()).toBe(true));
  await root.findAll('.scheduled-records__row button').find(button => button.attributes("aria-label") === "重新执行")!.trigger("click"); await flushPromises();
  expect(document.querySelector('[aria-label="执行记录详情"]')).toBeNull();
  expect(document.querySelector('[aria-label="确认重新执行一次"]')).not.toBeNull();
  expect(calls.some(call => call.command === "schedule_get_record_v1")).toBe(false);
});


it("shows a skipped occurrence without inventing execution timing or offering unavailable actions", async () => {
  const { root, detail } = await page({ manualReady: true });
  const key = { kind: "occurrence" as const, plan_id: detail.record.plan.plan_id, schedule_epoch: 1, logical_slot: "2026-09-25T09:00" };
  detail.record = { kind: "occurrence", key, plan: detail.record.plan, occurrence: { key, scheduled_at: 1790298000, disposition: "skipped_paused" }, timing: { execution_time: "not_started", duration: "not_started", source: "no_execution_clock" } };
  delete detail.configuration;
  await root.get('#scheduled-panel-tab-records').trigger("click");
  await vi.waitFor(() => expect(root.find('.scheduled-records__row').exists()).toBe(true));
  expect(root.get('table[aria-label="执行记录"]').text()).toContain("暂停跳过");
  expect(root.get('table[aria-label="执行记录"]').text()).toContain("本次未执行");
  expect(root.get('table[aria-label="执行记录"]').text()).not.toContain("未开始");
  expect(root.findAll('.scheduled-records__actions button')).toHaveLength(0);
  await root.get('.scheduled-records__row .scheduled-records__title').trigger("click"); await flushPromises();
  const modal = new DOMWrapper(document.querySelector('[aria-label="执行记录详情"]')!);
  expect(modal.text()).toContain("暂停跳过"); expect(modal.text()).toContain("定时计划");
  expect(modal.findAll('dd').map(value => value.text()).filter(value => value === "未开始")).toHaveLength(2);
  for (const label of ["重新执行", "查看完整对话"]) expect(modal.findAll('button').find(button => button.text() === label)?.attributes("disabled")).toBeDefined();
});


it.each(["failed", "uncertain"] as const)("keeps %s status visible in the compact record list", async status => {
  const { root, run } = await page({ manualReady: true });
  run.delivery_state = status === "failed" ? "terminal" : "uncertain";
  run.native_outcome = status === "failed" ? "failed" : "unobserved";
  await root.get('#scheduled-panel-tab-records').trigger("click");
  await vi.waitFor(() => expect(root.find('.scheduled-records__row').exists()).toBe(true));
  expect(root.get('.scheduled-records__status').text()).toBe(status === "failed" ? "执行失败" : "结果待查证");
  expect(root.get('.scheduled-records__row').attributes('data-tone')).toBe(status === "failed" ? "error" : "warning");
});
