import { invoke } from "@tauri-apps/api/core";
import type { ChatTurnContentBlock } from "../domain/chat-ipc";
import { workspaceMemoryScope } from "../authorization/personal-workspace";

type Accepted = Readonly<{ status: "accepted"; sessionId: string; turnId: string; operationId: string }>;
type Refused = Readonly<{ status: "insufficient_credits"; balance_hundredths: number; revision: number }>;
export class PersonalSendAlreadyProcessed extends Error {}

export class InsufficientPersonalCredits extends Error {
  constructor(readonly balance: number, readonly revision: number) {
    super("insufficient_credits");
  }
}

export async function submitPersonalTurn(contextId: string, projectId: string | null, sessionId: string | null,
  contentBlocks: readonly ChatTurnContentBlock[], operationId: string): Promise<Accepted> {
  const binding = workspaceMemoryScope();
  if (!binding) throw new Error("personal_workspace_locked");
  const value = await invoke<Accepted | Refused | {status: "already_processed"}>("personal_submit_turn", { contextId, projectId, sessionId, contentBlocks, operationId });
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
