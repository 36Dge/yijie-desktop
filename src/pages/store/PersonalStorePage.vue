<script setup lang="ts">
import { useRouter } from "vue-router";
import { usePermissionStore } from "../../stores/permission.store";
import StorePage from "./StorePage.vue";
import YjIcon from "../../components/yijie/YjIcon.vue";

const router = useRouter();
const permissions = usePermissionStore();
</script>

<template>
  <StorePage example>
    <template #connections>
      <button v-if="permissions.hasCapability('connector.read')" class="sd-button" @click="router.push('/connectors')">
        <YjIcon name="connector" size="sm" />管理店铺连接
      </button>
    </template>
  </StorePage>
</template>
