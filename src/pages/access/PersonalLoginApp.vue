<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch, type App as VueApp } from "vue";
import { personalLogoutEvent } from "../../authorization/personal-logout";
import { createPinia } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import { createApp } from "vue";
import { bindPersonalWorkspace, clearPersonalWorkspace, workspaceStorage } from "../../authorization/personal-workspace";
import type { components } from "../../api/generated/personal-accounts.gen";

type Workspace = components["schemas"]["PersonalWorkspace"];
type Preview = {run:string;opening:number;staged_rows:number;source_net:number;published:number;actual_balance:number;imported_first_page:number;head:string};
const preview=ref<Preview|null>(null);
const previewValue=ref<HTMLElement|null>(null);
const points=(amount:number)=>(amount/100).toLocaleString("zh-CN",{minimumFractionDigits:2,maximumFractionDigits:2});
const phase = ref<"preview"|"login" | "waiting" | "opening" | "recover" | "ready" | "closing">("login");
const note = ref("");
const qualifyEnabled = ref(false);
const accountCandidate = import.meta.env.VITE_YIJIE_ACCOUNT_CANDIDATE === "true";
const binding = ref<"available" | "pending" | "done" | "failed">("available");
const business = ref<HTMLElement | null>(null);
const mounted = shallowRef<VueApp | null>(null);
let generation = 0;
let freshlyVerified = false;
let logoutPending = false;

async function openWorkspace(epoch: number) {
  phase.value = "opening";
  const workspace = await invoke<Workspace>("personal_open_workspace", {selected: null});
  if (epoch !== generation) return;
  if (!workspace.user_id || !workspace.tenant_id) throw Error("invalid workspace");
  bindPersonalWorkspace(workspace.user_id, workspace.tenant_id);
  const observed=await invoke<Preview|null>("personal_read_transfer_preview");
  if (observed && epoch===generation) {
    preview.value=observed;phase.value="preview";await nextTick();
    if (!previewValue.value?.isConnected || previewValue.value.getBoundingClientRect().width<=0 ||
        previewValue.value.textContent!==points(observed.published)) throw Error("preview unavailable");
    await invoke("personal_acknowledge_transfer_preview",{run:observed.run,displayed:observed.published});
    while (epoch===generation) {
      const decision=await invoke<string>("personal_transfer_decision");
      if (decision==="continue") break;
      if (decision==="apply") {phase.value="opening";note.value="正在接收已核准的资料…";await invoke("personal_apply_approved_migration");break;}
      await new Promise(resolve=>setTimeout(resolve,700));
    }
    if(epoch!==generation)return;
    preview.value=null;phase.value="opening";
  }
  const prefs=await invoke<Record<string,string>|null>("personal_migration_preferences");
  if (prefs) {
    const allowed: Record<string, readonly string[]> = {
      "yijie.desktop.ui.sidebar.v1": ["expanded","collapsed"],
      "yijie.desktop.ui.theme.v1": ["auto","light","dark"],
      "yijie.desktop.ui.workflow-create-guide.v1": ["seen"],
    };
    for (const [key,value] of Object.entries(prefs)) {
      if (!Object.prototype.hasOwnProperty.call(allowed,key) || !allowed[key]?.includes(value)) throw Error("invalid account preference");
      const storage=key==="yijie.desktop.ui.theme.v1" ? window.localStorage : workspaceStorage(window.localStorage);
      if (storage.getItem(key)===null) storage.setItem(key,value);
    }
    await invoke("personal_finish_migration");
  }
  if (epoch !== generation) return;

  if (observed || prefs) await invoke("personal_resume_workspace_tasks");
  const [{default: App}, {router}, {usePermissionStore}] = await Promise.all([
    import("../../App.vue"), import("../../router"), import("../../stores/permission.store"),
  ]);
  if (epoch !== generation || !business.value) return;
  const pinia = createPinia();
  const permissions = usePermissionStore(pinia);
  await permissions.ensureInitialized();
  if (epoch !== generation) return;
  if (permissions.phase === "tenant-selection-required") {
    await permissions.selectTenant(workspace.tenant_id);
  }
  if (!permissions.isReady || permissions.selectedTenantId !== workspace.tenant_id ||
      !permissions.hasCapability("task.create") || epoch !== generation) throw Error("workspace unavailable");
  const app = createApp(App).use(pinia).use(router);
  await router.replace("/chat");
  await router.isReady();
  if (epoch !== generation) return;
  app.mount(business.value); mounted.value=app; phase.value = "ready";
}

function workspaceMessage(error: unknown) {
  if (typeof error === "object" && error !== null && "code" in error && error.code === "native_auth_handover_pending") {
    return "你的资料正在交接。交接准备完成后，点击重试打开工作空间。";
  }
  return "个人工作空间暂时无法打开。";
}

async function begin() {
  if (phase.value === "waiting" || phase.value === "opening" || phase.value === "closing" || phase.value === "ready") return;
  const epoch = ++generation; freshlyVerified = false;
  phase.value = "waiting"; note.value = "请在系统浏览器中验证手机号。";
  try {
    await invoke("personal_login");
    if (epoch !== generation) return;
    freshlyVerified = true;
    await openWorkspace(epoch);
  } catch (error) {
    if (epoch === generation) {
      phase.value = freshlyVerified ? "recover" : "login";
      note.value = freshlyVerified ? workspaceMessage(error) : "登录尚未完成，请重新打开登录页。";
    }
  }
}
async function retryWorkspace() {
  const epoch = generation;
  try { await openWorkspace(epoch); }
  catch (error) {
    if (epoch === generation) { phase.value = "recover"; note.value = workspaceMessage(error); }
  }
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
  try {
    const next = await invoke<string | null>("personal_qualify_binding", { renderedPostingId: null });
    binding.value="done";
    if (next === "ledger_ready") window.dispatchEvent(new Event("yijie:observe-credit-history"));
  }
  catch { binding.value="failed"; }
}
watch([qualifyEnabled, phase], ([enabled, current]) => {
  if (accountCandidate && enabled && current === "ready") void qualifyHost();
}, { flush: "post" });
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
  <main v-if="phase==='preview' && preview" class="personal-login">
    <section aria-labelledby="preview-title">
      <h1 id="preview-title">隔离迁移演练</h1>
      <p>原账净额 {{ points(preview.source_net) }} 积分，共 {{ preview.imported_first_page }} 笔流水。</p>
      <p>演练期初 {{ points(preview.opening) }}，转入后 <strong ref="previewValue">{{ points(preview.published) }}</strong> 积分。</p>
      <p>你的真实可用余额为 {{ points(preview.actual_balance) }} 积分。</p>
      <p role="status">正在等待负责人确认数据交接。</p>
    </section>
  </main>
  <main v-else-if="phase !== 'ready'" class="personal-login">
    <section aria-labelledby="personal-heading">
      <h1 id="personal-heading">登录易界</h1>
      <p role="status" aria-live="polite">{{ phase === "opening" ? "正在打开个人工作空间…" : note }}</p>
      <template v-if="phase === 'recover'">
        <button type="button" @click="retryWorkspace()">重试打开工作空间</button>
        <button type="button" @click="logout">切换账号</button>
      </template>
      <button v-if="phase === 'closing'" type="button" @click="logout">重试退出</button>
      <button v-if="phase === 'login'" type="button" @click="begin">重新打开登录页</button>
      <button v-if="phase === 'waiting' || phase === 'opening'" type="button" @click="cancel">取消</button>
    </section>
  </main>
  <aside v-if="qualifyEnabled && phase === 'ready'" class="personal-qualify"><button type="button" :disabled="binding === 'pending' || binding === 'done'" @click="qualifyHost">{{ accountCandidate ? "核验账号登录" : "验证 Host 绑定" }}</button><span role="status">{{ binding === "done" ? "核验完成" : binding === "failed" ? "核验未完成，可重试" : "" }}</span></aside>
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
