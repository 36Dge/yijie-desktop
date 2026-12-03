import { afterEach, expect, it, vi } from "vitest";
import { bindPersonalWorkspace, clearPersonalWorkspace } from "../authorization/personal-workspace";
import { usageDateRange } from "../domain/credit-usage";
import { claimCredits, readCreditOverview, readCreditUsage, type UsagePage } from "./personal-credit-history";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../authorization/personal-profile", () => ({ personalLoginEnabled: true }));
const item = { posting_id: "00000000-0000-4000-8000-000000000001", points_hundredths: 20 };
const allowance = { threshold_hundredths: 1000, amount_hundredths: 5000, claimed_count: 0, lifetime_limit: 4 };
const accountPrefix = "yijie.account.sample-user.sample-tenant.";
afterEach(() => { clearPersonalWorkspace(); vi.resetAllMocks(); });

it("reads the balance and lifetime debit statistics from one account snapshot", async () => {
  bindPersonalWorkspace("sample-user", "sample-tenant");
  const at = "2026-12-02T01:00:00Z";
  invoke.mockResolvedValueOnce({ balance_hundredths: -25, revision: 9, debit_count: 1, claim_allowance: allowance,
    latest_dated_debit: { points_hundredths: 20, occurred_at: at } });
  await expect(readCreditOverview()).resolves.toEqual({
    accountPrefix, allowance, balanceHundredths: -25, revision: 9, debitCount: 1, latestDatedDebit: { at, pointsHundredths: 20 },
  });
  expect(invoke.mock.calls).toEqual([["personal_read_credit_overview"]]);
});

it("counts undated legacy debits without assigning a time to the last charge", async () => {
  bindPersonalWorkspace("sample-user", "sample-tenant");
  invoke.mockResolvedValueOnce({ balance_hundredths: 0, revision: 4, debit_count: 1, claim_allowance: allowance });
  await expect(readCreditOverview()).resolves.toEqual({ accountPrefix, allowance, balanceHundredths: 0, revision: 4, debitCount: 1, latestDatedDebit: null });
});

it("confirms the same user and revision and requires a matching posted grant receipt", async () => {
  bindPersonalWorkspace("sample-user", "sample-tenant");
  invoke.mockResolvedValueOnce({ balance_hundredths: 999, revision: 8, debit_count: 1, claim_allowance: allowance });
  const overview = await readCreditOverview();
  const key = crypto.randomUUID();
  const receipt = { operation_id: key, revision: 9, amount_hundredths: 5000, balance_hundredths: 5999, claim_number: 1 };
  invoke.mockResolvedValueOnce(receipt);
  await expect(claimCredits(overview, key)).resolves.toEqual(receipt);
  expect(invoke).toHaveBeenLastCalledWith("personal_claim_credits", {
    workspace: { user_id: "sample-user", tenant_id: "sample-tenant" }, expectedRevision: 8, operationId: key,
  });
  invoke.mockResolvedValueOnce({ ...receipt, claim_number: 2 });
  await expect(claimCredits(overview, key)).rejects.toThrow("invalid_credit_claim_receipt");
  clearPersonalWorkspace();
  bindPersonalWorkspace("second-user", "second-tenant");
  await expect(claimCredits(overview, key)).rejects.toThrow("personal_workspace_changed");
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("stops the overview read if the workspace closes before the balance arrives", async () => {
  bindPersonalWorkspace("sample-user", "sample-tenant");
  let complete!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise(resolve => { complete = resolve; }));
  const pending = readCreditOverview();
  clearPersonalWorkspace();
  complete({ balance_hundredths: 3000, revision: 1, debit_count: 0 });
  await expect(pending).rejects.toThrow("personal_workspace_changed");
  expect(invoke).toHaveBeenCalledOnce();
});

it("requests whole local days and can retrieve undated debits with the date filter cleared", async () => {
  bindPersonalWorkspace("sample-user", "sample-tenant");
  const dates = usageDateRange(7, new Date(2026, 0, 3, 16));
  invoke.mockResolvedValue({ items: [item], total: 1, revision: 2 });
  await readCreditUsage(dates, 1, 10);
  expect(invoke).toHaveBeenCalledWith("personal_read_credit_history", { usage: {
    page: 1, page_size: 10, revision: undefined,
    from: new Date(2025, 11, 27).toISOString(), until: new Date(2026, 0, 4).toISOString(),
  } });
  expect((await readCreditUsage(null, 1, 50, 2)).items).toEqual([item]);
  expect(invoke.mock.calls[1]![1].usage).toMatchObject({ revision: 2, from: undefined, until: undefined });
});

it("rejects a different snapshot and discards a response after the workspace closes", async () => {
  bindPersonalWorkspace("sample-user", "sample-tenant");
  invoke.mockResolvedValueOnce({ items: [item], total: 1, revision: 3 });
  await expect(readCreditUsage(null, 1, 10, 2)).rejects.toThrow("invalid_credit_usage");
  let complete!: (page: UsagePage) => void;
  invoke.mockImplementationOnce(() => new Promise(resolve => { complete = resolve; }));
  const pending = readCreditUsage(null, 1, 10);
  clearPersonalWorkspace();
  complete({ items: [item], total: 1, revision: 4 });
  await expect(pending).rejects.toThrow("personal_workspace_changed");
});
