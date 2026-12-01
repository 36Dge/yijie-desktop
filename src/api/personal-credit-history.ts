import { invoke } from "@tauri-apps/api/core";
import { workspaceMemoryScope } from "../authorization/personal-workspace";
import type { components } from "./generated/personal-accounts.gen";

export type CreditBook = components["parameters"]["LedgerBook"];
export type Posting = components["schemas"]["PersonalCreditPosting"];
export type PricingLine = components["schemas"]["PersonalPricingLine"];
type PostingPage = components["schemas"]["CreditPostingPage"];
type LinePage = components["schemas"]["CreditPostingLinePage"];

const idPattern = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/;
const validCursor = (v: unknown) => v === undefined || (typeof v === "string" && /^[\w-]{1,512}$/.test(v));
const bounded = (v: unknown, max: number) => typeof v === "string" && v.length > 0 && v.length <= max;

async function readPage<T>(book: CreditBook | null, postingId: string | null, cursor?: string): Promise<T> {
  const owner = workspaceMemoryScope();
  if (!owner) throw Error("personal_workspace_locked");
  const response = await invoke<T>("personal_read_credit_history", { book, postingId, cursor: cursor ?? null });
  if (owner !== workspaceMemoryScope()) throw Error("personal_workspace_changed");
  return response;
}

export async function readPostings(book: CreditBook, cursor?: string): Promise<PostingPage> {
  const page = await readPage<PostingPage>(book, null, cursor);
  if (!page || !validCursor(page.next_cursor) || !Array.isArray(page.items) || page.items.length > 20 ||
      !page.items.every(p => p && typeof p.posting_id === "string" && idPattern.test(p.posting_id) &&
        Number.isSafeInteger(p.revision) && p.revision > 0 && Number.isSafeInteger(p.delta_hundredths) && bounded(p.kind, 64))) {
    throw Error("invalid_credit_history");
  }
  return page;
}

export async function readPricingLines(postingId: string, cursor?: string): Promise<LinePage> {
  const page = await readPage<LinePage>(null, postingId, cursor);
  if (!page || !validCursor(page.next_cursor) || !["complete", "partial", "unrecorded"].includes(page.coverage) ||
      !Array.isArray(page.items) || page.items.length > 20 || !page.items.every(l => l &&
        bounded(l.tariff, 24) && bounded(l.meter, 96) && bounded(l.basis, 64) &&
        Number.isSafeInteger(l.quantity) && l.quantity >= 0 && Number.isSafeInteger(l.unit_nano_cny) && l.unit_nano_cny >= 0)) {
    throw Error("invalid_credit_pricing");
  }
  return page;
}
