<script setup lang="ts">
import { nextTick, ref, shallowRef, watch } from "vue";
import { NButton, NModal } from "naive-ui";
import { readPostings, type Posting } from "../../api/personal-credit-history";
import { formatCredits } from "../../api/turn-credits";

// The migration rehearsal records a receipt only for a transfer actually rendered on screen.
const show = defineModel<boolean>("show", { required: true });
const emit = defineEmits<{ visible: [posting: Posting]; closed: [] }>();
const transfer = shallowRef<Posting>();
const row = ref<HTMLElement>();
const error = ref("");
const retry = ref(0);

async function observeVisible() {
  await nextTick();
  const item = transfer.value;
  if (show.value && item && row.value?.isConnected && row.value.getBoundingClientRect().width > 0 &&
      row.value.dataset.postingId === item.posting_id) emit("visible", item);
}

watch([show, retry], async ([open], _, onCleanup) => {
  let current = true;
  onCleanup(() => { current = false; });
  transfer.value = undefined;
  error.value = "";
  if (!open) return;
  try {
    const { items } = await readPostings("account");
    if (!current) return;
    if (items[0]?.kind !== "migration_transfer") {
      error.value = "未找到本次迁入的到账记录。";
      return;
    }
    transfer.value = items[0];
    void observeVisible();
  } catch {
    if (current) error.value = "迁入到账记录暂时无法读取。";
  }
}, { immediate: true });
</script>

<template>
  <NModal v-model:show="show" preset="card" title="迁入到账记录" class="credit-migration-receipt"
    @after-enter="observeVisible" @after-leave="emit('closed')">
    <p v-if="transfer" ref="row" :data-posting-id="transfer.posting_id">
      Demo 净余额转入 <strong>{{ transfer.delta_hundredths > 0 ? "+" : "" }}{{ formatCredits(transfer.delta_hundredths) }}</strong>
    </p>
    <p v-else-if="error" role="alert">{{ error }} <NButton size="small" @click="retry++">重试</NButton></p>
    <p v-else role="status">正在读取…</p>
  </NModal>
</template>

<style scoped>
:global(.credit-migration-receipt) { width: min(32rem, calc(100vw - var(--yj-space-8))); }
</style>
