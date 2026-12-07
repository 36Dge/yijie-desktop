import { defineStore } from "pinia";
import { computed, shallowReactive, watch } from "vue";
import type { PlanCardPage, RecordRowPage } from "../api/generated/scheduled-task-ipc-v2.gen";
import type { ScheduleCreditRefusal } from "../api/personal-sends";
import { useChatStore } from "./chat.store";
import { usePermissionStore } from "./permission.store";

const recentQueryLimit = 8;

// Bound the number of search and filter results retained for each list.
function recentResults<T>() {
  const results = shallowReactive(new Map<string, T>());
  function remember(key: string, value: T) {
    results.delete(key);
    results.set(key, value);
    if (results.size > recentQueryLimit) results.delete(results.keys().next().value!);
  }
  return { results, remember };
}

export const useScheduledListsStore = defineStore("scheduled-lists", () => {
  const chat = useChatStore(), permissions = usePermissionStore();
  const authority = computed(() => {
    if (!chat.context || !permissions.isReady || !permissions.selectedTenantId ||
      permissions.authorizationRevision === null || !permissions.hasCapability("schedule.read")) return null;
    return JSON.stringify([chat.context.contextId, permissions.selectedTenantId, permissions.authorizationRevision]);
  });
  const plans = recentResults<PlanCardPage>(), records = recentResults<RecordRowPage>();
  // A failed supplementary read has its own warning. An absent key still needs its first read.
  const credits = recentResults<readonly ScheduleCreditRefusal[] | null>();
  function clear() {
    plans.results.clear();
    records.results.clear();
    credits.results.clear();
  }
  watch(authority, clear, { flush: "sync" });
  return {
    authority, clear, plans: plans.results, records: records.results, credits: credits.results,
    rememberPlans: plans.remember, rememberRecords: records.remember, rememberCredits: credits.remember,
  };
});
