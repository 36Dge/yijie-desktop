import { invoke } from "@tauri-apps/api/core";
import { workspaceMemoryScope } from "../authorization/personal-workspace";
import type { components } from "./generated/personal-accounts.gen";
import { usageTimeBounds, type UsageDateRange } from "../domain/credit-usage";

export type CreditBook = components["parameters"]["LedgerBook"];
export type Posting = components["schemas"]["PersonalCreditPosting"];
export type PricingLine = components["schemas"]["PersonalPricingLine"];
type PostingPage = components["schemas"]["CreditPostingPage"];
type LinePage = components["schemas"]["CreditPostingLinePage"];
export type UsagePage = components["schemas"]["CreditUsagePage"];
type ClaimReceipt = components["schemas"]["PersonalCreditClaim"];

export interface CreditOverview {
  accountPrefix: string;
  balanceHundredths: number;
  revision: number;
  debitCount: number;
  latestDatedDebit: { at: string; pointsHundredths: number } | null;
  allowance: components["schemas"]["CreditClaimAllowance"];
}

const idPattern = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/;
const validCursor = (v: unknown) => v === undefined || (typeof v === "string" && /^[\w-]{1,512}$/.test(v));
const bounded = (v: unknown, max: number) => typeof v === "string" && v.length > 0 && v.length <= max;

async function readPage<T>(args: Record<string, unknown>): Promise<T> {
  const owner = workspaceMemoryScope();
  if (!owner) throw Error("personal_workspace_locked");
  const response = await invoke<T>("personal_read_credit_history", args);
  if (owner !== workspaceMemoryScope()) throw Error("personal_workspace_changed");
  return response;
}

export async function readPostings(book: CreditBook, cursor?: string): Promise<PostingPage> {
  const page = await readPage<PostingPage>({ book, postingId: null, cursor: cursor ?? null });
  if (!page || !validCursor(page.next_cursor) || !Array.isArray(page.items) || page.items.length > 20 ||
      !page.items.every(p => p && typeof p.posting_id === "string" && idPattern.test(p.posting_id) &&
        Number.isSafeInteger(p.revision) && p.revision > 0 && Number.isSafeInteger(p.delta_hundredths) && bounded(p.kind, 64))) {
    throw Error("invalid_credit_history");
  }
  return page;
}

export async function readPricingLines(postingId: string, cursor?: string): Promise<LinePage> {
  const page = await readPage<LinePage>({ book: null, postingId, cursor: cursor ?? null });
  if (!page || !validCursor(page.next_cursor) || !["complete", "partial", "unrecorded"].includes(page.coverage) ||
      !Array.isArray(page.items) || page.items.length > 20 || !page.items.every(l => l &&
        bounded(l.tariff, 24) && bounded(l.meter, 96) && bounded(l.basis, 64) &&
        Number.isSafeInteger(l.quantity) && l.quantity >= 0 && Number.isSafeInteger(l.unit_nano_cny) && l.unit_nano_cny >= 0)) {
    throw Error("invalid_credit_pricing");
  }
  return page;
}

export async function readCreditUsage(range: UsageDateRange | null, page: number, pageSize: number, revision?: number): Promise<UsagePage> {
  const bounds = range && usageTimeBounds(range);
  const result = await readPage<UsagePage>({ usage: {
    page, page_size: pageSize, revision,
    from: bounds ? new Date(bounds.start).toISOString() : undefined,
    until: bounds ? new Date(bounds.until).toISOString() : undefined,
  } });
  if (!result || !Number.isSafeInteger(result.revision) || result.revision < 1 ||
      (revision !== undefined && result.revision !== revision) || !Number.isSafeInteger(result.total) || result.total < 0 ||
      !Array.isArray(result.items) || result.items.length !== Math.min(pageSize, Math.max(0, result.total - (page - 1) * pageSize)) ||
      !result.items.every(item => item && typeof item.posting_id === "string" && idPattern.test(item.posting_id) &&
        Number.isSafeInteger(item.points_hundredths) && item.points_hundredths > 0 &&
        (item.occurred_at === undefined || bounded(item.occurred_at, 64) && Number.isFinite(Date.parse(item.occurred_at))) &&
        (item.task_title === undefined || typeof item.task_title === "string" && item.task_title.length > 0 && [...item.task_title].length <= 255) &&
        (item.model === undefined || bounded(item.model, 128)))) {
    throw Error("invalid_credit_usage");
  }
  return result;
}

export async function readCreditOverview(): Promise<CreditOverview> {
  const owner = workspaceMemoryScope();
  if (!owner) throw Error("personal_workspace_locked");
  const result = await invoke<components["schemas"]["PersonalCreditOverview"]>("personal_read_credit_overview");
  if (owner !== workspaceMemoryScope()) throw Error("personal_workspace_changed");
  const latest = result?.latest_dated_debit;
  const allowance = result?.claim_allowance;
  if (!result || !Number.isSafeInteger(result.balance_hundredths) ||
      !Number.isSafeInteger(result.revision) || result.revision < 1 ||
      !Number.isSafeInteger(result.debit_count) || result.debit_count < 0 || !allowance ||
      !Number.isSafeInteger(allowance.threshold_hundredths) || allowance.threshold_hundredths <= 0 ||
      !Number.isSafeInteger(allowance.amount_hundredths) || allowance.amount_hundredths <= 0 ||
      !Number.isSafeInteger(allowance.lifetime_limit) || allowance.lifetime_limit < 1 || allowance.lifetime_limit > 4 ||
      !Number.isSafeInteger(allowance.claimed_count) || allowance.claimed_count < 0 || allowance.claimed_count > allowance.lifetime_limit ||
      (latest !== undefined && (!latest || result.debit_count === 0 || !Number.isSafeInteger(latest.points_hundredths) ||
        latest.points_hundredths <= 0 || !bounded(latest.occurred_at, 64) || !Number.isFinite(Date.parse(latest.occurred_at))))) {
    throw Error("invalid_credit_overview");
  }
  return {
    accountPrefix: owner.prefix,
    balanceHundredths: result.balance_hundredths,
    revision: result.revision,
    debitCount: result.debit_count,
    latestDatedDebit: latest ? { at: latest.occurred_at, pointsHundredths: latest.points_hundredths } : null,
    allowance,
  };
}

export async function claimCredits(overview: CreditOverview, operationId: string): Promise<ClaimReceipt> {
  const owner = workspaceMemoryScope();
  if (!owner || owner.prefix !== overview.accountPrefix) throw Error("personal_workspace_changed");
  const receipt = await invoke<ClaimReceipt>("personal_claim_credits", {
    workspace: { user_id: owner.userId, tenant_id: owner.tenantId },
    expectedRevision: overview.revision,
    operationId,
  });
  if (owner !== workspaceMemoryScope()) throw Error("personal_workspace_changed");
  if (!receipt || receipt.operation_id !== operationId || receipt.revision !== overview.revision + 1 ||
      receipt.claim_number !== overview.allowance.claimed_count + 1 || receipt.amount_hundredths !== overview.allowance.amount_hundredths ||
      receipt.balance_hundredths !== overview.balanceHundredths + receipt.amount_hundredths) {
    throw Error("invalid_credit_claim_receipt");
  }
  return receipt;
}
