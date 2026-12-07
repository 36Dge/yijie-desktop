<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { NButton, NCard, NInput, NModal, type InputInst } from "naive-ui";
import { inputFocusBorder } from "../../design/theme/field-borders";
import type { WorkflowPreviewInput } from "../../pages/workflows/workflow-preview";
import YjIcon from "../yijie/YjIcon.vue";

const props = defineProps<{ show: boolean }>();
const emit = defineEmits<{ cancel: []; closed: []; confirm: [input: WorkflowPreviewInput] }>();
const nameInput = ref<InputInst | null>(null);
const name = ref("");
const description = ref("");
const nameTouched = ref(false);
const descriptionTouched = ref(false);
const count = (text: string) => Array.from(text).length;
const nameError = computed(() => !name.value.trim() ? "请输入工作流名称" : count(name.value.trim()) > 30 ? "工作流名称不能超过 30 个字，支持中文" : "");
const descriptionError = computed(() => !description.value.trim() ? "请输入工作流描述" : count(description.value.trim()) > 600 ? "工作流描述不能超过 600 个字" : "");
const valid = computed(() => !nameError.value && !descriptionError.value);
watch(() => props.show, () => {
  name.value = "";
  description.value = "";
  nameTouched.value = false;
  descriptionTouched.value = false;
});
function cancel() { emit("cancel"); }
function submit() {
  nameTouched.value = true; descriptionTouched.value = true;
  if (props.show && valid.value) emit("confirm", { name: name.value.trim(), description: description.value.trim() });
}
</script>

<template>
  <!-- A stable focus trap returns focus once when closing, even if Tab lands during the exit transition. -->
  <NModal :show="show" display-directive="show" :mask-closable="false"
    @esc="cancel" @after-enter="nameInput?.focus()" @after-leave="emit('closed')">
    <NCard :bordered="false" role="dialog" aria-modal="true" aria-labelledby="workflow-create-title" aria-describedby="workflow-preview-notice" class="workflow-create-dialog">
    <div class="workflow-create-dialog__header">
      <h2 id="workflow-create-title">创建工作流</h2>
      <NButton quaternary circle aria-label="关闭创建工作流" @click="cancel"><YjIcon name="dismiss" size="sm" /></NButton>
    </div>
    <form class="workflow-create-dialog__form" @submit.prevent="submit">
      <div class="workflow-create-dialog__symbol" aria-hidden="true"><YjIcon name="workflow" size="lg" /></div>
      <p class="workflow-create-dialog__notice" id="workflow-preview-notice">本次创建仅供体验。可以编辑节点和连线，离开画布后不会保存，也不会加入“我的工作流”。</p>
      <div class="workflow-create-dialog__field">
        <label for="workflow-create-name">工作流名称 <span class="workflow-create-dialog__required" aria-hidden="true">*</span></label>
        <NInput ref="nameInput" v-model:value="name" placeholder="请输入工作流名称" :theme-overrides="inputFocusBorder"
          :status="nameTouched && nameError ? 'error' : undefined"
          :input-props="{ id: 'workflow-create-name', 'aria-required': 'true', 'aria-invalid': nameTouched && !!nameError, 'aria-describedby': 'workflow-create-name-hint' }"
          @blur="nameTouched = true">
          <template #suffix><span class="workflow-create-dialog__count">{{ count(name) }}/30</span></template>
        </NInput>
        <p id="workflow-create-name-hint" :class="{ 'workflow-create-dialog__error': nameTouched && nameError }" :role="nameTouched && nameError ? 'alert' : undefined">{{ nameTouched && nameError ? nameError : '支持中文，最多 30 个字' }}</p>
      </div>
      <div class="workflow-create-dialog__field">
        <label for="workflow-create-description">工作流描述 <span class="workflow-create-dialog__required" aria-hidden="true">*</span></label>
        <NInput v-model:value="description" type="textarea" placeholder="请描述这个工作流的用途与使用场景" :theme-overrides="inputFocusBorder"
          :autosize="{ minRows: 4, maxRows: 6 }" :status="descriptionTouched && descriptionError ? 'error' : undefined"
          :input-props="{ id: 'workflow-create-description', 'aria-required': 'true', 'aria-invalid': descriptionTouched && !!descriptionError, 'aria-describedby': 'workflow-create-description-hint workflow-create-description-count' }"
          @blur="descriptionTouched = true" />
        <div class="workflow-create-dialog__description-hint">
          <p id="workflow-create-description-hint" :class="{ 'workflow-create-dialog__error': descriptionTouched && descriptionError }" :role="descriptionTouched && descriptionError ? 'alert' : undefined">{{ descriptionTouched && descriptionError ? descriptionError : '描述仅用于本次画布体验' }}</p>
          <span id="workflow-create-description-count" class="workflow-create-dialog__count">{{ count(description) }}/600</span>
        </div>
      </div>
      <div class="workflow-create-dialog__actions">
        <NButton @click="cancel">取消</NButton>
        <NButton attr-type="submit" type="primary" :bordered="false" :disabled="!valid">进入临时画布</NButton>
      </div>
    </form>
    </NCard>
  </NModal>
</template>

<style>
.workflow-create-dialog { width: min(var(--yj-layout-workflow-create-width), calc(100vw - var(--yj-space-8))); max-height: calc(100vh - var(--yj-space-8)); overflow: auto; }
</style>
<style scoped>
.workflow-create-dialog__header { display: flex; align-items: center; justify-content: space-between; margin-bottom: var(--yj-space-3); }
.workflow-create-dialog__header h2 { margin: 0; font-size: var(--yj-font-size-section-title); font-weight: var(--yj-font-weight-semibold); }
.workflow-create-dialog__notice { margin: 0; color: var(--yj-color-text-secondary); }
.workflow-create-dialog__form { display: grid; gap: var(--yj-space-4); }
.workflow-create-dialog__symbol { justify-self: center; display: grid; place-items: center; width: var(--yj-space-12); height: var(--yj-space-12); border-radius: var(--yj-radius-lg); background: var(--yj-color-brand-primary); color: var(--yj-color-on-brand); margin-block: var(--yj-space-1); }
.workflow-create-dialog__symbol :deep(.yj-icon) { color: inherit; }
.workflow-create-dialog__field { display: grid; gap: var(--yj-space-2); min-width: 0; }
.workflow-create-dialog__field label { font-weight: var(--yj-font-weight-semibold); color: var(--yj-color-text-primary); }
.workflow-create-dialog__field p { margin: 0; font-size: var(--yj-font-size-caption); color: var(--yj-color-text-secondary); }
.workflow-create-dialog__description-hint { display: flex; justify-content: space-between; gap: var(--yj-space-3); }
.workflow-create-dialog__count { white-space: nowrap; color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-caption); }
.workflow-create-dialog__required, .workflow-create-dialog__error, .workflow-create-dialog__field p.workflow-create-dialog__error { color: var(--yj-color-semantic-error-ink); }
.workflow-create-dialog__actions { display: flex; justify-content: flex-end; gap: var(--yj-space-3); padding-top: var(--yj-space-2); }
</style>
