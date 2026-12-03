<script setup lang="ts">
import { ref, shallowRef, useId, watch } from "vue";
import { NButton, NModal } from "naive-ui";
import { readCreditOverview, readCreditUsage, type CreditOverview, type UsagePage } from "../../api/personal-credit-history";
import { formatCredits } from "../../api/turn-credits";
import { answerModelBadge } from "../../domain/chat-answer-actions";
import { formatUsageTime, usageDateRange, type UsageDateRange } from "../../domain/credit-usage";
import YjCreditDateFilter from "./YjCreditDateFilter.vue";
import YjCreditOverview from "./YjCreditOverview.vue";
import YjCreditPagination from "./YjCreditPagination.vue";
import YjIcon from "./YjIcon.vue";
import YjTabs from "./YjTabs.vue";

const show = defineModel<boolean>("show", { required: true });
const emit = defineEmits<{ closed: [] }>();
const tabs = [{ key: "overview", label: "积分概览" }, { key: "usage", label: "消耗明细" }];
const panelId = useId();
const tab = ref("overview");
const range = ref<UsageDateRange | null>(usageDateRange(7));
const rows = shallowRef<UsagePage["items"]>([]);
const overview = shallowRef<CreditOverview | null>(null);
const total = ref<number | null>(null);
let revision: number | undefined;
const page = ref(1);
const pageSize = ref(10);
const scroller = ref<HTMLElement>();
const busy = ref(false);
const retry = ref(0);
const error = ref("");

function readError(cause: unknown, subject: string) {
  const code = cause && typeof cause === "object" && "code" in cause ? cause.code : null;
  if (code === "native_auth_session_expired") return "登录已过期，请重新登录。";
  if (code === "native_auth_tenant_invalid") return `当前账号无权查看${subject}。`;
  return `${subject}暂时无法读取。`;
}

function modelLabel(model?: string) {
  if (!model) return "—";
  const badge = answerModelBadge(model);
  return badge.icon === "assistant" ? model : badge.label;
}

watch(show, open => {
  if (open) {
    tab.value = "overview";
    range.value = usageDateRange(7);
    pageSize.value = 10;
  }
}, { immediate: true });

watch([show, tab, range, pageSize], () => {
  revision = undefined;
  total.value = null;
  page.value = 1;
});

watch([show, tab, range, page, pageSize, retry], async ([open, section, dates, currentPage, size], _, onCleanup) => {
  rows.value = [];
  overview.value = null;
  error.value = "";
  busy.value = false;
  if (!open) return;
  let current = true;
  onCleanup(() => { current = false; });
  busy.value = true;
  try {
    if (section === "overview") {
      const result = await readCreditOverview();
      if (current) overview.value = result;
      return;
    }
    const result = await readCreditUsage(dates, currentPage, size, revision);
    if (current) {
      rows.value = result.items;
      total.value = result.total;
      revision = result.revision;
    }
  } catch (cause) {
    if (current) error.value = readError(cause, section === "overview" ? "积分概览" : "消耗明细");
  } finally {
    if (current) busy.value = false;
  }
}, { immediate: true });

watch([page, pageSize, range], () => {
  if (scroller.value) scroller.value.scrollTop = 0;
}, { flush: "post" });
</script>

<template>
  <NModal v-model:show="show" transform-origin="center" @after-leave="emit('closed')">
    <!-- The modal focus trap locates its content by the root div. -->
    <div class="credit-history-dialog" role="dialog" aria-modal="true" :aria-labelledby="panelId + '-title'" tabindex="-1">
      <header class="history-heading">
        <div class="history-heading__mark"><YjIcon name="creditBalance" size="md" /></div>
        <h2 :id="panelId + '-title'">积分明细</h2>
        <button type="button" class="history-close" aria-label="关闭积分明细" @click="show = false">
          <YjIcon name="dismiss" size="sm" />
        </button>
      </header>
      <div class="history-toolbar">
        <YjTabs v-model="tab" :items="tabs" variant="segment" aria-label="积分视图" :panel-id="panelId" />
        <YjCreditDateFilter v-if="tab === 'usage'" v-model="range" />
      </div>
      <div :id="panelId" class="history-panel" role="tabpanel" :aria-labelledby="panelId + '-tab-' + tab">
        <YjCreditOverview v-if="tab === 'overview'" :overview="overview" :busy="busy" :error="error" @retry="retry++" />
        <template v-else>
          <div ref="scroller" class="history-scroll" :aria-busy="busy">
            <table aria-label="积分消耗明细">
              <colgroup><col class="time-col" /><col class="amount-col" /><col class="model-col" /><col /></colgroup>
              <thead>
                <tr><th scope="col">时间</th><th scope="col" class="amount">积分消耗</th><th scope="col">模型</th><th scope="col">请求</th></tr>
              </thead>
              <tbody>
                <tr v-for="row in rows" :key="row.posting_id">
                  <td class="time"><time v-if="row.occurred_at" :datetime="row.occurred_at">{{ formatUsageTime(row.occurred_at) }}</time><span v-else>时间未记录</span></td>
                  <td class="amount">{{ formatCredits(row.points_hundredths) }}</td>
                  <td>{{ modelLabel(row.model) }}</td>
                  <td>{{ row.task_title || '任务标题未记录' }}</td>
                </tr>
              </tbody>
            </table>
            <div v-if="busy" class="history-placeholder" role="status">正在读取消耗明细…</div>
            <div v-else-if="error" class="history-placeholder" role="alert">
              <p>{{ error }}</p><NButton size="small" @click="retry++">重试</NButton>
            </div>
            <div v-else-if="!rows.length" class="history-placeholder" role="status">所选日期内暂无积分消耗</div>
          </div>
          <YjCreditPagination v-if="total !== null && !error" v-model:page="page" v-model:page-size="pageSize" :total="total" />
        </template>
      </div>
    </div>
  </NModal>
</template>

<style scoped>
.credit-history-dialog {
  display: flex;
  flex-direction: column;
  width: min(58rem, calc(var(--yj-ui-viewport-width, 100vw) - var(--yj-space-8)));
  height: min(40rem, calc(var(--yj-ui-viewport-height, 100vh) - var(--yj-space-8)));
  box-sizing: border-box;
  padding: var(--yj-space-6) var(--yj-space-8);
  border: var(--yj-border-width) solid var(--yj-color-border-subtle);
  border-radius: var(--yj-radius-xl);
  background: var(--yj-color-bg-elevated);
  color: var(--yj-color-text-primary);
  box-shadow: var(--yj-shadow-modal);
  font-size: var(--yj-font-size-body);
}
.history-heading, .history-toolbar { display: flex; align-items: center; }
.history-heading { gap: var(--yj-space-3); }
.history-heading__mark {
  display: grid;
  place-items: center;
  width: var(--yj-control-height-md);
  height: var(--yj-control-height-md);
  border-radius: var(--yj-radius-lg);
  background: var(--yj-color-brand-primary);
  color: var(--yj-color-on-brand);
}
.history-heading h2 { margin: 0; font-size: var(--yj-font-size-section-title); font-weight: var(--yj-font-weight-semibold); }
.history-close {
  display: inline-grid;
  place-items: center;
  border: 0;
  padding: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  cursor: pointer;
  margin-inline-start: auto;
  width: var(--yj-control-height-sm);
  height: var(--yj-control-height-sm);
  border-radius: var(--yj-radius-md);
}
.history-close:hover { background: var(--yj-color-control-hover); }
.history-heading__mark :deep(.yj-icon) { color: inherit; }
.history-close:focus-visible {
  outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring);
  outline-offset: var(--yj-border-width);
}
.history-toolbar { flex-wrap: wrap; justify-content: space-between; gap: var(--yj-space-3); padding-block: var(--yj-space-6); }
.history-panel, .history-scroll { min-height: 0; }
.history-panel { display: flex; flex: 1; flex-direction: column; }
.history-scroll { flex: 1; overflow: auto; }
table { width: 100%; min-width: 34rem; table-layout: fixed; border-spacing: 0; text-align: start; }
.time-col { width: 25%; }
.amount-col { width: 15%; }
.model-col { width: 22%; }
th, td {
  padding: var(--yj-space-4) var(--yj-space-3);
  border-bottom: var(--yj-border-width) solid var(--yj-color-border-subtle);
  overflow-wrap: anywhere;
  vertical-align: middle;
}
th {
  position: sticky;
  top: 0;
  padding-block: var(--yj-space-3);
  background: var(--yj-color-bg-nav);
  color: var(--yj-color-text-secondary);
  font-size: var(--yj-font-size-settings-status);
  font-weight: var(--yj-font-weight-medium);
  text-align: start;
}
th:first-child { border-start-start-radius: var(--yj-radius-md); }
th:last-child { border-start-end-radius: var(--yj-radius-md); }
.amount { padding-inline-end: var(--yj-space-6); text-align: end; font-variant-numeric: tabular-nums; }
td.amount { font-weight: var(--yj-font-weight-semibold); }
.time { font-variant-numeric: tabular-nums; }
.history-placeholder {
  display: grid;
  flex: 1;
  min-height: min(12rem, 24vh);
  place-content: center;
  justify-items: center;
  gap: var(--yj-space-3);
  color: var(--yj-color-text-secondary);
  text-align: center;
}
.history-placeholder p { margin: 0; }
</style>
