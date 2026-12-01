<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref, watch } from "vue";
import { NButton, NButtonGroup, NModal } from "naive-ui";
import { readPostings, readPricingLines, type CreditBook, type Posting, type PricingLine } from "../../api/personal-credit-history";
import { formatCredits } from "../../api/turn-credits";

const show = defineModel<boolean>("show", { required: true });
const props = defineProps<{ observeFirst?: boolean }>();
const emit = defineEmits<{ closed: []; visible: [posting: Posting] }>();
const entryList = ref<HTMLElement | null>(null);
const book = ref<CreditBook>("account");
const entries = ref<Posting[]>([]);
const selected = ref<Posting | null>(null);
const lines = ref<PricingLine[]>([]);
const more = ref<string>();
const moreLines = ref<string>();
const coverage = ref("");
const busy = ref(false);
const error = ref("");
let generation = 0;
async function observeVisible() {
  if (!props.observeFirst || !show.value || selected.value || !entries.value.length) return;
  await nextTick();
  const row = entryList.value?.querySelector<HTMLElement>(".posting");
  if (row?.isConnected && row.getBoundingClientRect().width > 0 && row.dataset.postingId === entries.value[0]?.posting_id) {
    emit("visible", entries.value[0]!);
  }
}
const labels: Record<Posting["kind"], string> = {
  initial_grant: "期初入账", signup_award: "首次开户奖励", turn_charge: "任务费用",
  adjustment: "费用调整", migration_transfer: "Demo 净余额转入", other: "积分变动",
};
function label(item: Posting) { return Object.prototype.hasOwnProperty.call(labels, item.kind) ? labels[item.kind] : labels.other; }
function signed(amount: number) { return (amount > 0 ? "+" : "") + formatCredits(amount); }

async function load() {
  if (busy.value || !show.value) return;
  const epoch = generation;
  busy.value = true;
  error.value = "";
  try {
    if (selected.value) {
      const page = await readPricingLines(selected.value.posting_id, moreLines.value);
      if (epoch !== generation) return;
      lines.value.push(...page.items);
      coverage.value = page.coverage;
      moreLines.value = page.next_cursor;
    } else {
      const page = await readPostings(book.value, more.value);
      if (epoch !== generation) return;
      entries.value.push(...page.items);
      more.value = page.next_cursor;
      void observeVisible();
    }
  } catch (e) {
    if (epoch === generation) {
      const code = typeof e === "object" && e && "code" in e ? e.code : "";
      error.value = code === "native_auth_session_expired" ? "登录已过期，请重新登录。" :
        code === "native_auth_tenant_invalid" ? "当前账号无权查看这份明细。" : "积分明细暂时无法读取。";
    }
  } finally {
    if (epoch === generation) busy.value = false;
  }
}
function resetRequest() { generation++; busy.value = false; error.value = ""; }
function selectBook(value: CreditBook) {
  resetRequest(); book.value = value; entries.value = []; selected.value = null; more.value = undefined;
  void load();
}
function selectEntry(item: Posting) {
  resetRequest(); selected.value = item; lines.value = []; coverage.value = ""; moreLines.value = undefined;
  void load();
}
function back() { resetRequest(); selected.value = null; lines.value = []; }
watch(show, active => {
  if (active) selectBook("account");
  else { back(); entries.value = []; more.value = undefined; }
}, { immediate: true });
onBeforeUnmount(resetRequest);
</script>
<template>
  <NModal v-model:show="show" preset="card" title="积分明细" class="credit-history-dialog" :closable="true" @after-enter="observeVisible" @after-leave="emit('closed')">
    <div class="history-content">
      <template v-if="!selected">
        <NButtonGroup aria-label="选择账本">
          <NButton :aria-pressed="book === 'account'" :type="book === 'account' ? 'primary' : 'default'" @click="selectBook('account')">个人账本</NButton>
          <NButton :aria-pressed="book === 'imported'" :type="book === 'imported' ? 'primary' : 'default'" @click="selectBook('imported')">迁入前流水</NButton>
        </NButtonGroup>
        <p v-if="book === 'imported'">原账流水用于对账，可用余额以个人账本为准。</p>
        <ul v-if="entries.length" ref="entryList">
          <li v-for="item in entries" :key="item.posting_id"><button type="button" class="posting" :data-posting-id="item.posting_id" @click="selectEntry(item)">
            <span>{{ label(item) }}<small>流水 {{ item.revision }}</small></span><strong>{{ signed(item.delta_hundredths) }}</strong>
          </button></li>
        </ul>
        <p v-else-if="!busy && !error" role="status">{{ book === 'imported' ? '暂无迁入前流水。' : '暂无积分流水。' }}</p>
      </template>
      <template v-else>
        <NButton size="small" @click="back">返回流水</NButton>
        <h3>{{ label(selected) }} · {{ signed(selected.delta_hundredths) }}</h3>
        <p v-if="coverage === 'partial'">原始记录仅能核对部分计价依据。</p>
        <p v-if="coverage === 'unrecorded'">原始账本未记录可对应到这笔流水的计价明细。</p>
        <p v-if="coverage === 'complete' && !lines.length">该笔流水没有用量计价项。</p>
        <ul v-if="lines.length">
          <li v-for="(line, i) in lines" :key="i" class="price">
            <strong>{{ line.meter }}</strong>
            <span>用量 {{ line.quantity.toLocaleString('zh-CN') }} · 单价 {{ line.unit_nano_cny / 1e9 }} 元</span>
            <small>{{ line.tariff }} · {{ line.basis }}</small>
          </li>
        </ul>
      </template>
      <p v-if="busy" role="status">正在读取…</p>
      <p v-if="error" role="alert">{{ error }} <NButton size="small" @click="load">重试</NButton></p>
      <NButton v-if="!busy && !error && (selected ? moreLines : more)" @click="load">加载更多</NButton>
    </div>
  </NModal>
</template>
<style scoped>
:global(.credit-history-dialog) { width: min(32rem, calc(100vw - var(--yj-space-8))); max-height: 80vh; overflow: auto; }
.history-content { display: grid; gap: var(--yj-space-3); justify-items: start; }
.history-content p,.history-content h3,.history-content ul { margin: 0; }
.history-content p,.history-content small { color: var(--yj-color-text-secondary); }
.history-content ul { width: 100%; list-style: none; padding: 0; }
.history-content li + li { border-top: var(--yj-border-width) solid var(--yj-color-settings-divider); }
.posting { display: flex; width: 100%; align-items: center; justify-content: space-between; padding: var(--yj-space-3); border: 0; background: transparent; color: inherit; text-align: left; font: inherit; cursor: pointer; }
.posting:hover,.posting:focus-visible { background: var(--yj-color-control-hover); }
.posting small,.price span,.price small { display: block; }
.price { padding: var(--yj-space-3); overflow-wrap: anywhere; }
</style>
