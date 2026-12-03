<script setup lang="ts">
import { computed, inject, reactive, ref, watch } from "vue";
import { useRoute, useRouter } from "vue-router";
import { NButton, NInput } from "naive-ui";
import { searchInputBorders } from "../../design/theme/field-borders";
import { expertsUiEnabled } from "../../authorization/experts-ui-config";
import { CHAT_AUTHORITY_RETRY_KEY } from "../../authorization/chat-authority-recovery";
import { useExpertSummon } from "../../composables/useExpertSummon";
import { useChatExpertsBinding } from "../../composables/useChatExpertsBinding";
import { useExpertsBinding } from "../../composables/useExpertsBinding";
import { useExpertsStore } from "../../stores/experts.store";
import { useChatStore } from "../../stores/chat.store";
import { expertShowcaseCatalog } from "../../data/expert-showcase-catalog";
import ExpertMarketPanel from "../../components/experts/ExpertMarketPanel.vue";
import YjPage from "../../components/yijie/YjPage.vue";
import YjPageHeader from "../../components/yijie/YjPageHeader.vue";
import YjRefreshButton from "../../components/yijie/YjRefreshButton.vue";
import YjTabs from "../../components/yijie/YjTabs.vue";
import YjIcon from "../../components/yijie/YjIcon.vue";
import ExtensionImportButton from "./ExtensionImportButton.vue";
import SkillMarketplacePage from "./SkillMarketplacePage.vue";

const route = useRoute(), router = useRouter(), chat = useChatStore(), experts = useExpertsStore();
const summon = useExpertSummon();
if (expertsUiEnabled) useChatExpertsBinding(computed(() => chat.context?.contextId ?? null), summon.session);
const retryAuthority = inject(CHAT_AUTHORITY_RETRY_KEY, async () => false);
const queries = reactive({ experts: "", skills: "" });
const tabs = [{ key: "experts", label: "专家" }, { key: "skills", label: "技能" }];
const tab = computed(() => route.query.tab === "skills" ? "skills" : "experts");
const skillsPage = ref<InstanceType<typeof SkillMarketplacePage> | null>(null);
const returnTo = computed(() => typeof route.query.from === "string" && /^\/chat(?:\/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})?$/.test(route.query.from) ? route.query.from : null);
if (expertsUiEnabled) useExpertsBinding(computed(() => chat.context?.contextId ?? null));
watch(() => experts.scope, () => { queries.skills = ""; });
function changeTab(value: string): void { void router.replace({ path: "/plugins", query: { ...route.query, tab: value } }); }
async function refresh(): Promise<void> {
  if (tab.value === "skills") return skillsPage.value?.rescan();
  if (!chat.context) await retryAuthority();
  await experts.refresh();
}
</script>

<template>
  <SkillMarketplacePage v-if="!expertsUiEnabled" />
  <YjPage v-else width="full" class="extensions-page">
    <YjPageHeader title="扩展" :description="tab === 'skills' ? '发现、离线安装和管理跨境电商 Skill。只有已安装且已启用的 Skill 才会向模型开放。' : '选择适合的专家，让经营问题得到专业解答。'">
      <template #actions>
        <NButton v-if="tab === 'experts' && returnTo" secondary @click="router.push(returnTo)">返回对话</NButton>
        <YjRefreshButton
          :loading="tab === 'skills' ? skillsPage?.refreshing : experts.refreshing"
          :disabled="tab === 'skills' && (!skillsPage || skillsPage.rescanDisabled)"
          @refresh="refresh"
        />
        <ExtensionImportButton v-if="tab === 'experts'" kind="experts" />
        <ExtensionImportButton v-else-if="skillsPage?.canImport" kind="skills" :disabled="skillsPage.importDisabled" @import-skill="skillsPage.openImportDialog()" />
      </template>
    </YjPageHeader>
    <div class="extensions-page__toolbar">
      <YjTabs class="extensions-page__tabs" variant="line" :items="tabs" :model-value="tab" aria-label="扩展类型" @update:model-value="changeTab" />
      <NInput
        :key="tab"
        v-model:value="queries[tab]"
        class="extensions-page__search"
        clearable
        :theme-overrides="searchInputBorders"
        :placeholder="tab === 'skills' ? '搜索技能名称、描述或分类' : '搜索专家、平台或擅长领域'"
        :input-props="{ 'aria-label': tab === 'skills' ? '搜索技能' : '搜索专家' }"
      >
        <template #prefix><YjIcon name="search" size="sm" tone="muted" /></template>
      </NInput>
    </div>
    <section v-show="tab === 'skills'" class="extensions-page__panel" aria-label="技能目录">
      <SkillMarketplacePage ref="skillsPage" embedded :active="tab === 'skills'" :query="queries.skills" />
    </section>
    <section v-show="tab === 'experts'" class="extensions-page__panel" aria-label="专家列表">
      <ExpertMarketPanel v-model:query="queries.experts" :showcase-entries="expertShowcaseCatalog" :active="tab === 'experts'" :open-expert-id="typeof route.query.expert === 'string' ? route.query.expert : undefined" :open-expert-version="typeof route.query.expertVersion === 'string' ? route.query.expertVersion : undefined" :selected-expert="summon.selected.value" :summon-busy="summon.busy.value" :summon-error="summon.error.value" @summon="summon.summon" />
    </section>
  </YjPage>
</template>

<style scoped>
.extensions-page { display: flex; flex-direction: column; gap: var(--yj-space-6); height: 100%; min-height: 0; overflow: hidden; }
.extensions-page > :not(.extensions-page__panel) { flex-shrink: 0; }
.extensions-page__toolbar { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--yj-space-3) var(--yj-space-6); border-bottom: var(--yj-border-width) solid var(--yj-color-border-subtle); }
.extensions-page__tabs { flex-shrink: 0; }
.extensions-page__search { width: min(100%, calc(var(--yj-space-16) * 5)); }
.extensions-page__panel { flex: 1; min-height: 0; overflow-y: auto; }
</style>
