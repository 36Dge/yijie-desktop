import { invoke } from "@tauri-apps/api/core";
import { personalLoginEnabled } from "../authorization/personal-profile";
import type { components } from "./generated/turn-credits.gen";

export type CreditView = components["schemas"]["CreditView"];
type Turn = Readonly<{sessionId: string; turnId: string}>;

export async function readCredits(contextId: string, turn: Turn | null): Promise<CreditView> {
  const requestId = crypto.randomUUID();
  const reply = personalLoginEnabled
    ? {requestId, schemaVersion: 1, data: await invoke<CreditView>("personal_read_balance", {
        contextId: turn ? contextId : null, sessionId: turn?.sessionId ?? null, turnId: turn?.turnId ?? null,
      })}
    : await invoke<{requestId: string; schemaVersion: number; data: CreditView}>(
    "chat_read_credits_v1", {request: {contextId, requestId, schemaVersion: 1, payload: turn}},
  );
  const value = reply?.data;
  if (reply?.requestId !== requestId || reply.schemaVersion !== 1 || !value ||
      !Number.isSafeInteger(value.balance_hundredths) || !Number.isSafeInteger(value.revision) || value.revision < 1 ||
      !["unmetered", "pending", "settled"].includes(value.state) ||
      (value.state === "settled" ? !Number.isSafeInteger(value.points_hundredths) || value.points_hundredths! < 0 : value.points_hundredths !== null)) {
    throw new Error("积分暂不可用");
  }
  return value;
}

export function formatCredits(hundredths: number): string {
  const absolute = Math.abs(hundredths);
  return (hundredths < 0 ? "−" : "") + Math.floor(absolute / 100).toLocaleString("zh-CN") +
    "." + String(absolute % 100).padStart(2, "0");
}
