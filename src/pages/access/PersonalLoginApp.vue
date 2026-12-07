<script setup lang="ts">
import { createApp, h, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch, type App as VueApp } from "vue";
import { personalPageReloadEvent } from "../../authorization/personal-profile";
import { personalLogoutEvent } from "../../authorization/personal-logout";
import { createPinia, disposePinia, type Pinia } from "pinia";
import { Channel, invoke } from "@tauri-apps/api/core";
import { bindPersonalWorkspace, clearPersonalWorkspace, workspaceStorage } from "../../authorization/personal-workspace";
import type { components } from "../../api/generated/personal-accounts.gen";
import PersonalLoginGuide, { type LoginGuidePhase } from "./PersonalLoginGuide.vue";

type Workspace = components["schemas"]["PersonalWorkspace"];
type WorkspacePermissions = ReturnType<typeof import("../../stores/permission.store").usePermissionStore>;
const expiredSessionMessage = "登录已过期，正在返回登录页…";
type Preview = {run:string;opening:number;staged_rows:number;source_net:number;published:number;actual_balance:number;imported_first_page:number;head:string};
const preview=ref<Preview|null>(null);
const previewValue=ref<HTMLElement|null>(null);
const points=(amount:number)=>(amount/100).toLocaleString("zh-CN",{minimumFractionDigits:2,maximumFractionDigits:2});
const phase = ref<LoginGuidePhase | "preview" | "ready">("restoring");
const note = ref("");
const linkAttempt = ref<number | null>(null);
const copying = ref(false);
const qualifyEnabled = ref(false);
const accountCandidate = import.meta.env.VITE_YIJIE_ACCOUNT_CANDIDATE === "true";
const binding = ref<"available" | "pending" | "done" | "failed">("available");
const business = ref<HTMLElement | null>(null);
const mounted = shallowRef<VueApp | null>(null);
const workspaceAccess = shallowRef<{ pinia: Pinia; permissions: WorkspacePermissions } | null>(null);
let generation = 0;
let verifiedNickname: string | null = null;

function clearAccount() {
  verifiedNickname = null;
  clearPersonalWorkspace();
}

function unmountWorkspace() {
  const access = workspaceAccess.value;
  workspaceAccess.value = null;
  mounted.value?.unmount();
  mounted.value = null;
  if (access) disposePinia(access.pinia);
}

async function openWorkspace(epoch: number) {
  phase.value = "opening";
  const workspace = await invoke<Workspace>("personal_open_workspace", {selected: null});
  if (epoch !== generation) return;
  if (!workspace.user_id || !workspace.tenant_id) throw Error("invalid workspace");
  bindPersonalWorkspace(workspace.user_id, workspace.tenant_id, verifiedNickname);
  const observed=await invoke<Preview|null>("personal_read_transfer_preview");
  if (epoch !== generation) return;
  if (observed) {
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
  if (epoch !== generation) return;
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
  workspaceAccess.value = { pinia, permissions };
  if (epoch !== generation) return;
  await permissions.ensureInitialized();
  if (epoch !== generation) return;
  if (permissions.phase === "tenant-selection-required") {
    await permissions.selectTenant(workspace.tenant_id);
  }
  if (epoch !== generation) return;
  const canOpen = () => permissions.isReady && permissions.selectedTenantId === workspace.tenant_id &&
    permissions.hasCapability("task.create");
  if (!canOpen()) throw Error("workspace unavailable");
  // Own the router throughout navigation. Business components mount only after the final access check.
  const app = createApp(() => phase.value === "ready" ? h(App) : null).use(pinia).use(router);
  app.mount(business.value);
  mounted.value = app;
  await router.replace("/chat");
  if (epoch !== generation) return;
  await router.isReady();
  if (epoch !== generation) return;
  if (!canOpen()) throw Error("workspace unavailable");
  phase.value = "ready";
}

function workspaceMessage(error: unknown) {
  if (typeof error === "object" && error !== null && "code" in error && error.code === "native_auth_handover_pending") {
    return "你的资料正在交接。交接准备完成后，点击重试打开工作空间。";
  }
  return "个人工作空间暂时无法打开。";
}

function showWorkspaceRecovery(error?: unknown) {
  ++generation;
  unmountWorkspace();
  clearPersonalWorkspace();
  phase.value = "recover";
  note.value = workspaceMessage(error);
}

watch(() => workspaceAccess.value?.permissions.phase, status => {
  if (!status) return;
  if (status === "unauthorized") {
    void closeSession(expiredSessionMessage);
  } else if (phase.value === "ready" && !workspaceAccess.value?.permissions.isReady &&
             status !== "loading" && status !== "discovering") {
    showWorkspaceRecovery();
  }
}, { flush: "sync" });

async function openVerifiedWorkspace(epoch: number) {
  try {
    await openWorkspace(epoch);
  } catch (error) {
    if (epoch !== generation) return;
    const code = (error as { code?: string } | null)?.code;
    if (code === "native_auth_signed_out" || code === "native_auth_session_expired") {
      await closeSession(expiredSessionMessage);
      return;
    }
    showWorkspaceRecovery(error);
  }
}

async function restoreSession() {
  const epoch = ++generation;
  phase.value = "restoring";
  note.value = "";
  try {
    const session = await invoke<{ nickname: string | null } | null>("personal_restore_session");
    if (epoch !== generation) return;
    if (session === null) {
      phase.value = "login";
      return;
    }
    verifiedNickname = session.nickname;
    await openVerifiedWorkspace(epoch);
  } catch (error) {
    if (epoch !== generation) return;
    // An already running development build can receive the new page before its native restart.
    if (error === "Command personal_restore_session not found") {
      phase.value = "login";
      return;
    }
    phase.value = "restore-failed";
    note.value = (error as { code?: string } | null)?.code === "native_auth_secure_storage_unavailable"
      ? "登录钥匙串暂不可用。请解锁后重试。"
      : "暂时无法恢复登录。请确认账号服务可用后重试。";
  }
}

async function begin() {
  if (phase.value !== "login") return;
  const epoch = ++generation;
  linkAttempt.value = null;
  copying.value = false;
  note.value = "";
  phase.value = "waiting";
  try {
    const onLinkReady = new Channel<number>();
    onLinkReady.onmessage = (attempt) => {
      if (epoch === generation && phase.value === "waiting") linkAttempt.value = attempt;
    };
    const nickname = await invoke<string | null>("personal_login", { onLinkReady, includeNickname: true });
    if (epoch !== generation) return;
    verifiedNickname = nickname;
    linkAttempt.value = null;
    note.value = "";
    await openVerifiedWorkspace(epoch);
  } catch (error) {
    if (epoch === generation) {
      linkAttempt.value = null;
      phase.value = "login";
      const code = (error as {code?: string} | null)?.code;
      note.value = code === "native_auth_login_cancelled" ? "已取消本次登录。"
        : code === "native_auth_session_expired" ? "登录链接已过期，请重新登录。"
        : "登录尚未完成，请点击登录重新打开浏览器。";
    }
  }
}
async function copyLoginLink() {
  const attempt = linkAttempt.value;
  if (phase.value !== "waiting" || attempt === null || copying.value) return;
  copying.value = true;
  try {
    await invoke("personal_copy_login_link", { attempt });
    if (linkAttempt.value === attempt) note.value = "登录链接已复制，可粘贴到本机浏览器。";
  } catch {
    if (linkAttempt.value === attempt) note.value = "复制失败，请重新复制或重新发起登录。";
  } finally {
    if (linkAttempt.value === attempt) copying.value = false;
  }
}
async function retryWorkspace() {
  if (phase.value === "restore-failed") return restoreSession();
  if (phase.value !== "recover") return;
  note.value = "";
  await openVerifiedWorkspace(generation);
}
async function cancel(restart = false) {
  if (phase.value !== "waiting") return;
  const epoch = ++generation;
  clearAccount();
  linkAttempt.value = null;
  copying.value = false;
  phase.value = "resetting";
  note.value = "";
  try { await invoke("personal_cancel_login"); }
  catch { if (epoch === generation) await logout(); return; }
  if (epoch !== generation) return;
  phase.value = "login";
  if (restart) await begin();
  else note.value = "已取消本次登录。";
}
async function qualifyHost() {
  if (phase.value!=="ready" || binding.value==="pending" || binding.value==="done") return;
  const epoch = generation;
  binding.value="pending";
  try {
    const next = await invoke<string | null>("personal_qualify_binding", { renderedPostingId: null });
    if (epoch !== generation) return;
    binding.value="done";
    if (next === "ledger_ready") window.dispatchEvent(new Event("yijie:observe-credit-history"));
  }
  catch { if (epoch === generation) binding.value="failed"; }
}
watch([qualifyEnabled, phase], ([enabled, current]) => {
  if (accountCandidate && enabled && current === "ready") void qualifyHost();
}, { flush: "post" });
function logout() {
  return closeSession("正在安全退出账号…");
}

async function closeSession(message: string) {
  if (phase.value === "closing" || phase.value === "login") return;
  const epoch = ++generation;
  phase.value = "closing";
  note.value = message;
  unmountWorkspace();
  clearAccount();
  linkAttempt.value = null;
  copying.value = false;
  preview.value = null;
  binding.value = "available";
  try {
    await invoke("personal_logout");
  } catch {
    if (epoch !== generation) return;
    phase.value = "close-failed";
    note.value = "退出账号尚未完成。请检查网络和本机存储后重试。";
    return;
  }
  if (epoch !== generation) return;
  window.history.replaceState(null, "", "/login");
  note.value = "";
  phase.value = "login";
}

// Vue handles ordinary component updates. A full reload can discard the
// in-flight OIDC callback, the nested business app or an active task.
function protectActiveSession(event: Event) {
  if (phase.value !== "login") event.preventDefault();
}

onMounted(() => {
  if (import.meta.env.DEV) window.addEventListener(personalPageReloadEvent, protectActiveSession);
  window.addEventListener(personalLogoutEvent, logout);
  void invoke<boolean>("personal_qualification_enabled").then(value => {qualifyEnabled.value=value;}).catch(() => {});
  window.history.replaceState(null, "", "/login");
  void restoreSession();
});
onBeforeUnmount(() => {
  if (import.meta.env.DEV) window.removeEventListener(personalPageReloadEvent, protectActiveSession);
  ++generation;
  if (phase.value === "waiting") void invoke("personal_cancel_login").catch(() => {});
  unmountWorkspace();
  clearAccount();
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
  <PersonalLoginGuide
    v-else-if="phase !== 'ready' && phase !== 'preview'"
    :phase="phase" :note="note" :can-copy="linkAttempt !== null && !copying"
    @login="begin" @copy="copyLoginLink" @restart="cancel(true)" @cancel="cancel()"
    @retry-workspace="retryWorkspace" @logout="logout"
  />
  <aside v-if="qualifyEnabled && phase === 'ready'" class="personal-qualify"><button type="button" :disabled="binding === 'pending' || binding === 'done'" @click="qualifyHost">{{ accountCandidate ? "核验账号登录" : "验证 Host 绑定" }}</button><span role="status">{{ binding === "done" ? "核验完成" : binding === "failed" ? "核验未完成，可重试" : "" }}</span></aside>
  <div ref="business" v-show="phase === 'ready'" class="personal-business" />
</template>
<style scoped>
.personal-login { min-height: 100vh; display: grid; place-items: center; color: var(--yj-color-text-primary); background: var(--yj-color-bg-app, Canvas); }
.personal-login section { max-width: 32rem; padding: 3rem; }
.personal-login h1 { font-size: 2rem; }
.personal-login p { margin: 1rem 0 1.6rem; }
.personal-business { height: 100vh; }
.personal-qualify { position: fixed; right: 1rem; bottom: .5rem; z-index: 100; display: flex; align-items: center; gap: .5rem; }
</style>
