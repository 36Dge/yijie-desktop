<script setup lang="ts">
import YjIcon from "./YjIcon.vue";
import { onBeforeUnmount, onMounted } from "vue";
defineProps<{ text: string; success: boolean }>();
const emit = defineEmits<{ dismiss: [] }>();
let timer: ReturnType<typeof setTimeout>;
function pauseTimer() { clearTimeout(timer); }
function startTimer() {
  pauseTimer();
  timer = setTimeout(() => emit("dismiss"), 4500);
}
onMounted(startTimer);
onBeforeUnmount(pauseTimer);
</script>

<template>
  <Teleport to="body">
    <div class="yj-settings-toast-area">
      <div class="yj-settings-toast" role="status" @mouseenter="pauseTimer" @mouseleave="startTimer" @focusin="pauseTimer" @focusout="startTimer">
        <span class="yj-settings-toast-icon" :class="{ 'is-success': success }">
          <YjIcon :name="success ? 'checkmark' : 'info'" size="xs" />
        </span>
        <span>{{ text }}</span>
        <button type="button" aria-label="关闭提示" @click="$emit('dismiss')">
          <YjIcon name="dismiss" size="xs" tone="muted" :stroke-width="1.5" />
        </button>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.yj-settings-toast-area {
  position: fixed;
  z-index: calc(var(--yj-z-onboarding) + 1);
  inset: var(--yj-space-4) 0 auto;
  display: flex;
  justify-content: center;
  pointer-events: none;
}
.yj-settings-toast {
  display: flex;
  align-items: center;
  gap: var(--yj-space-2);
  max-width: calc(var(--yj-ui-viewport-width, 100vw) - var(--yj-space-8));
  min-height: var(--yj-control-height-lg);
  padding: var(--yj-space-2) var(--yj-space-3);
  border: var(--yj-settings-divider-width) solid var(--yj-color-settings-divider);
  border-radius: var(--yj-radius-lg);
  color: var(--yj-color-settings-ink);
  background: var(--yj-color-bg-elevated);
  box-shadow: var(--yj-shadow-settings-popover);
  font-size: var(--yj-font-size-body);
  pointer-events: auto;
}
.yj-settings-toast-icon { display: grid; flex: none; place-items: center; width: 16px; height: 16px; }
.yj-settings-toast-icon.is-success { background: var(--yj-color-settings-toast-success); border-radius: 50%; }
.is-success :deep(svg) { width: 11px; height: 11px; color: white; stroke-width: 3; }
.yj-settings-toast button {
  display: grid;
  place-items: center;
  width: var(--yj-space-6);
  height: var(--yj-space-6);
  margin-left: var(--yj-space-1);
  padding: 0;
  border: 0;
  border-radius: var(--yj-radius-sm);
  background: transparent;
}
.yj-settings-toast button:hover { background: var(--yj-color-settings-hover); }
</style>
