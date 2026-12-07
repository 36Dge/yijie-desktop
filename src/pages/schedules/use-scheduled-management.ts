import { computed, onScopeDispose, ref, shallowRef, watch } from "vue";
import { createScheduledTaskNativeClient, ScheduledTaskNativeError } from "../../api/scheduled-task-native-client";
import type { Requests, Responses, PlanCardOrder, FilterState, OperationCapabilities, IpcErrorCode, PlanMutation, PlanDetail } from "../../api/generated/scheduled-task-ipc-v2.gen";
import type { SavePlanRequest } from "../../domain/scheduled-plan-v2.generated";
import { useChatStore } from "../../stores/chat.store";
import { usePermissionStore } from "../../stores/permission.store";
import { useScheduledListsStore } from "../../stores/scheduled-lists.store";
import { onScheduledRunChanges } from "./scheduled-run-changes";

type Command = keyof Requests;
type Pending = Readonly<{ id: string; scope: string; kind: "save"; payload: SavePlanRequest } | { id: string; scope: string; kind: "pause" | "delete" | "enable"; payload: PlanMutation }>;
export function useScheduledManagement(client = createScheduledTaskNativeClient()) {
  const chat = useChatStore(); const permissions = usePermissionStore();
  const tab = ref("plans"); const search = ref(""); const state = ref<FilterState>("all"); const order = ref<PlanCardOrder>("created_desc"); const planFilter = ref<string | null>(null);
  const lists = useScheduledListsStore();
  const filters = computed(() => ({ limit: 20, search: search.value.trim(), state: state.value }));
  const planQuery = computed(() => ({ ...filters.value, order: order.value }));
  const recordQuery = computed(() => ({ ...filters.value, ...(planFilter.value ? { plan_id: planFilter.value } : {}) }));
  const planKey = computed(() => JSON.stringify(planQuery.value)), recordKey = computed(() => JSON.stringify(recordQuery.value));
  const planPage = computed(() => lists.plans.get(planKey.value)), recordPage = computed(() => lists.records.get(recordKey.value));
  const cards = computed(() => planPage.value?.items ?? []), records = computed(() => recordPage.value?.items ?? []);
  const activeKey = computed(() => tab.value === "plans" ? planKey.value : recordKey.value);
  const activePage = computed(() => tab.value === "plans" ? planPage.value : recordPage.value);
  const cursor = computed(() => activePage.value?.next_cursor);
  const capabilities = shallowRef<OperationCapabilities | null>(null);
  const loading = ref(false); const writing = ref(false); const error = ref<IpcErrorCode | null>(null); const notice = ref("");
  const initialLoading = computed(() => loading.value && !activePage.value);
  const success = ref("");
  const refreshVersion = ref(0);
  const pending = shallowRef<Pending | null>(null); const receipt = shallowRef<PlanDetail | null>(null);
  let epoch = 0; let disposed = false; let timer: ReturnType<typeof setTimeout> | undefined;
  const context = computed(() => chat.context?.contextId ?? null);
  const scope = computed(() => permissions.selectedTenantId);
  const canManage = computed(() => permissions.isReady && permissions.hasCapability("schedule.read") && capabilities.value?.save.available === true && context.value !== null && !pending.value);
  function errorCode(e: unknown): IpcErrorCode { return e instanceof ScheduledTaskNativeError ? e.code : "protocol_mismatch"; }
  async function call<C extends Command>(command: C, payload: Requests[C]["payload"], id: string = crypto.randomUUID()): Promise<Responses[C]["data"]> {
    const bound = context.value;
    if (!bound) throw new ScheduledTaskNativeError("context_invalid", id);
    const response = await client.call(command, { schemaVersion: 1, contextId: bound, requestId: id, payload } as Requests[C]);
    if (disposed || context.value !== bound) throw new ScheduledTaskNativeError("context_invalid", id);
    return response.data;
  }
  let liveRequested = false, liveReading = false;
  async function refresh(more = false, live = false) {
    if (disposed || (more && (loading.value || !cursor.value))) return;
    clearTimeout(timer);
    const current = ++epoch;
    const authority = lists.authority, selectedTab = tab.value, key = activeKey.value;
    const isCurrent = () => current === epoch && authority === lists.authority && selectedTab === tab.value && key === activeKey.value;
    if (!live) error.value = null;
    if (!authority) { loading.value = false; return; }
    if (!live) loading.value = true;
    try {
      const caps = live ? capabilities.value : await call("schedule_operation_capabilities_v1", {});
      if (!isCurrent() || !caps) return;
      capabilities.value = caps;
      if (!caps.save.available && caps.save.reason === "authority_missing") pending.value = null;
      if (!caps.read.available) { lists.clear(); return; }
      // Replace the loaded prefix atomically so returning to a paginated list preserves its rows.
      async function readPages<T>(previous: T[], load: (after?: string) => Promise<{ items: T[]; next_cursor?: string }>) {
        const items = more ? previous.slice() : [];
        let after = more ? cursor.value : undefined;
        do {
          const page = await load(after);
          if (!isCurrent()) return;
          items.push(...page.items);
          after = page.next_cursor;
        } while (!more && after && items.length < previous.length);
        return { items, next_cursor: after };
      }
      if (selectedTab === "plans") {
        const page = await readPages(cards.value, after => call("schedule_list_plan_cards_v1", {
          ...planQuery.value, ...(after ? {cursor:after} : {}),
        }));
        if (!isCurrent() || !page) return;
        lists.rememberPlans(key, page);
      } else {
        const page = await readPages(records.value, after => call("schedule_list_record_rows_v1", {
          ...recordQuery.value, ...(after ? {cursor:after} : {}),
        }));
        if (!isCurrent() || !page) return;
        lists.rememberRecords(key, page);
      }
      refreshVersion.value++;
    } catch (e) {
      if (isCurrent()) {
        error.value = errorCode(e);
        if (["context_invalid", "permission_denied", "scope_denied", "storage_disabled"].includes(error.value)) {
          lists.clear(); capabilities.value = null;
        }
      }
    } finally { if (current === epoch) loading.value = false; }
  }
  async function refreshLive() {
    if (!liveRequested || liveReading || loading.value || writing.value || pending.value || disposed) return;
    liveRequested = false;
    if (!context.value || !permissions.isReady || !permissions.hasCapability("schedule.read") || !capabilities.value?.read.available) return;
    liveReading = true;
    try { await refresh(false, true); }
    finally { liveReading = false; if (liveRequested) void refreshLive(); }
  }
  const stopLive = onScheduledRunChanges((id, plans) => {
    if (id !== context.value) return;
    if (tab.value === "plans" && state.value === "all" && !cards.value.some(card => plans.has(card.summary.plan_id))) return;
    if (tab.value === "records" && planFilter.value && !plans.has(planFilter.value)) return;
    liveRequested = true;
    void refreshLive();
  });
  watch([loading, writing, pending], () => { void refreshLive(); });
  function refreshAfterMutation() {
    // Other searches and the other tab can still contain a deleted or changed plan.
    for (const key of lists.plans.keys()) if (tab.value !== "plans" || key !== activeKey.value) lists.plans.delete(key);
    for (const key of lists.records.keys()) if (tab.value !== "records" || key !== activeKey.value) lists.records.delete(key);
    return refresh();
  }
  async function runPending(): Promise<boolean> {
    const action = pending.value;
    if (!action || action.scope !== scope.value || writing.value || !context.value) return false;
    writing.value = true; error.value = null; notice.value = ""; success.value = "";
    try {
      const result = action.kind === "save" ? await call("schedule_save_active_plan_v1", action.payload, action.id)
        : action.kind === "enable" ? await call("schedule_enable_plan_v1", action.payload, action.id)
        : action.kind === "pause" ? await call("schedule_pause_plan_v1", action.payload, action.id)
          : await call("schedule_delete_plan_v1", action.payload, action.id);
      if (pending.value !== action) return false;
      pending.value = null;
      // A deleted plan remains in storage for history, but is not a visible management receipt.
      success.value = action.kind === "delete" ? "" : action.kind === "save" ? (result.state === "enabled" ? "定时任务已保存并开启" : "定时任务已保存") : result.state === "enabled" ? "定时任务已开启" : "定时任务已关闭";
      const detail = action.kind === "delete" ? null : await call("schedule_get_plan_v1", { plan_id: result.plan_id }).catch(() => null);
      if (disposed || action.scope !== scope.value) return false;
      receipt.value = detail;
      await refreshAfterMutation(); return true;
    } catch (e) {
      if (pending.value !== action) return false;
      const code = errorCode(e);
      error.value = code;
      if (!["operation_unknown", "context_invalid"].includes(code)) pending.value = null;
      return false;
    } finally { writing.value = false; }
  }
  async function save(payload: Omit<SavePlanRequest, "request_id">) {
    if (!canManage.value || !scope.value) return false;
    receipt.value = null;
    const id = crypto.randomUUID();
    pending.value = Object.freeze({ kind: "save", id, scope: scope.value, payload: structuredClone({ ...payload, request_id: id }) });
    return runPending();
  }
  async function mutate(kind: "pause" | "delete" | "enable", payload: PlanMutation) {
    if (!canManage.value || !scope.value) return false;
    receipt.value = null;
    pending.value = Object.freeze({ kind, id: crypto.randomUUID(), scope: scope.value, payload: structuredClone(payload) });
    return runPending();
  }
  async function queryReceipt() {
    const action = pending.value;
    if (!action || action.scope !== scope.value || writing.value) return;
    writing.value = true; error.value = null;
    try {
      const result = await call("schedule_read_plan_mutation_receipt_v1", { original_request_id: action.id });
      if (pending.value !== action) return;
      if (result.observation === "observed") {
        receipt.value = action.kind === "delete" ? null : result.current_plan ?? null; pending.value = null;
        notice.value = "";
        success.value = action.kind === "delete" ? "" : "已确认操作结果，任务列表已更新";
        await refreshAfterMutation();
      } else notice.value = "尚未查到回执，结果仍不确定。可再次查证，或明确重试同一请求。";
    } catch (e) { if (pending.value === action) error.value = errorCode(e); }
    finally { writing.value = false; }
  }
  watch(scope, () => { pending.value = null; receipt.value = null; notice.value = ""; }, { flush: "sync" });
  watch(() => permissions.isReady && !permissions.hasCapability("schedule.read"), revoked => { if (revoked) pending.value = null; }, { flush: "sync" });
  watch(() => lists.authority, () => { liveRequested = false; capabilities.value = null; void refresh(); }, { immediate: true, flush: "sync" });
  watch([tab, activeKey, () => search.value.trim()], ([view, , text], [previousView, , previousText]) => {
    if (view === previousView && text !== previousText) {
      epoch++; clearTimeout(timer);
      loading.value = lists.authority !== null;
      timer = setTimeout(() => { void refresh(); }, 220);
    } else void refresh();
  });
  onScopeDispose(() => { disposed = true; stopLive(); epoch++; clearTimeout(timer); pending.value = null; });
  return { tab, search, state, order, planFilter, cards, records, capabilities, cursor, loading, initialLoading, writing, error, notice, success, refreshVersion, pending, receipt, context, canManage, call, refresh, save, mutate, queryReceipt, retryMutation: runPending };
}
