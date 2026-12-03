<script setup lang="ts">
import { computed } from "vue";
import { NPagination, type PaginationProps } from "naive-ui";
import YjIcon from "./YjIcon.vue";

const props = defineProps<{ total: number }>();
const page = defineModel<number>("page", { required: true });
const pageSize = defineModel<number>("pageSize", { required: true });
const pageCount = computed(() => Math.max(1, Math.ceil(props.total / pageSize.value)));
const paginationTheme = {
  itemSizeSmall: "var(--credit-page-height)",
  itemPaddingSmall: "0",
  itemFontSizeSmall: "var(--yj-font-size-body)",
  itemBorderRadius: "var(--yj-radius-md)",
  itemColorActive: "var(--credit-page-fill)",
  itemColorActiveHover: "var(--yj-color-control-pressed)",
  itemTextColorActive: "var(--yj-color-text-primary)",
  itemBorderActive: "none",
  itemBorderHover: "none",
  itemBorderPressed: "none",
} satisfies NonNullable<PaginationProps["themeOverrides"]>;
</script>

<template>
  <footer class="credit-pagination">
    <span role="status">共 {{ total }} 条数据</span>
    <nav aria-label="消耗明细分页">
      <label class="page-size">
        <span aria-hidden="true">{{ pageSize }}条/页</span>
        <YjIcon name="chevronDown" size="sm" />
        <select v-model="pageSize" aria-label="每页条数">
          <option v-for="size in [10, 50, 100]" :key="size" :value="size">{{ size }}条/页</option>
        </select>
      </label>
      <NPagination v-model:page="page" :page-count="pageCount" :page-slot="5" :show-quick-jump-dropdown="false"
        :theme-overrides="paginationTheme" size="small" :to="false">
        <template #prev>
          <button type="button" class="page-button previous" :disabled="page === 1" aria-label="上一页">
            <YjIcon name="chevronRight" size="sm" />
          </button>
        </template>
        <template #label="{ type, node, active }">
          <button v-if="type === 'page'" type="button" class="page-button" :aria-label="'第 ' + node + ' 页'"
            :aria-current="active ? 'page' : undefined">{{ node }}</button>
          <button v-else type="button" class="page-button" :aria-label="type === 'fast-backward' ? '向前翻页' : '向后翻页'">…</button>
        </template>
        <template #next>
          <button type="button" class="page-button" :disabled="page >= pageCount" aria-label="下一页">
            <YjIcon name="chevronRight" size="sm" />
          </button>
        </template>
      </NPagination>
    </nav>
  </footer>
</template>

<style scoped>
.credit-pagination {
  --credit-page-height: calc(var(--yj-control-height-sm) - var(--yj-space-1));
  --credit-page-fill: var(--yj-color-bg-nav);
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--yj-space-3);
  padding-top: var(--yj-space-4);
  border-top: var(--yj-border-width) solid var(--yj-color-border-subtle);
  color: var(--yj-color-text-tertiary);
  font-size: var(--yj-font-size-body);
}
.credit-pagination nav { display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: var(--yj-space-5); margin-inline-start: auto; }
.page-size {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: var(--yj-space-1);
  width: 9rem;
  height: var(--credit-page-height);
  box-sizing: border-box;
  border: var(--yj-border-width) solid transparent;
  border-radius: var(--yj-radius-md);
  color: var(--yj-color-text-primary);
  background: var(--credit-page-fill);
}
.page-size:hover { background: var(--yj-color-control-pressed); }
.page-size:focus-within { border-color: var(--yj-color-border-strong); }
.page-size select { position: absolute; inset: 0; width: 100%; height: 100%; opacity: 0; cursor: pointer; }
.page-size :deep(.yj-icon), .page-button :deep(.yj-icon) { color: inherit; }
.page-button {
  display: inline-grid;
  place-items: center;
  min-width: var(--credit-page-height);
  height: 100%;
  padding: 0 var(--yj-space-1);
  border: 0;
  border-radius: var(--yj-radius-md);
  background: transparent;
  color: inherit;
  font: inherit;
  cursor: pointer;
}
.page-button:focus-visible { outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring); outline-offset: var(--yj-border-width); }
.page-button[aria-current="page"]:focus-visible { outline: none; text-decoration: underline; text-underline-offset: var(--yj-space-1); }
.page-button.previous :deep(svg) { transform: rotate(180deg); }
.page-button:disabled { color: var(--yj-color-text-disabled); cursor: default; }
</style>
