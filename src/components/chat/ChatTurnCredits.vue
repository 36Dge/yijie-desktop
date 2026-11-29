<script setup lang="ts">
import { computed } from "vue";
import { useChatStore } from "../../stores/chat.store";
import { formatCredits } from "../../api/turn-credits";
import { useTurnCredits } from "../../composables/useTurnCredits";
const props = defineProps<{turnId: string}>();
const chat = useChatStore();
const target = computed(() => chat.context && chat.selectedSessionId && chat.hasAction("read_sessions")
  ? [chat.context.contextId, chat.selectedSessionId, props.turnId] as const : null);
const {view, failed} = useTurnCredits(() => target.value);
const amount = computed(() => view.value?.points_hundredths == null ? null : formatCredits(view.value.points_hundredths));
</script>
<template>
  <span v-if="target && failed" class="chat-turn-credits">积分暂不可用</span>
  <span v-else-if="view?.state === 'pending'" class="chat-turn-credits">积分待结算</span>
  <span v-else-if="amount !== null" class="chat-turn-credits" :aria-label="'本轮共消耗 '+amount+' 积分'">共消耗 <span aria-hidden="true">✧</span> {{ amount }}</span>
</template>
<style scoped>
.chat-turn-credits { white-space: nowrap; font-variant-numeric: tabular-nums; color: var(--yj-color-text-tertiary); }
</style>
