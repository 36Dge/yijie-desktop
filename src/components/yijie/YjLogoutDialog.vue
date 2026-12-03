<script setup lang="ts">
import { ref, useId } from "vue";
import { NModal } from "naive-ui";
import YjIcon from "./YjIcon.vue";

const show = defineModel<boolean>("show", { required: true });
defineProps<{ description?: string }>();
const emit = defineEmits<{ confirm: []; closed: [] }>();
const titleId = useId();
const descriptionId = useId();
const cancelButton = ref<HTMLButtonElement | null>(null);

function confirm() {
  if (!show.value) return;
  show.value = false;
  emit("confirm");
}
</script>

<template>
  <NModal v-model:show="show" transform-origin="center"
    @after-enter="cancelButton?.focus({ preventScroll: true })" @after-leave="emit('closed')">
    <div class="logout-dialog" role="alertdialog" aria-modal="true" :aria-labelledby="titleId" :aria-describedby="descriptionId">
      <header class="logout-dialog__header">
        <h2 :id="titleId">退出当前账号？</h2>
        <button type="button" class="yj-control yj-control--icon logout-dialog__close" aria-label="关闭退出确认" @click="show = false">
          <YjIcon name="dismiss" size="sm" />
        </button>
      </header>
      <p :id="descriptionId">{{ description ?? "当前工作空间中运行的本机任务将停止。" }}</p>
      <footer class="logout-dialog__actions">
        <button ref="cancelButton" type="button" class="yj-control yj-control--regular logout-dialog__cancel" @click="show = false">取消</button>
        <button type="button" class="yj-control yj-control--regular logout-dialog__confirm" @click="confirm">退出登录</button>
      </footer>
    </div>
  </NModal>
</template>

<style scoped>
.logout-dialog {
  box-sizing: border-box;
  width: min(var(--yj-layout-permission-confirm-width), calc(var(--yj-ui-viewport-width, 100vw) - var(--yj-space-8)));
  max-height: calc(var(--yj-ui-viewport-height, 100vh) - var(--yj-space-8));
  overflow: auto;
  padding: var(--yj-space-5) var(--yj-space-6) var(--yj-space-6);
  border: var(--yj-border-width) solid var(--yj-color-border-default);
  border-radius: var(--yj-radius-xl);
  background: var(--yj-color-bg-elevated);
  color: var(--yj-color-text-primary);
  box-shadow: var(--yj-shadow-modal);
}
.logout-dialog__header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--yj-space-3);
}
.logout-dialog h2 {
  margin: 0;
  font-size: var(--yj-font-size-card-title);
  font-weight: var(--yj-font-weight-semibold);
  line-height: var(--yj-line-height-card-title);
}
.logout-dialog p { margin: var(--yj-space-3) 0 0; color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-body); line-height: var(--yj-line-height-body); }
.logout-dialog__actions {
  display: flex;
  justify-content: flex-end;
  gap: var(--yj-space-3);
  margin-top: var(--yj-space-6);
}
.logout-dialog__actions button { --yj-control-height: var(--yj-control-height-sm); }
.logout-dialog button { cursor: pointer; }
.logout-dialog button:focus-visible { outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring); outline-offset: 2px; }
.logout-dialog__close { border: 0; background: transparent; }
.logout-dialog__cancel { border: var(--yj-border-width) solid var(--yj-color-border-default); background: var(--yj-color-bg-elevated); color: var(--yj-color-text-primary); }
.logout-dialog__close:hover, .logout-dialog__cancel:hover { background: var(--yj-color-control-hover); }
.logout-dialog__confirm { border: 0; background: var(--yj-color-error); color: var(--yj-color-text-on-danger); }
.logout-dialog__confirm:hover { background: color-mix(in srgb, var(--yj-color-error) 86%, black); }
</style>
