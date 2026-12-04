<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import YjIcon from "../yijie/YjIcon.vue";

defineProps<{ label: string; percent: number | null }>();

function formatPercent(value: number) {
  // Truncate so an unfinished image never rounds up to 100%.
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
  <div class="image-generation" :class="{ 'is-paused': paused }">
    <YjIcon name="generateImage" size="xl" :stroke-width="1.75" />
    <div class="image-generation__caption">
      <span role="status">{{ label }}</span>
      <span v-if="percent !== null" role="progressbar" aria-label="图片生成进度"
        aria-valuemin="0" aria-valuemax="100" :aria-valuenow="percent">{{ formatPercent(percent) }}</span>
    </div>
  </div>
</template>

<style scoped>
.image-generation {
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

.image-generation::before,
.image-generation::after {
  content: "";
  position: absolute;
  z-index: -1;
  inset: -35%;
  pointer-events: none;
  animation: image-generation-sky var(--yj-motion-image-generation) ease-in-out infinite;
}
.image-generation::before {
  background:
    radial-gradient(ellipse 32% 24% at 46% 18%, var(--yj-image-generation-sky) 8%, transparent),
    radial-gradient(ellipse 38% 35% at 64% 84%, var(--yj-image-generation-sky) 12%, transparent);
}
.image-generation::after {
  background:
    radial-gradient(ellipse 27% 25% at 80% 40%, var(--yj-image-generation-lemon) 7%, transparent),
    radial-gradient(ellipse 35% 36% at 38% 72%, var(--yj-image-generation-aqua) 10%, transparent);
  animation-name: image-generation-aqua;
}
.image-generation.is-paused::before,
.image-generation.is-paused::after { animation-play-state: paused; }

.image-generation__caption {
  display: flex;
  align-items: baseline;
  gap: var(--yj-space-1);
  font-variant-numeric: tabular-nums;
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
  .image-generation::before, .image-generation::after { animation: none; }
}
@media (forced-colors: active) {
  .image-generation { border-color: CanvasText; background: Canvas; color: CanvasText; }
  .image-generation::before, .image-generation::after { content: none; }
}
</style>
