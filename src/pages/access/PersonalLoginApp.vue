<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, shallowRef, type App as VueApp } from "vue";
import { personalLogoutEvent } from "../../authorization/personal-logout";
import { createPinia } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import { createApp } from "vue";
import { bindPersonalWorkspace, clearPersonalWorkspace } from "../../authorization/personal-workspace";
import type { components } from "../../api/generated/personal-accounts.gen";

type Workspace = components["schemas"]["PersonalWorkspace"];
const phase = ref<"login" | "waiting" | "opening" | "recover" | "ready" | "closing">("login");
const note = ref("");
const qualifyEnabled = ref(false);
const binding = ref<"available" | "pending" | "done" | "failed">("available");
const choices = ref<ReadonlyArray<{tenant_id: string; display_name: string}>>([]);
const business = ref<HTMLElement | null>(null);
const mounted = shallowRef<VueApp | null>(null);
let generation = 0;
let freshlyVerified = false;
let logoutPending = false;

async function openWorkspace(epoch: number, selected?: string) {
  phase.value = "opening";
  const workspace = await invoke<Workspace>("personal_open_workspace", {selected: selected ?? null});
  if (epoch !== generation) return;
  if (!workspace.user_id || !workspace.tenant_id) throw Error("invalid workspace");
  bindPersonalWorkspace(workspace.user_id, workspace.tenant_id);
  const [{default: App}, {router}, {usePermissionStore}] = await Promise.all([
    import("../../App.vue"), import("../../router"), import("../../stores/permission.store"),
  ]);
  if (epoch !== generation || !business.value) return;
  const pinia = createPinia();
  const permissions = usePermissionStore(pinia);
  await permissions.ensureInitialized();
  if (permissions.phase === "tenant-selection-required") {
    if (selected !== workspace.tenant_id) throw Error("selection required");
    await permissions.selectTenant(selected);
  }
  if (!permissions.isReady || permissions.selectedTenantId !== workspace.tenant_id ||
      !permissions.hasCapability("task.create") || epoch !== generation) throw Error("workspace unavailable");
  const app = createApp(App).use(pinia).use(router);
  await router.replace("/chat");
  await router.isReady();
  if (epoch !== generation) return;
  app.mount(business.value); mounted.value=app; phase.value = "ready";
}

async function begin() {
  const epoch = ++generation; freshlyVerified = false; choices.value = [];
  phase.value = "waiting"; note.value = "请在系统浏览器中验证手机号。";
  try {
    await invoke("personal_login");
    if (epoch !== generation) return;
    freshlyVerified = true;
    await openWorkspace(epoch);
  } catch {
    if (epoch === generation) {
      if (freshlyVerified) {
        try {
          const list = await invoke<{body:{tenants:{tenant_id:string;display_name:string}[]}}>("list_my_tenants");
          if (epoch !== generation) return;
          choices.value = list.body.tenants.length > 1 ? list.body.tenants : [];
        } catch { /* recovery is still available */ }
      }
      phase.value = freshlyVerified ? "recover" : "login";
      note.value = freshlyVerified ? "个人工作空间暂时无法打开。" : "登录尚未完成，请重新打开登录页。";
    }
  }
}
async function retryWorkspace(selected?: string) {
  try { await openWorkspace(generation, selected); }
  catch { phase.value = "recover"; note.value = "暂时无法打开个人工作空间。"; }
}
async function cancel() {
  ++generation; freshlyVerified=false;
  try { await invoke("personal_cancel_login"); }
  catch { await logout(); return; }
  phase.value = "login"; note.value = "已取消本次登录。";
}
async function qualifyHost() {
  if (phase.value!=="ready" || binding.value==="pending" || binding.value==="done") return;
  binding.value="pending";
  try { await invoke("personal_qualify_binding"); binding.value="done"; }
  catch { binding.value="failed"; }
}
async function logout() {
  if (logoutPending) return;
  logoutPending = true;
  ++generation;
  clearPersonalWorkspace();
  phase.value="closing";
  note.value="正在安全退出账号…";
  mounted.value?.unmount();
  mounted.value=null;
  try { await invoke("personal_logout"); }
  catch { note.value="本机已锁定，退出尚未完成。请检查网络与钥匙串后重试。"; }
  finally { logoutPending = false; }
}

onMounted(() => {
  window.addEventListener(personalLogoutEvent, logout);
  void invoke<boolean>("personal_qualification_enabled").then(value => {qualifyEnabled.value=value;});
  window.history.replaceState(null, "", "/login");
  void begin();
});
onBeforeUnmount(() => {
  ++generation;
  clearPersonalWorkspace();
  mounted.value?.unmount();
  window.removeEventListener(personalLogoutEvent, logout);
});
</script>

<template>
  <main v-if="phase !== 'ready'" class="personal-login">
    <section aria-labelledby="personal-heading">
      <h1 id="personal-heading">登录易界</h1>
      <p role="status" aria-live="polite">{{ phase === "opening" ? "正在打开个人工作空间…" : note }}</p>
      <template v-if="phase === 'recover'">
        <button v-for="item in choices" :key="item.tenant_id" type="button" @click="retryWorkspace(item.tenant_id)">{{ item.display_name }}</button>
        <button v-if="!choices.length" type="button" @click="retryWorkspace()">重试打开工作空间</button>
      </template>
      <button v-if="phase === 'closing'" type="button" @click="logout">重试退出</button>
      <button v-if="phase !== 'opening' && phase !== 'closing'" type="button" @click="begin">重新打开登录页</button>
      <button v-if="phase === 'waiting' || phase === 'opening'" type="button" @click="cancel">取消</button>
    </section>
  </main>
  <aside v-if="qualifyEnabled && phase === 'ready'" class="personal-qualify"><button type="button" :disabled="binding === 'pending' || binding === 'done'" @click="qualifyHost">验证 Host 绑定</button><span role="status">{{ binding === "done" ? "已确认绑定，未启动模型" : binding === "failed" ? "绑定未确认，可查询原操作" : "" }}</span></aside>
  <div ref="business" v-show="phase === 'ready'" class="personal-business" />
</template>
<style scoped>
.personal-login { min-height: 100vh; display: grid; place-items: center; color: var(--yj-color-text-primary); background: var(--yj-color-bg-app, Canvas); }
.personal-login section { max-width: 32rem; padding: 3rem; }
.personal-login h1 { font-size: 2rem; }
.personal-login p { margin: 1rem 0 1.6rem; }
.personal-login button { padding: .55rem 1rem; margin-right: .5rem; border: 1px solid currentColor; border-radius: .5rem; cursor: pointer; }
.personal-business { height: 100vh; }
.personal-qualify { position: fixed; right: 1rem; bottom: .5rem; z-index: 100; display: flex; align-items: center; gap: .5rem; }
</style>
