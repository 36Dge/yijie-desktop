<script setup lang="ts">
import { defineAsyncComponent, ref } from "vue";
import { NButton } from "naive-ui";
import { useRouter } from "vue-router";
import YjPage from "../../components/yijie/YjPage.vue";
import YjPageHeader from "../../components/yijie/YjPageHeader.vue";
import { usePermissionStore } from "../../stores/permission.store";

const router = useRouter();
const permissions = usePermissionStore();
const example = ref(false);
const StoreExample = defineAsyncComponent(() => import("./StorePage.vue"));
</script>

<template>
  <template v-if="example">
    <NButton size="small" @click="example = false">返回我的店铺</NButton>
    <StoreExample example />
  </template>
  <YjPage v-else>
    <YjPageHeader title="我的店铺" description="管理当前账号的店铺连接与经营数据。" />
    <section class="personal-store" aria-labelledby="store-connections">
      <h2 id="store-connections">店铺连接</h2>
      <p>在连接器中授权商户后，即可使用该商户支持的经营工具。</p>
      <div class="personal-store-actions">
        <NButton v-if="permissions.hasCapability('connector.read')" type="primary" @click="router.push('/connectors')">管理店铺连接</NButton>
        <NButton @click="example = true">查看经营示例</NButton>
      </div>
    </section>
  </YjPage>
</template>

<style scoped>
.personal-store { display: grid; justify-items: start; gap: var(--yj-space-3); margin-block-start: var(--yj-space-8); }
.personal-store h2, .personal-store p { margin: 0; }
.personal-store p { color: var(--yj-color-text-secondary); }
.personal-store-actions { display: flex; flex-wrap: wrap; gap: var(--yj-space-2); }
</style>
