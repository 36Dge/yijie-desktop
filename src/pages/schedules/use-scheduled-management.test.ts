// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vitest";
import { createPinia, setActivePinia } from "pinia";
import { effectScope, nextTick, reactive } from "vue";
import { createScheduledTaskNativeClient } from "../../api/scheduled-task-native-client";
import type { PlanCard, PlanCardPage, PlanCardQuery, Requests } from "../../api/generated/scheduled-task-ipc-v2.gen";
import { useScheduledManagement } from "./use-scheduled-management";
import { publishScheduledRunChanges } from "./scheduled-run-changes";

const stores = vi.hoisted(() => ({ chat: {} as object, permission: {} as object }));
vi.mock("../../stores/chat.store", () => ({ useChatStore: () => stores.chat }));
vi.mock("../../stores/permission.store", () => ({ usePermissionStore: () => stores.permission }));
const scopeId = "019c1a00-0000-7000-8000-000000000002";
const definition = { name: "管理验证", content: "仅保存，不执行", rule: { frequency: "daily" as const, time_zone: "Asia/Shanghai", local_time: "09:00" }, target: { mode: "dedicated_chat" as const } };
const plan = { plan_id: crypto.randomUUID(), revision: 1, schedule_epoch: 1, definition, state: "enabled" as const, target_state: "unbound" as const, effective_from: 1790000000, next_at: 1790038800, rule_version: 1, tzdb_version: "2026b" };
const summary = { plan_id: plan.plan_id, name: definition.name, revision: 1, raw_state: "enabled" as const, effective_state: "enabled" as const, target_mode: "dedicated_chat" as const, target_state: "unbound" as const };
const cleanup: (() => void)[] = [];
afterEach(() => { cleanup.splice(0).forEach(f => f()); });
function harness(listCards: (query: PlanCardQuery) => PlanCardPage | Promise<PlanCardPage> = () => ({items:[]})) {
  setActivePinia(createPinia());
  const chat = reactive({ context: { contextId: crypto.randomUUID() } as {contextId:string} | null });
  const permission = reactive({ selectedTenantId: scopeId as string | null, authorizationRevision: 1, isReady: true, hasCapability: () => true });
  stores.chat = chat; stores.permission = permission;
  const calls: { command: string; request: Requests[keyof Requests] }[] = [];
  let uncertain = false; let observed = true; let deleted = false;
  const native = createScheduledTaskNativeClient(async (command, args) => {
    const request = args.request as Requests[keyof Requests]; calls.push({ command, request });
    let data: unknown;
    switch (command) {
      case "schedule_operation_capabilities_v1": data = Object.fromEntries(["read","save","manual","automatic","draft","single_run"].map(k => [k, { available: k === "read" || k === "save", reason: k === "read" || k === "save" ? "ready" : "candidate_disabled" }])); break;
      case "schedule_list_plan_cards_v1": data = await listCards((request as Requests["schedule_list_plan_cards_v1"]).payload); break;
      case "schedule_get_plan_v1": data = { plan, summary }; break;
      case "schedule_save_active_plan_v1": if (uncertain) throw { schemaVersion: 1, requestId: request.requestId, code: "operation_unknown" }; data = plan; break;
      case "schedule_delete_plan_v1": deleted = true; if (uncertain) throw { schemaVersion: 1, requestId: request.requestId, code: "operation_unknown" }; data = { ...plan, state: "deleted" }; break;
      case "schedule_read_plan_mutation_receipt_v1": data = observed ? {observation:"observed", plan_id:plan.plan_id, current_plan: deleted ? {plan:{...plan,state:"deleted"},summary:{...summary,raw_state:"deleted",effective_state:"deleted"}} : {plan,summary}} : {observation:"not_observed"}; break;
      default: throw new Error(`Unexpected command ${command}`);
    }
    return {schemaVersion:1,requestId:request.requestId,data};
  });
  const scope = effectScope(); const state = scope.run(() => useScheduledManagement(native))!; cleanup.push(() => scope.stop());
  return { state, calls, chat, permission, uncertainty: (value: boolean) => { uncertain = value; }, observation: (value: boolean) => { observed = value; } };
}
it("updates a completed once plan and its next time without dropping loaded cards or showing a loading skeleton", async () => {
  const cursor = crypto.randomUUID();
  const cards: PlanCard[] = Array.from({length:23}, (_, i) => ({
    summary:{...summary,plan_id:i ? crypto.randomUUID() : summary.plan_id,next_at:1790038800},
    rule:{frequency:"once",local_time:"12:00",local_date:"2026-11-25",time_zone:"Asia/Shanghai"},content_preview:"单次任务",
  }));
  const h = harness(query => query.cursor ? {items:cards.slice(20)} : {items:cards.slice(0,20),next_cursor:cursor});
  await vi.waitFor(() => expect(h.state.cards.value).toHaveLength(20));
  await h.state.refresh(true);
  expect(h.state.cards.value).toHaveLength(23);
  const before = h.calls.length;
  cards[0] = {...cards[0]!,summary:{...summary,raw_state:"completed",effective_state:"completed"}};
  publishScheduledRunChanges("other-context", new Set([summary.plan_id]));
  expect(h.calls).toHaveLength(before);
  publishScheduledRunChanges(h.chat.context!.contextId, new Set([summary.plan_id]));
  expect(h.state.loading.value).toBe(false);
  await vi.waitFor(() => expect(h.state.cards.value[0]!.summary.raw_state).toBe("completed"));
  expect(h.state.cards.value[0]!.summary.next_at).toBeUndefined();
  expect(h.state.cards.value).toHaveLength(23);
  expect(h.calls.slice(before).map(c=>c.command)).toEqual(["schedule_list_plan_cards_v1","schedule_list_plan_cards_v1"]);
});
it("restores only matching searches and replaces cached contents when a fresh read finishes", async () => {
  const card: PlanCard = { summary, rule: definition.rule, content_preview: definition.content };
  let current: PlanCardPage = { items: [card] };
  let hold = false;
  let finish!: (result: PlanCardPage) => void;
  const h = harness(query => {
    if (query.search) return { items: [] };
    return hold ? new Promise(resolve => { finish = resolve; }) : current;
  });
  await vi.waitFor(() => expect(h.state.cards.value).toHaveLength(1));
  h.state.search.value = "其他任务"; await nextTick();
  expect(h.state.initialLoading.value).toBe(true);
  expect(h.state.cards.value).toEqual([]);
  await vi.waitFor(() => expect(h.state.loading.value).toBe(false));
  hold = true;
  h.state.search.value = ""; await nextTick();
  expect(h.state.initialLoading.value).toBe(false);
  expect(h.state.cards.value[0]?.summary.name).toBe(summary.name);
  await vi.waitFor(() => expect(finish).toBeDefined());
  current = { items: [{ ...card, summary: { ...summary, name: "已更新的任务" } }] };
  finish(current);
  await vi.waitFor(() => expect(h.state.cards.value[0]?.summary.name).toBe("已更新的任务"));
});
it("clears snapshots on loss of authority and ignores a late list read", async () => {
  const page: PlanCardPage = { items: [{ summary, rule: definition.rule, content_preview: definition.content }] };
  let hold = false;
  let finish!: (result: PlanCardPage) => void;
  const h = harness(() => hold ? new Promise(resolve => { finish = resolve; }) : page);
  await vi.waitFor(() => expect(h.state.cards.value).toHaveLength(1));
  hold = true;
  const refresh = h.state.refresh();
  await vi.waitFor(() => expect(finish).toBeDefined());
  h.permission.isReady = false;
  expect(h.state.cards.value).toEqual([]);
  finish(page); await refresh;
  expect(h.state.cards.value).toEqual([]);
  h.permission.authorizationRevision++;
  h.chat.context = { contextId: crypto.randomUUID() };
  h.permission.isReady = true;
  expect(h.state.initialLoading.value).toBe(true);
  expect(h.state.cards.value).toEqual([]);
  await vi.waitFor(() => expect(h.calls.filter(c => c.command === "schedule_list_plan_cards_v1")).toHaveLength(3));
  finish({ items: [] });
  await vi.waitFor(() => expect(h.state.loading.value).toBe(false));
});
it("saves and enables in one native write without a separate authorization", async () => {
  const h = harness(); await vi.waitFor(() => expect(h.state.canManage.value).toBe(true));
  expect(await h.state.save({definition})).toBe(true);
  expect(h.state.pending.value).toBeNull();
  expect(h.calls.some(c => /submit_draft|manual_run|confirm_grant|confirm_enable|rerun/.test(c.command))).toBe(false);
});
it("preserves an uncertain action across same-scope expiry and queries the original ID without rewriting", async () => {
  const h=harness(); await vi.waitFor(() => expect(h.state.canManage.value).toBe(true)); h.uncertainty(true);
  await h.state.save({definition}); const original=h.state.pending.value!;
  h.chat.context=null; await nextTick(); expect(h.state.pending.value).toBe(original);
  h.chat.context={contextId:crypto.randomUUID()}; await nextTick();
  await h.state.queryReceipt(); expect(h.state.pending.value).toBeNull();
  const writes=h.calls.filter(c=>c.command==="schedule_save_active_plan_v1"); expect(writes).toHaveLength(1);
  const read=h.calls.find(c=>c.command==="schedule_read_plan_mutation_receipt_v1")!;
  expect(read.request.payload).toEqual({original_request_id:original.id});
});
it("absence is unknown; only explicit retry resends the exact original management request", async () => {
  const h=harness(); await vi.waitFor(() => expect(h.state.canManage.value).toBe(true));h.uncertainty(true);h.observation(false);
  await h.state.save({definition}); await h.state.queryReceipt(); expect(h.state.pending.value).not.toBeNull();
  expect(h.calls.filter(c=>c.command==="schedule_save_active_plan_v1")).toHaveLength(1);
  h.uncertainty(false); await h.state.retryMutation();
  const writes=h.calls.filter(c=>c.command==="schedule_save_active_plan_v1"); expect(writes).toHaveLength(2);
  expect(writes[1]!.request).toEqual(writes[0]!.request);
});
it("scope changes clear pending input and prevent cross-scope replay", async () => {
  const h=harness(); await vi.waitFor(() => expect(h.state.canManage.value).toBe(true));h.uncertainty(true);await h.state.save({definition});
  h.permission.selectedTenantId=crypto.randomUUID();await nextTick();
  expect(h.state.pending.value).toBeNull();expect(await h.state.retryMutation()).toBe(false);
});
it("deletes without retaining a success banner or fetching a deleted plan for display", async () => {
  const h = harness(); await vi.waitFor(() => expect(h.state.canManage.value).toBe(true));
  expect(await h.state.mutate("delete", { plan_id: plan.plan_id, expected_revision: plan.revision })).toBe(true);
  expect(h.state.pending.value).toBeNull();
  expect(h.state.notice.value).toBe("");
  expect(h.state.receipt.value).toBeNull();
  expect(h.calls.filter(c => c.command === "schedule_get_plan_v1")).toHaveLength(0);
  expect(h.calls.filter(c => c.command === "schedule_list_plan_cards_v1")).toHaveLength(2);
});
it("clears a confirmed deletion without exposing its retained history receipt", async () => {
  const h = harness(); await vi.waitFor(() => expect(h.state.canManage.value).toBe(true)); h.uncertainty(true);
  await h.state.mutate("delete", { plan_id: plan.plan_id, expected_revision: plan.revision });
  expect(h.state.pending.value?.kind).toBe("delete");
  await h.state.queryReceipt();
  expect(h.state.pending.value).toBeNull();
  expect(h.state.notice.value).toBe("");
  expect(h.state.receipt.value).toBeNull();
  expect(h.calls.filter(c => c.command === "schedule_delete_plan_v1")).toHaveLength(1);
});
it("keeps an explicitly retried deletion quiet and reuses the original request", async () => {
  const h = harness(); await vi.waitFor(() => expect(h.state.canManage.value).toBe(true)); h.uncertainty(true);
  await h.state.mutate("delete", { plan_id: plan.plan_id, expected_revision: plan.revision });
  h.uncertainty(false);
  expect(await h.state.retryMutation()).toBe(true);
  const writes = h.calls.filter(c => c.command === "schedule_delete_plan_v1");
  expect(writes).toHaveLength(2); expect(writes[1]!.request).toEqual(writes[0]!.request);
  expect(h.state.notice.value).toBe(""); expect(h.state.receipt.value).toBeNull();
});
