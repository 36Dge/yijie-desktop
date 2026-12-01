<script setup lang="ts">
import { personalLoginEnabled } from "../../authorization/personal-profile";
import { computed, h, nextTick, onActivated, onDeactivated, onMounted, ref, watch } from "vue";
import { useMessage } from "naive-ui";
import { onBeforeRouteLeave, useRoute, useRouter } from "vue-router";
import type { WorkflowSchemas } from "../../api/workflow-native-client";
import WorkflowCreateDialog from "../../components/workflows/WorkflowCreateDialog.vue";
import WorkflowCreateGuide from "../../components/workflows/WorkflowCreateGuide.vue";
import { useWorkflowCreateGuide } from "./use-workflow-create-guide";
import { useWorkflowWorkspace } from "./use-workflow-workspace";
import { useWorkflowDeletion } from "./use-workflow-deletion";
import WorkflowDeleteDialog from "../../components/workflows/WorkflowDeleteDialog.vue";
import { workflowCards } from "./workflow-cards";
import WorkflowCardRail from "../../components/workflows/WorkflowCardRail.vue";
import RecommendedWorkflowCard from "../../components/workflows/RecommendedWorkflowCard.vue";
import WorkflowSummaryCard from "../../components/workflows/WorkflowSummaryCard.vue";
import { workflowLocalUiEnabled } from "../../authorization/workflow-local-ui-config";
import YjIcon from "../../components/yijie/YjIcon.vue";
import YjPage from "../../components/yijie/YjPage.vue";
import YjPageHeader from "../../components/yijie/YjPageHeader.vue";
import YjSection from "../../components/yijie/YjSection.vue";
import { MY_WORKFLOW_FILTERS, MY_WORKFLOWS, RECOMMENDED_WORKFLOWS } from "../../domain/workflow-showcase";
import "../../components/workflows/workflow-showcase.css";

// The existing showcase filters remain local selection feedback.
const selectedFilter = ref("all");
const selectedView = ref("grid");
const selectedSort = ref("modified");
const viewAllSelected = ref(false);
const state = useWorkflowWorkspace();
const message = useMessage();
function showExampleNotice() {
  message.info(() => h("span", { class: "workflow-example-notice" }, "示例工作流，暂不支持操作"), { duration: 4000, closable: false });
}
const removedIds = ref(new Set<string>());
const deletion = useWorkflowDeletion(id => {
  removedIds.value = new Set([...removedIds.value, id]);
  state.workflows.value = state.workflows.value.filter(row => row.workflow_id !== id);
  void state.refresh();
});
let deleteReturnTarget: HTMLButtonElement | null = null;
function requestDelete(id: string, trigger: HTMLButtonElement | null) {
  const workflow = state.workflows.value.find(row => row.workflow_id === id);
  if (!workflow || !workflowLocalUiEnabled) return;
  deleteReturnTarget = trigger;
  deletion.select(workflow);
}
function cancelDelete() { deletion.cancel(); if (!deletion.blocked.value) void state.refresh(); }
async function restoreDeleteFocus() { await nextTick(); (deleteReturnTarget?.isConnected ? deleteReturnTarget : createTrigger.value)?.focus({ preventScroll: true }); }
function editWorkflow(id: string) { void router.push({ name: "workflow-editor", params: { workflowId: id } }); }
const { loading, error, nextCursor, creating, createUncertain, pendingCreate, createdWorkflowId } = state;
const router = useRouter();
const route = useRoute();
const showCreate = ref(false);
let createReturnTarget: HTMLButtonElement | null = null;
const { show: showCreateGuide, enter: enterCreateGuide, dismiss: dismissCreateGuide } = useWorkflowCreateGuide();
const createTrigger = ref<HTMLButtonElement | null>(null);
const createFocusReturned = ref(false);
watch(() => route.query.create, value => { if (value === "1") openCreate(); });
function closeCreateGuide(restoreFocus: boolean) {
  createFocusReturned.value = restoreFocus;
  dismissCreateGuide();
}
function openCreate() {
  dismissCreateGuide();
  // macOS mouse activation does not focus buttons; give the modal a real return target.
  createReturnTarget = createTrigger.value;
  createReturnTarget?.focus();
  state.error.value = null;
  state.createdWorkflowId.value = null;
  showCreate.value = true;
}
function restoreCreateFocus() {
  // The modal may finish its exit transition after the user has already tabbed on.
  if (!createFocusReturned.value) return;
  const target = createReturnTarget?.isConnected ? createReturnTarget : createTrigger.value;
  target?.focus({ preventScroll: true });
}
function cancelCreate() {
  if (creating.value || createUncertain.value) return;
  createFocusReturned.value = true;
  showCreate.value = false;
  if (route.query.create) void router.replace({ path: "/workflows" });
}
async function enterCreated() {
  const id = createdWorkflowId.value;
  if (!id) return;
  showCreate.value = false;
  try {
    await router.push({ name: "workflow-editor", params: { workflowId: id } });
  } finally {
    if (route.name === "workflows") showCreate.value = true;
  }
}
async function confirmCreate(input: WorkflowSchemas["CreateInput"]) {
  if (!workflowLocalUiEnabled) return;
  await state.create(input.name, input.description, false);
  await enterCreated();
}
async function queryCreate() { await state.queryPendingCreate(false); await enterCreated(); }
onBeforeRouteLeave(() => {
  if (deletion.blocked.value) return false;
  if (creating.value || createUncertain.value) { showCreate.value = true; return false; }
  return true;
});
const cards = computed(() => workflowCards(workflowLocalUiEnabled ? state.workflows.value.filter(row => !removedIds.value.has(row.workflow_id)) : [], MY_WORKFLOWS));
// Keep the list and rail position in this route instance; refresh in place on return.
let activated = false;
onActivated(() => {
  if (activated && workflowLocalUiEnabled) void state.refresh();
  activated = true;
});
onDeactivated(() => {
  dismissCreateGuide();
  showCreate.value = false;
  createFocusReturned.value = false;
});
onMounted(async () => {
  if (workflowLocalUiEnabled) void state.refresh();
  if (route.query.create === "1") { openCreate(); return; }
  await nextTick();
  if (!showCreate.value) enterCreateGuide();
});
const sortOptions = [
  { value: "modified", label: "最近修改" },
  { value: "created", label: "最近创建" },
  { value: "name", label: "名称排序" },
] as const;
</script>

<template>
  <YjPage>
    <div class="workflow-page">
      <YjPageHeader title="工作流">
        <template #description><template v-if="workflowLocalUiEnabled">集中管理和编排本地文本流程，点击创建工作流开始。</template><template v-else>集中查看常用自动化流程与推荐方案，点击创建工作流按钮开始。</template></template>
      </YjPageHeader>

      <YjSection title="我的工作流">
        <template #actions>
          <button ref="createTrigger" type="button" class="workflow-page__create-card workflow-showcase-control yj-control"
            :data-restored-focus="createFocusReturned || undefined" :aria-describedby="showCreateGuide ? 'workflow-guide-description' : undefined"
            @blur="createFocusReturned = false" @click="openCreate">
            <YjIcon name="plus" size="sm" />
            创建工作流
          </button>
        </template>
        <div class="workflow-page__toolbar">
          <ul class="workflow-page__filter-list" aria-label="我的工作流分类">
            <li v-for="filter in MY_WORKFLOW_FILTERS" :key="filter.id">
              <button type="button" class="workflow-page__filter workflow-showcase-control yj-control yj-control--pill"
                :aria-pressed="selectedFilter === filter.id" @click="selectedFilter = filter.id">
                <YjIcon v-if="filter.icon" :name="filter.icon" size="sm" />
                {{ filter.label }}
              </button>
            </li>
          </ul>
          <div class="workflow-page__display-options" role="group" aria-label="排序和视图">
            <span class="workflow-page__sort-wrapper">
              <select v-model="selectedSort" class="workflow-page__sort workflow-showcase-control yj-control yj-input-control" aria-label="工作流排序">
                <option v-for="option in sortOptions" :key="option.value" :value="option.value">{{ option.label }}</option>
              </select>
              <YjIcon name="chevronDown" size="sm" tone="muted" />
            </span>
            <button type="button" class="workflow-page__view workflow-showcase-control yj-control yj-control--icon"
              aria-label="网格视图" :aria-pressed="selectedView === 'grid'" @click="selectedView = 'grid'">
              <YjIcon name="gridView" size="sm" />
            </button>
            <button type="button" class="workflow-page__view workflow-showcase-control yj-control yj-control--icon"
              aria-label="列表视图" :aria-pressed="selectedView === 'list'" @click="selectedView = 'list'">
              <YjIcon name="listView" size="sm" tone="muted" />
            </button>
          </div>
        </div>
        <div v-if="workflowLocalUiEnabled && error" class="workflow-page__notice" role="alert">
          <span>{{ error.message }}</span>
          <button type="button" class="workflow-showcase-control yj-control" :disabled="loading" @click="state.refresh()">重新连接</button>
        </div>
        <p v-if="personalLoginEnabled && !workflowLocalUiEnabled" role="status">个人工作流服务尚未连接。下方可浏览公开推荐方案。</p>
        <p v-else-if="personalLoginEnabled && !loading && !error && !cards.length" role="status">还没有个人工作流。</p>
        <WorkflowCardRail :loading="workflowLocalUiEnabled && loading">
          <li v-for="card in cards" :key="card.workflow.id"><WorkflowSummaryCard :workflow="card.workflow" :to="card.to" :example="card.example" @example-action="showExampleNotice" @edit="editWorkflow(card.workflow.id)" @delete="requestDelete(card.workflow.id, $event)" /></li>
        </WorkflowCardRail>
        <button v-if="workflowLocalUiEnabled && nextCursor" type="button" class="workflow-showcase-control yj-control" :disabled="loading" @click="state.refresh(true)">加载更多工作流</button>
      </YjSection>

      <YjSection :title="(workflowLocalUiEnabled || personalLoginEnabled) ? '推荐工作流 · 方案示意' : '推荐工作流'">
        <template #actions>
          <button type="button" class="workflow-page__view-all workflow-showcase-control yj-control"
            :aria-pressed="viewAllSelected" @click="viewAllSelected = !viewAllSelected">
            查看全部 <YjIcon name="chevronRight" size="sm" />
          </button>
        </template>
        <ul class="workflow-page__recommended-grid workflow-card-layout" aria-label="推荐工作流列表">
          <li v-for="workflow in RECOMMENDED_WORKFLOWS" :key="workflow.id"><RecommendedWorkflowCard :workflow="workflow" /></li>
        </ul>
      </YjSection>
    </div>
    <WorkflowDeleteDialog :target="deletion.target.value" :busy="deletion.busy.value" :uncertain="deletion.uncertain.value" :error="deletion.error.value" @cancel="cancelDelete" @confirm="deletion.confirm" @closed="restoreDeleteFocus" />
    <WorkflowCreateDialog :show="showCreate" :busy="creating" :uncertain="createUncertain" :queryable="!!pendingCreate" :created="!!createdWorkflowId"
      :available="workflowLocalUiEnabled" :error="error?.message"
      @closed="restoreCreateFocus" @cancel="cancelCreate" @confirm="confirmCreate" @query="queryCreate" @enter="enterCreated" />
    <WorkflowCreateGuide :show="showCreateGuide" :target="createTrigger" @dismiss="closeCreateGuide" />
  </YjPage>
</template>

<style scoped>
.workflow-page {
  display: grid;
  align-content: start;
  gap: var(--yj-space-8);
  container: workflow-page / inline-size;
}

.workflow-page__filter-list,
.workflow-page__recommended-grid {
  padding: 0;
  margin: 0;
  list-style: none;
}

.workflow-page__filter-list {
  display: flex;
  flex-wrap: wrap;
  gap: var(--yj-space-2);
}

.workflow-page__sort-wrapper {
  position: relative;
  display: inline-flex;
}

.workflow-page__sort {
  --yj-color-focus-ring: var(--yj-color-border-control);
  appearance: none;
  padding-right: var(--yj-space-8);
  border-color: var(--yj-color-border-subtle);
}

.workflow-page__sort-wrapper > :deep(.yj-icon) {
  position: absolute;
  top: 50%;
  right: var(--yj-space-3);
  transform: translateY(-50%);
  pointer-events: none;
}

.workflow-page__toolbar {
  --yj-color-border-control-hover: var(--yj-color-border-default);
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--yj-space-3) var(--yj-space-5);
}

/* Align the gap below the filter pills with the visible gap below the recommendation title. */
.workflow-page__toolbar + .workflow-card-rail {
  margin-block-start: calc((var(--yj-control-height-sm) - var(--yj-font-size-section-title)) / 2);
}

.workflow-page__filter-list {
  flex: 1 1 auto;
}

.workflow-page__display-options {
  display: flex;
  flex: none;
  align-items: center;
  gap: var(--yj-space-2);
}

.workflow-page__recommended-grid {
  display: grid;
  grid-template-columns: repeat(var(--workflow-visible-cards), minmax(0, 1fr));
  gap: var(--yj-space-4);
}

.workflow-page__recommended-grid > li {
  min-width: 0;
}

.workflow-page__recommended-grid > li > * {
  height: 100%;
}

.workflow-page__view-all {
  border-color: transparent;
  color: var(--yj-color-text-primary);
  background: transparent;
}

@media not (forced-colors: active) {
  .workflow-page__create-card[data-restored-focus]:focus-visible { outline: none; }
}

.workflow-page__notice { display: flex; align-items: center; flex-wrap: wrap; gap: var(--yj-space-3); color: var(--yj-color-text-secondary); }
:global(.n-message:has(.workflow-example-notice) .n-message__icon > *) { color: var(--yj-color-workflow-notice-icon); }
:global(.workflow-example-notice) { font-size: var(--yj-font-size-body); font-weight: var(--yj-font-weight-regular); color: var(--yj-color-text-secondary); }
</style>
