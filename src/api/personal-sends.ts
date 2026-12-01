import { invoke } from "@tauri-apps/api/core";
import type { ChatTurnContentBlock } from "../domain/chat-ipc";
import { workspaceMemoryScope } from "../authorization/personal-workspace";
import type { ModelIntent } from "./chat-model-client";

type Accepted = Readonly<{ status: "accepted"; sessionId: string; turnId: string; operationId: string }>;
type Refused = Readonly<{ status: "insufficient_credits"; balance_hundredths: number; revision: number }>;
export async function checkPersonalCreditRefusal(account: ReturnType<typeof workspaceMemoryScope>, contextId: string, requestId: string) {
  if (!account) return;
  const denied = await invoke<{ balance_hundredths: number; revision: number } | null>(
    "personal_take_expert_refusal", { contextId, requestId },
  ).catch(() => null);
  if (denied && account === workspaceMemoryScope() && Number.isSafeInteger(denied.balance_hundredths)
      && denied.balance_hundredths <= 0 && Number.isSafeInteger(denied.revision) && denied.revision > 0) {
    throw new InsufficientPersonalCredits(denied.balance_hundredths, denied.revision);
  }
}

export class PersonalSendAlreadyProcessed extends Error {}

export type ScheduleCreditRefusal = Readonly<{
  request_id: string; plan_id: string; plan_name: string; balance_hundredths: number; recorded_at: number;
}>;

export async function readScheduleCreditRefusals(contextId: string, requestId: string | null, planId: string | null = null): Promise<ScheduleCreditRefusal[]> {
  const scope = workspaceMemoryScope();
  if (!scope) throw new Error("personal_workspace_locked");
  const rows = await invoke<ScheduleCreditRefusal[]>("personal_schedule_refusals", { contextId, requestId, planId });
  if (scope !== workspaceMemoryScope() || !Array.isArray(rows) || rows.length > 100 || rows.some(row =>
    !row || typeof row.plan_id !== "string" || typeof row.plan_name !== "string" || typeof row.request_id !== "string" ||
    !Number.isSafeInteger(row.balance_hundredths) || row.balance_hundredths > 0 || !Number.isSafeInteger(row.recorded_at) ||
    (requestId !== null && row.request_id !== requestId) || (planId !== null && row.plan_id !== planId)
  )) throw new Error("personal_schedule_result_unavailable");
  return rows;
}

export class InsufficientPersonalCredits extends Error {
  constructor(readonly balance: number, readonly revision: number) {
    super("insufficient_credits");
  }
}

export async function submitPersonalTurn(contextId: string, projectId: string | null, sessionId: string | null,
  contentBlocks: readonly ChatTurnContentBlock[], operationId: string, modelIntent?: ModelIntent): Promise<Accepted> {
  const binding = workspaceMemoryScope();
  if (!binding) throw new Error("personal_workspace_locked");
  const value = await invoke<Accepted | Refused | {status: "already_processed"}>("personal_submit_turn", {
    contextId, projectId, sessionId, contentBlocks, operationId, ...(modelIntent ? { modelIntent } : {}),
  });
  if (workspaceMemoryScope() !== binding) throw new Error("personal_workspace_locked");
  if (value?.status === "already_processed") throw new PersonalSendAlreadyProcessed();
  if (value?.status === "insufficient_credits" && Number.isSafeInteger(value.balance_hundredths) &&
      value.balance_hundredths <= 0 && Number.isSafeInteger(value.revision) && value.revision > 0) {
    throw new InsufficientPersonalCredits(value.balance_hundredths, value.revision);
  }
  if (value?.status !== "accepted" || value.operationId !== operationId || !value.turnId ||
      !value.sessionId || (sessionId !== null && value.sessionId !== sessionId)) throw new Error("personal_send_unavailable");
  return value;
}
