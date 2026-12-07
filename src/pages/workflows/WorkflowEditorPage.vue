<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import { NModal } from "naive-ui";
import { onBeforeRouteLeave, RouterLink, useRouter } from "vue-router";
import { previewEditorOrigin, takeWorkflowPreview } from "./workflow-preview";
import WorkflowOpeningPlaceholder from "../../components/workflows/WorkflowOpeningPlaceholder.vue";
import YjPage from "../../components/yijie/YjPage.vue";
import YjEmpty from "../../components/yijie/YjEmpty.vue";
import "../../components/workflows/workflow-showcase.css";

const props = defineProps<{ workflowId: string }>();
const router = useRouter();
const frame = ref<HTMLIFrameElement>();
const draft = ref<ReturnType<typeof takeWorkflowPreview>>();
const attempt = ref(0);
const state = ref<"opening" | "ready" | "failed">("opening");
const editorUrl = previewEditorOrigin + "/editor/#showcase";
let port: MessagePort | undefined;
let timer: ReturnType<typeof setTimeout> | undefined;

function disconnect() {
  clearTimeout(timer);
  port?.close();
  port = undefined;
}
function open() {
  disconnect();
  state.value = "opening";
  attempt.value++;
  timer = setTimeout(() => { disconnect(); state.value = "failed"; }, 30000);
}
function back() { void router.replace({ name: "workflows" }); }
function attach() {
  const target = frame.value?.contentWindow;
  if (!target || !draft.value || state.value === "failed") return;
  port?.close();
  const channel = new MessageChannel();
  port = channel.port1;
  port.onmessage = event => {
    if (port !== channel.port1) return;
    if (event.data === "ready") {
      clearTimeout(timer);
      state.value = "ready";
    } else if (event.data === "close") back();
  };
  // The isolated editor receives only a name and description. This port has
  // no handler for data, persistence, execution, publishing or native IPC.
  target.postMessage({ ...draft.value }, previewEditorOrigin, [channel.port2]);
}
watch(() => props.workflowId, id => {
  disconnect();
  draft.value = takeWorkflowPreview(router, id);
  if (draft.value) open();
}, { immediate: true });
const confirmLeave = ref(false);
let pendingLeave: ((leave: boolean) => void) | undefined;
function decideLeave(leave: boolean) {
  confirmLeave.value = false;
  pendingLeave?.(leave);
  pendingLeave = undefined;
}
onBeforeRouteLeave(to => {
  if (!draft.value || state.value !== "ready" || to.name === "access-denied") return true;
  pendingLeave?.(false);
  confirmLeave.value = true;
  return new Promise<boolean>(resolve => { pendingLeave = resolve; });
});
onBeforeUnmount(() => { disconnect(); decideLeave(true); });
</script>

<template>
  <YjPage class="workflow-editor-page">
    <div v-if="!draft || state === 'failed'" class="workflow-editor-page__unavailable">
      <YjEmpty :title="draft ? '工作流画布未能打开' : '本次画布体验已结束'"
        :description="draft ? '请重试加载画布资源。' : '返回工作流页面可以重新创建临时画布。'" icon="workflow">
        <template #actions>
          <button v-if="draft" type="button" class="workflow-showcase-control yj-control" @click="open">重新打开</button>
          <RouterLink to="/workflows" class="workflow-showcase-control yj-control">返回工作流</RouterLink>
        </template>
      </YjEmpty>
    </div>
    <template v-else>
      <WorkflowOpeningPlaceholder v-if="state === 'opening'" @cancel="back" />
      <iframe ref="frame" :key="attempt" :src="editorUrl" title="工作流体验画布" sandbox="allow-scripts allow-same-origin"
        referrerpolicy="no-referrer" :inert="state !== 'ready'" :class="{ 'workflow-editor-page__opening': state !== 'ready' }" @load="attach" />
    </template>
    <NModal v-if="confirmLeave" show preset="dialog" title="离开临时画布？" aria-label="离开临时画布？" :show-icon="false" :closable="false"
      :mask-closable="false" @esc="decideLeave(false)">
      工作流目前仅供预览体验，暂不支持保存。离开画布后，本次编辑的内容将无法恢复。
      <template #action>
        <button type="button" class="workflow-showcase-control yj-control" @click="decideLeave(false)">继续编辑</button>
        <button type="button" class="workflow-showcase-control yj-control" @click="decideLeave(true)">离开</button>
      </template>
    </NModal>
  </YjPage>
</template>

<style scoped>
.workflow-editor-page { position: relative; height: 100%; min-height: 0; padding: 0; overflow: hidden; }
.workflow-editor-page iframe { display: block; position: absolute; inset: 0; width: 100%; height: 100%; border: 0; }
.workflow-editor-page__opening { visibility: hidden; }
.workflow-editor-page__unavailable { padding: var(--yj-space-6); }
</style>
