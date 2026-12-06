<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import type { MediaGenerationWait } from "../../domain/chat-media-generation";
import YjIcon from "../yijie/YjIcon.vue";

defineProps<MediaGenerationWait>();

function formatPercent(value: number) {
  // Truncate so an unfinished generation never rounds up to 100%.
  return `${Math.trunc(value * 10) / 10}%`;
}

const paused = ref(false);
function updateVisibility() { paused.value = document.hidden; }
onMounted(() => {
  updateVisibility();
  document.addEventListener("visibilitychange", updateVisibility);
});
onBeforeUnmount(() => document.removeEventListener("visibilitychange", updateVisibility));
</script>

<template>
  <div class="media-wait" :class="[loading ? 'media-loading' : 'media-generation', { 'is-paused': paused }]"
    role="group" :aria-label="kind === 'video' ? '视频生成' : '图片生成'">
    <YjIcon :name="kind === 'video' ? 'video' : loading ? 'image' : 'generateImage'" size="xl" :stroke-width="1.75" />
    <div class="media-wait__caption">
      <span role="status">{{ label }}</span>
      <span v-if="!loading && percent !== null" role="progressbar" :aria-label="kind === 'video' ? '视频生成进度' : '图片生成进度'"
        aria-valuemin="0" aria-valuemax="100" :aria-valuenow="percent">{{ formatPercent(percent) }}</span>
    </div>
  </div>
</template>

<style scoped>
.media-wait {
  position: relative;
  isolation: isolate;
  display: grid;
  box-sizing: border-box;
  width: var(--yj-image-placeholder-size);
  max-width: 100%;
  aspect-ratio: 1;
  align-content: center;
  justify-items: center;
  gap: var(--yj-space-2);
  overflow: hidden;
  border: var(--yj-border-width) solid var(--yj-color-border-subtle);
  border-radius: var(--yj-radius-lg);
  background: color-mix(in srgb, var(--yj-color-bg-page) 75%, var(--yj-color-bg-composer-tray));
  color: var(--yj-color-text-primary);
  font-size: var(--yj-font-size-body);
  line-height: var(--yj-line-height-body);
}

.media-generation::before,
.media-generation::after {
  content: "";
  position: absolute;
  z-index: -1;
  inset: -35%;
  pointer-events: none;
  animation: image-generation-sky var(--yj-motion-image-generation) ease-in-out infinite;
}
.media-generation::before {
  background:
    radial-gradient(ellipse 32% 24% at 46% 18%, var(--yj-image-generation-sky) 8%, transparent),
    radial-gradient(ellipse 38% 35% at 64% 84%, var(--yj-image-generation-sky) 12%, transparent);
}
.media-generation::after {
  background:
    radial-gradient(ellipse 27% 25% at 80% 40%, var(--yj-image-generation-lemon) 7%, transparent),
    radial-gradient(ellipse 35% 36% at 38% 72%, var(--yj-image-generation-aqua) 10%, transparent);
  animation-name: image-generation-aqua;
}
.media-generation.is-paused::before,
.media-generation.is-paused::after { animation-play-state: paused; }

.media-wait__caption {
  display: flex;
  max-width: 100%;
  flex-wrap: wrap;
  justify-content: center;
  align-items: baseline;
  gap: var(--yj-space-1);
  text-align: center;
  font-variant-numeric: tabular-nums;
}
.media-loading {
  gap: var(--yj-space-3);
  border: 0;
  border-radius: var(--yj-radius-md);
  background: var(--yj-color-bg-composer-tray);
}
.media-loading > .yj-icon {
  width: var(--yj-space-10);
  height: var(--yj-space-10);
  color: var(--yj-color-text-secondary);
  animation: media-breathe 1.8s ease-in-out infinite;
}
.media-loading.is-paused > .yj-icon { animation-play-state: paused; }
@keyframes media-breathe {
  0%, 100% { opacity: 0.45; transform: scale(0.96); }
  50% { opacity: 1; transform: scale(1); }
}

@keyframes image-generation-sky {
  0%, 100% { transform: rotate(0deg); }
  32% { transform: translate(3%, 2%) rotate(28deg); }
  68% { transform: translate(-6%, 11%) rotate(-47deg); }
}
@keyframes image-generation-aqua {
  0%, 100% { transform: rotate(-6deg); }
  32% { transform: translate(12%, -9%) rotate(16deg); }
  68% { transform: translate(-3%, 6%) rotate(-16deg); }
}

@media (prefers-reduced-motion: reduce) {
  .media-generation::before, .media-generation::after, .media-loading > .yj-icon { animation: none; }
}
@media (forced-colors: active) {
  .media-wait { border-color: CanvasText; background: Canvas; color: CanvasText; }
  .media-generation::before, .media-generation::after { content: none; }
  .media-loading > .yj-icon { animation: none; }
}
</style>
