<script setup lang="ts">
import { NModal } from "naive-ui";
import appIcon from "../../../src-tauri/icons/128x128@2x.png";
import { desktopRelease, desktopVersionLabel } from "../../data/desktop-release";
import YjIcon from "./YjIcon.vue";

const show = defineModel<boolean>("show", { required: true });
const emit = defineEmits<{ closed: [] }>();
</script>

<template>
  <NModal v-model:show="show" transform-origin="center" @after-leave="emit('closed')">
    <div class="yj-about" role="dialog" aria-modal="true" aria-label="关于易界 AI" tabindex="-1">
      <button class="yj-about-close" type="button" aria-label="关闭关于易界 AI" @click="show = false">
        <YjIcon name="dismiss" size="sm" />
      </button>
      <img class="yj-about-icon" :src="appIcon" alt="" />
      <h2>易界 AI</h2>
      <p>跨境电商 AI 工作台</p>
      <dl>
        <div><dt>版本</dt><dd>{{ desktopVersionLabel }}</dd></div>
        <div><dt>提交</dt><dd>{{ desktopRelease.commit }}</dd></div>
        <div><dt>日期</dt><dd>{{ desktopRelease.date }}</dd></div>
      </dl>
    </div>
  </NModal>
</template>

<style scoped>
:global(.n-modal-container:has(.yj-about) .n-modal-mask) { background: var(--yj-color-about-mask); }
.yj-about {
  position: relative;
  width: min(340px, calc(var(--yj-ui-viewport-width, 100vw) - var(--yj-space-8)));
  max-height: calc(var(--yj-ui-viewport-height, 100vh) - var(--yj-space-8));
  overflow: auto;
  padding: 28px 28px var(--yj-space-5);
  text-align: center;
  background: var(--yj-about-surface);
  color: var(--yj-color-settings-ink);
  border: var(--yj-border-width) solid var(--yj-color-settings-divider);
  border-radius: var(--yj-radius-settings-popover);
  -webkit-backdrop-filter: blur(var(--yj-blur-settings-popover));
  backdrop-filter: blur(var(--yj-blur-settings-popover));
  box-shadow: var(--yj-shadow-settings-popover);
}
.yj-about-icon { display: block; width: 82px; height: 82px; margin: 0 auto; }
.yj-about h2 { margin: var(--yj-space-3) 0 var(--yj-space-1); font-size: 20px; line-height: 28px; }
.yj-about p { margin: 0; color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-body); font-weight: var(--yj-font-weight-medium); }
.yj-about dl {
  margin: var(--yj-space-6) 0 0;
  overflow: hidden;
  border: var(--yj-border-width) solid var(--yj-color-settings-divider);
  border-radius: var(--yj-radius-lg);
  background: var(--yj-color-settings-surface);
  font-size: var(--yj-font-size-settings-status);
}
.yj-about dl > div {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: var(--yj-space-3);
  min-height: var(--yj-control-height-lg);
  padding: var(--yj-space-2) var(--yj-space-4);
}
.yj-about dl > div + div { border-top: var(--yj-settings-divider-width) solid var(--yj-color-settings-divider); }
.yj-about dt { color: var(--yj-color-settings-muted); }
.yj-about dd { margin: 0; text-align: end; font-variant-numeric: tabular-nums; }
.yj-about-close {
  position: absolute;
  top: var(--yj-space-2);
  right: var(--yj-space-2);
  display: grid;
  place-items: center;
  width: var(--yj-control-height-sm);
  height: var(--yj-control-height-sm);
  border: 0;
  border-radius: var(--yj-radius-md);
  background: transparent;
  opacity: 0;
}
.yj-about:hover .yj-about-close, .yj-about-close:focus-visible { opacity: 1; }
.yj-about-close:hover { background: var(--yj-color-settings-hover); }
</style>
