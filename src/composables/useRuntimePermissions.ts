import { computed, onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { runtimePermissionClient, type ChatPermissionState, type PermissionMode, type RuntimeApproval, type RuntimeApprovalDecision } from "../api/runtime-permission-client";
import { isPendingUserApproval, reviewableAction } from "../domain/runtime-approval-presentation";

export function useRuntimePermissions(context: () => string | null, session: () => string | null, running: () => boolean) {
  const state = shallowRef<ChatPermissionState | null>(null);
  const snapshot = shallowRef<readonly RuntimeApproval[]>([]);
  // The chat consumes this pending-only view, never the full audit snapshot.
  const approvals = computed(() => snapshot.value.filter(isPendingUserApproval));
  // Legacy live MCP requests have their own card, but still block a new turn.
  const hasBlockingApproval = computed(() => snapshot.value.some(r => r.status === "pending" && r.kind !== "auto_review"));
  const reviewActions = computed(() => snapshot.value.flatMap(request => reviewableAction(request) ?? []).reverse());
  const saving = ref(false);
  const deciding = ref<string | null>(null);
  const error = ref<string | null>(null);
  const failedOverride = ref<string | null>(null);
  const overrideNotice = computed(() => failedOverride.value && snapshot.value.some(r =>
    r.id === failedOverride.value && r.kind === "auto_review" && r.status !== "approved")
    ? "未能确认这项操作已获允许。你可以继续对话。" : null);
  const approvalsConnected = ref(false);
  let generation = 0;
  let mutation = 0;
  let disposed = false;
  let decisionFailure: { id: string; message: string } | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const busy = computed(() => running() || saving.value || deciding.value !== null || state.value?.busy === true || hasBlockingApproval.value);
  const ready = computed(() => state.value !== null && error.value === null && (session() === null || approvalsConnected.value));

  async function refresh(epoch = generation): Promise<void> {
    const contextId = context(); const sessionId = session();
    if (!contextId || disposed || epoch !== generation) return;
    const revision = mutation;
    const results = await Promise.allSettled([
      runtimePermissionClient.get(contextId, sessionId),
      sessionId ? runtimePermissionClient.approvals(contextId, sessionId) : Promise.resolve([]),
    ]);
    if (disposed || epoch !== generation || revision !== mutation) return;
    if (results[0].status === "fulfilled" && !saving.value) state.value = results[0].value;
    approvalsConnected.value = results[1].status === "fulfilled";
    if (results[1].status === "fulfilled" && !deciding.value) snapshot.value = results[1].value;
    const failed = results.find((r) => r.status === "rejected");
    if (failed?.status === "rejected") error.value = "暂时无法同步权限或审批，请重试。";
    else if (!saving.value && !deciding.value) {
      const failedDecision = decisionFailure;
      if (failedDecision && approvals.value.some((r) => r.id === failedDecision.id)) error.value = failedDecision.message;
      else { decisionFailure = null; error.value = null; }
    }
  }

  async function poll(epoch: number): Promise<void> {
    await refresh(epoch);
    if (disposed || epoch !== generation || !context()) return;
    timer = setTimeout(() => { void poll(epoch); }, running() ? 1000 : 2500);
  }

  watch([context, session], () => {
    generation += 1;
    decisionFailure = null;
    failedOverride.value = null;
    if (timer !== null) clearTimeout(timer);
    state.value = null; snapshot.value = []; saving.value = false; deciding.value = null; error.value = null; approvalsConnected.value = false;
    void poll(generation);
  }, { immediate: true, flush: "sync" });

  async function setMode(mode: PermissionMode, confirmFullAccess = false): Promise<boolean> {
    const id = context(); if (!id || !ready.value || busy.value) return false;
    const epoch = generation; const sessionId = session();
    mutation += 1;
    saving.value = true; error.value = null;
    try {
      const result = await runtimePermissionClient.set(id, sessionId, mode, confirmFullAccess);
      if (disposed || generation !== epoch) return false;
      state.value = result;
      return result.mode === mode && (mode !== "full" || result.fullAccessConfirmed);
    } catch { if (generation === epoch) { state.value = null; error.value = "权限保存结果尚未确认，正在重新读取。"; } return false; }
    finally { if (generation === epoch) { mutation += 1; saving.value = false; void refresh(epoch); } }
  }

  async function decide(approvalId: string, decision: RuntimeApprovalDecision): Promise<void> {
    const id = context(); const sessionId = session();
    const request = snapshot.value.find(r => r.id === approvalId);
    if (!id || !sessionId || deciding.value || !approvalsConnected.value || !request || request.kind === "mcp" || request.mcp ||
      (request.kind === "auto_review" ? decision !== "approve_once" || !reviewableAction(request) : !isPendingUserApproval(request)) ||
      (decision === "approve_similar" && (request.kind !== "command" || !request.commandPrefix?.length))) return;
    mutation += 1;
    const epoch = generation; deciding.value = approvalId; error.value = null; decisionFailure = null;
    if (request.kind === "auto_review") failedOverride.value = null;
    try {
      const result = await runtimePermissionClient.decide(id, sessionId, approvalId, decision);
      if (generation === epoch) snapshot.value = snapshot.value.map((r) => r.id === approvalId ? result : r);
    } catch {
      if (generation === epoch) {
        if (request.kind === "auto_review") failedOverride.value = approvalId;
        else {
          decisionFailure = { id: approvalId, message: "审批提交失败，请重试；操作是否执行以最新状态为准。" };
          error.value = decisionFailure.message;
        }
        approvalsConnected.value = false;
      }
    }
    finally { if (generation === epoch) { mutation += 1; deciding.value = null; void refresh(epoch); } }
  }

  onBeforeUnmount(() => { disposed = true; generation += 1; if (timer !== null) clearTimeout(timer); });
  return { state, approvals, hasBlockingApproval, reviewActions, saving, deciding, error, overrideNotice, ready, busy, approvalsConnected, setMode, decide, refresh: () => refresh() };
}
