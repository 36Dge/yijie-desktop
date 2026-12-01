<script setup lang="ts">
import { computed } from "vue";
import type { AppNavEntry } from "../../navigation/app-nav";
import ChatSidebarTree from "../chat/ChatSidebarTree.vue";
import YjLogo from "./YjLogo.vue";
import YjCreditPopover from "./YjCreditPopover.vue";
import { personalLoginEnabled } from "../../authorization/personal-profile";
import { demoFastLocalProfileEnabled } from "../../authorization/local-profile";
import YjNavItem from "./YjNavItem.vue";

const props = withDefaults(defineProps<{
  entries: readonly AppNavEntry[];
  collapsed: boolean;
  currentPath: string;
  showChatTree?: boolean;
}>(), {
  showChatTree: false,
});

const emit = defineEmits<{
  "recover-new-task": [];
}>();

const mainEntries = computed(() => props.entries.filter((entry) => entry.placement === "main"));
const bottomEntries = computed(() => props.entries.filter((entry) => entry.placement === "bottom"));

function isSelected(entry: AppNavEntry): boolean {
  if (entry.kind !== "item" || entry.disabled) return false;
  return entry.key === "newTask"
    ? props.currentPath === "/chat"
    : entry.to === props.currentPath || (entry.key === "workspace" && props.currentPath.startsWith("/workflows/"));
}

function handleEntryClick(entry: AppNavEntry): void {
  if (entry.kind === "item" && entry.key === "newTask" && props.currentPath === "/chat") {
    emit("recover-new-task");
  }
}
</script>

<template>
  <aside
    class="yj-sidebar"
    :class="{ 'yj-sidebar--collapsed': collapsed, 'yj-sidebar--chat-tree': showChatTree && !collapsed }"
    :aria-label="collapsed ? '主导航（已收起）' : '主导航'"
  >
    <div class="yj-sidebar__brand">
      <YjLogo :variant="collapsed ? 'icon-only' : 'horizontal'" size="md" />
    </div>

    <nav class="yj-sidebar__navigation" aria-label="应用导航">
      <ul class="yj-sidebar__list yj-sidebar__list--main">
        <li
          v-for="entry in mainEntries"
          :key="entry.key"
          :class="{ 'yj-sidebar__history-entry': entry.kind === 'section' && entry.key === 'taskHistory' }"
        >
          <div
            v-if="entry.kind === 'section'"
            v-show="!collapsed"
            class="yj-sidebar__section"
            :class="{
              'yj-sidebar__section--active': currentPath.startsWith('/chat/'),
            }"
            role="heading"
            aria-level="2"
          >
            <span class="yj-sidebar__section-label">{{ entry.label }}</span>
          </div>
          <YjNavItem
            v-else
            :item="entry"
            :collapsed="collapsed"
            :selected="isSelected(entry)"
            @click="handleEntryClick(entry)"
          />
          <div
            v-if="showChatTree && entry.kind === 'section' && entry.key === 'taskHistory'"
            v-show="!collapsed"
            class="yj-sidebar__chat-tree-container"
          >
            <ChatSidebarTree :current-path="currentPath" :visible="!collapsed" />
          </div>
        </li>
      </ul>

      <ul class="yj-sidebar__list yj-sidebar__list--bottom">
        <li v-for="entry in bottomEntries" :key="entry.key">
          <YjCreditPopover v-if="entry.key === 'settings' && (demoFastLocalProfileEnabled || personalLoginEnabled)" :collapsed="collapsed" />
          <YjNavItem
            v-else-if="entry.kind === 'item'"
            :item="entry"
            :collapsed="collapsed"
            :selected="isSelected(entry)"
          />
        </li>
      </ul>
    </nav>
  </aside>
</template>

<style scoped>
.yj-sidebar {
  --yj-color-control-hover: var(--yj-color-nav-hover);
  --yj-color-control-pressed: var(--yj-color-nav-pressed);
  --yj-color-text-tertiary: var(--yj-color-nav-muted);
  position: relative;
  z-index: 1;
  display: flex;
  width: var(--yj-layout-sidebar-expanded);
  flex: 0 0 var(--yj-layout-sidebar-expanded);
  flex-direction: column;
  background: var(--yj-color-bg-nav);
  transition:
    width var(--yj-motion-base) var(--yj-ease-standard),
    flex-basis var(--yj-motion-base) var(--yj-ease-standard);
}

.yj-sidebar--collapsed {
  width: var(--yj-layout-sidebar-collapsed);
  flex-basis: var(--yj-layout-sidebar-collapsed);
}

.yj-sidebar__brand {
  position: relative;
  display: flex;
  align-items: center;
  padding: var(--yj-space-4) var(--yj-space-4) 0;
}

.yj-sidebar--collapsed .yj-sidebar__brand {
  justify-content: center;
  padding-inline: var(--yj-space-3);
}

.yj-sidebar__navigation {
  display: flex;
  min-height: 0;
  flex: 1;
  flex-direction: column;
  padding: var(--yj-space-4) var(--yj-space-3);
}

.yj-sidebar__list {
  display: flex;
  flex-direction: column;
  gap: var(--yj-space-1);
  padding: var(--yj-space-0);
  margin: var(--yj-space-0);
  list-style: none;
}

.yj-sidebar__list--main {
  --yj-nav-item-height: var(--yj-control-height-sm);
  --yj-nav-item-padding-block: var(--yj-space-1);
  flex: 1;
  min-height: 0;
  overflow-x: hidden;
  overflow-y: hidden;
}

.yj-sidebar__list--bottom {
  margin-top: auto;
  padding-top: var(--yj-space-4);
}

.yj-sidebar__history-entry {
  display: flex;
  min-height: 0;
  flex: 1;
  flex-direction: column;
  margin-top: var(--yj-space-1);
}

.yj-sidebar__chat-tree-container {
  display: flex;
  min-height: 0;
  flex: 1;
  flex-direction: column;
}

.yj-sidebar__section {
  display: flex;
  min-height: var(--yj-space-10);
  flex: none;
  align-items: center;
  gap: var(--yj-space-3);
  padding: var(--yj-space-2) var(--yj-space-3);
  border-radius: var(--yj-radius-md);
  color: var(--yj-color-text-primary);
  font-size: var(--yj-font-size-body);
  font-weight: var(--yj-font-weight-semibold);
  line-height: var(--yj-line-height-body);
}

.yj-sidebar__section--active {
  color: var(--yj-color-text-primary);
}

.yj-sidebar__section-label {
  min-width: 0;
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

@media (max-width: 700px) {
  .yj-sidebar--chat-tree {
    width: 196px;
    flex-basis: 196px;
  }

  .yj-sidebar--chat-tree .yj-sidebar__navigation {
    padding-inline: var(--yj-space-2);
  }
}
</style>
