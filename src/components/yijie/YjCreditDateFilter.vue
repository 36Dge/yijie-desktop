<script setup lang="ts">
import { computed } from "vue";
import { dateZhCN, NConfigProvider, NDatePicker, zhCN } from "naive-ui";
import { scheduleFieldTheme } from "../../design/theme/schedule-field-theme";
import { usageDateRange, type UsageDateRange, type UsagePeriod } from "../../domain/credit-usage";
import YjIcon from "./YjIcon.vue";

const range = defineModel<UsageDateRange | null>({ required: true });
const periods: { days: UsagePeriod; label: string }[] = [
  { days: 0, label: "今天" }, { days: 7, label: "7天" }, { days: 30, label: "30天" },
];
const activePeriod = computed(() => periods.find(({ days }) => {
  const [start, end] = usageDateRange(days);
  return range.value?.[0] === start && range.value[1] === end;
})?.days);

function selectRange(value: UsageDateRange | null) {
  if (value?.[0] !== range.value?.[0] || value?.[1] !== range.value?.[1]) range.value = value;
}
</script>

<template>
  <div class="usage-filters">
    <div class="usage-presets" role="group" aria-label="快捷时间范围">
      <button v-for="period in periods" :key="period.days" type="button"
        :aria-pressed="activePeriod === period.days" @click="selectRange(usageDateRange(period.days))">
        {{ period.label }}
      </button>
    </div>
    <NConfigProvider abstract :locale="zhCN" :date-locale="dateZhCN" :theme-overrides="{ Input: scheduleFieldTheme.Input }">
      <NDatePicker class="usage-dates" type="daterange" aria-label="自定义日期范围" :value="range"
        format="yyyy/MM/dd" separator="–" placement="bottom-end" :to="false" :actions="[]"
        calendar-header-month-format="M 月" calendar-header-year-format="yyyy" calendar-header-month-before-year
        fast-month-select fast-year-select clearable close-on-select @update:value="selectRange">
        <template #date-icon><YjIcon name="scheduledTask" size="sm" /></template>
      </NDatePicker>
    </NConfigProvider>
  </div>
</template>

<style scoped>
.usage-filters, .usage-presets { display: flex; align-items: center; }
.usage-filters { flex-wrap: wrap; gap: var(--yj-space-3); }
.usage-presets {
  gap: var(--yj-border-width);
  padding: var(--yj-space-1);
  background: var(--yj-color-bg-composer-tray);
  border-radius: var(--yj-radius-md);
}
.usage-presets button {
  height: calc(var(--yj-control-height-md) - 2 * var(--yj-space-1));
  padding-inline: var(--yj-space-3);
  border: 0;
  border-radius: var(--yj-radius-sm);
  color: var(--yj-color-text-secondary);
  background: transparent;
  font: inherit;
  cursor: pointer;
}
.usage-presets button:hover { color: var(--yj-color-text-primary); }
.usage-presets button[aria-pressed="true"] {
  color: var(--yj-color-text-primary);
  background: var(--yj-color-bg-card);
  font-weight: var(--yj-font-weight-semibold);
}
.usage-presets button:focus-visible {
  outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring);
  outline-offset: calc(-1 * var(--yj-border-width));
}
.usage-dates {
  --yj-elevated-field-border: var(--yj-color-border-subtle);
  width: 15.5rem;
  max-width: 100%;
  font-variant-numeric: tabular-nums;
}
</style>
