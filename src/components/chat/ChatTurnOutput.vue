<script setup lang="ts">
import { computed, useTemplateRef } from "vue";
import type { ConversationTurnOutput } from "../../domain/conversation-turn-output";
import type { ConversationTimelineTurnViewModel } from "../../domain/conversation-timeline";
import ChatActivityRow from "./ChatActivityRow.vue";

const props = defineProps<{ output: ConversationTurnOutput; turn: ConversationTimelineTurnViewModel; completedAnswerId?: string; canShowArtifacts: boolean }>();
const slots = defineSlots<InstanceType<typeof ChatActivityRow>["$slots"]>();
const answerRow = useTemplateRef<InstanceType<typeof ChatActivityRow>>("answerRow");
const artifactsVisible = computed(() => props.output.artifacts.length > 0 && props.canShowArtifacts &&
  (!props.output.answer || answerRow.value?.answerRevealPending === false));
</script>

<template>
  <section class="chat-turn-output" :aria-label="artifactsVisible ? (output.answer ? '模型回答与生成内容' : '生成内容') : undefined">
    <div class="chat-turn-output__body">
      <ChatActivityRow v-if="output.answer" :key="output.answer.identity" ref="answerRow" :item="output.answer.item" :turn="turn" :answer-candidate="output.answer.answerCandidate" :completed-answer-id="completedAnswerId">
        <template v-if="slots['structured-answer']" #structured-answer="scope"><slot name="structured-answer" v-bind="scope" /></template>
        <template v-if="slots['artifact-reference']" #artifact-reference="scope"><slot name="artifact-reference" v-bind="scope" /></template>
        <template v-if="slots['attachment-reference']" #attachment-reference="scope"><slot name="attachment-reference" v-bind="scope" /></template>
        <template v-if="slots['code-actions']" #code-actions="scope"><slot name="code-actions" v-bind="scope" /></template>
        <template v-if="!output.artifacts.length && slots['item-actions']" #item-actions="scope"><slot name="item-actions" v-bind="scope" /></template>
      </ChatActivityRow>
      <div v-if="artifactsVisible" class="chat-turn-output__artifacts">
        <ChatActivityRow v-for="node in output.artifacts" :key="node.identity" :item="node.item" :turn="turn">
          <template v-if="slots['artifact-reference']" #artifact-reference="scope"><slot name="artifact-reference" v-bind="scope" /></template>
          <template v-if="slots['attachment-reference']" #attachment-reference="scope"><slot name="attachment-reference" v-bind="scope" /></template>
          <template v-if="slots['item-actions']" #item-actions="scope"><slot name="item-actions" v-bind="scope" /></template>
          <template v-if="slots['code-actions']" #code-actions="scope"><slot name="code-actions" v-bind="scope" /></template>
        </ChatActivityRow>
      </div>
    </div>
    <div v-if="artifactsVisible && output.answer && slots['item-actions'] && answerRow?.actionsVisible"
      class="chat-turn-output__actions" role="group" aria-label="模型回答操作">
      <slot name="item-actions" :item="output.answer.item" />
    </div>
  </section>
</template>

<style scoped>
.chat-turn-output, .chat-turn-output__body, .chat-turn-output__artifacts { min-width: 0; }
.chat-turn-output__body, .chat-turn-output__artifacts {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: var(--yj-space-3);
}
.chat-turn-output__actions {
  display: flex;
  align-items: center;
  gap: var(--yj-space-1);
  margin-block-start: var(--yj-space-3);
}
.chat-turn-output__actions :deep(:focus-visible) {
  outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring);
  outline-offset: var(--yj-space-1);
}
</style>
