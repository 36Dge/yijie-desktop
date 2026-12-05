<script lang="ts">
export type LoginGuidePhase = "restoring" | "restore-failed" | "login" | "waiting" | "resetting" | "opening" | "recover" | "closing" | "close-failed";
</script>

<script setup lang="ts">
import { defineAsyncComponent, onScopeDispose, ref, watch } from "vue";
import mascot from "../../assets/mascot/otter-awake.webp";
import { useThemeStore } from "../../stores/theme.store";
import "../../styles/variables.css";

const props = defineProps<{ phase: LoginGuidePhase; note: string; canCopy: boolean }>();
defineEmits<{ login: []; copy: []; restart: []; cancel: []; retryWorkspace: []; logout: [] }>();
const YjLogoutDialog = defineAsyncComponent(() => import("../../components/yijie/YjLogoutDialog.vue"));
const confirmSwitch = ref(false);

const theme = useThemeStore();
const disconnect = theme.connect();
watch(() => theme.appearance, value => { document.documentElement.dataset.theme = value; }, { immediate: true });
onScopeDispose(disconnect);

const loginButton = ref<HTMLButtonElement | null>(null);
function focusLogin() { loginButton.value?.focus({ preventScroll: true }); }
watch(() => props.phase, phase => {
  confirmSwitch.value = false;
  if (phase === "login") focusLogin();
}, { flush: "post" });
</script>

<template>
  <main class="guide" aria-labelledby="personal-heading">
    <div data-tauri-drag-region class="titlebar" aria-hidden="true"></div>
    <section class="guide-content">
      <img class="mascot" :src="mascot" width="1070" height="594" alt="易界水獭" draggable="false" />
      <h1 id="personal-heading">欢迎来到易界 AI</h1>
      <button v-if="phase === 'login'" ref="loginButton" type="button" class="primary login-button" @click="$emit('login')">登录</button>
      <template v-else-if="phase === 'waiting'">
        <button class="primary login-button" type="button" disabled><span class="spinner" aria-hidden="true"></span>登录中…</button>
        <div class="browser-help">
          <h2>没有自动打开浏览器？</h2>
          <p>复制登录链接，在这台电脑的浏览器中完成验证。</p>
          <div class="actions">
            <button type="button" class="secondary" :disabled="!canCopy" @click="$emit('copy')">复制登录链接</button>
            <button type="button" class="secondary" @click="$emit('restart')">重新发起登录</button>
          </div>
          <button type="button" class="text-button cancel" @click="$emit('cancel')">取消登录</button>
        </div>
      </template>
      <template v-else-if="phase === 'recover' || phase === 'restore-failed'">
        <button type="button" class="primary" @click="$emit('retryWorkspace')">{{ phase === 'restore-failed' ? '重试恢复登录' : '重试打开工作空间' }}</button>
        <button type="button" class="text-button cancel" aria-haspopup="dialog" @click="confirmSwitch = true">切换账号</button>
        <YjLogoutDialog v-model:show="confirmSwitch" description="退出本次登录后，可以使用其他账号打开工作空间。" @confirm="$emit('logout')" />
      </template>
      <button v-else-if="phase === 'close-failed'" type="button" class="secondary" @click="$emit('logout')">重试退出</button>
      <p class="notice" :class="{ 'notice--opening': phase === 'opening' }" role="status">
        <template v-if="note">{{ note }}</template>
        <span v-else-if="phase === 'waiting'" class="sr-only">请在浏览器中完成手机号验证。</span>
        <template v-else-if="phase === 'restoring'">正在恢复登录…</template>
        <template v-else-if="phase === 'opening'">正在打开个人工作空间…</template>
        <template v-else-if="phase === 'resetting'">正在结束本次登录…</template>
      </p>
    </section>
    <footer>
      <span class="policy-label" @pointerdown.left.prevent>隐私政策</span>
      <span class="divider" aria-hidden="true"></span>
      <span class="policy-label" @pointerdown.left.prevent>服务条款</span>
    </footer>
  </main>
</template>

<style scoped>
.guide {
  min-height: 100vh;
  min-height: 100dvh;
  display: grid;
  grid-template-rows: var(--yj-layout-titlebar-height) 1fr auto;
  background: var(--yj-color-bg-page);
  color: var(--yj-color-text-primary);
  font-family: var(--yj-font-family-chat);
}
.titlebar { width: 100%; }
.guide-content {
  align-self: center;
  justify-self: center;
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: var(--yj-space-6);
  text-align: center;
}
.mascot { display: block; width: min(260px, 65vw); height: auto; }
h1 {
  margin: var(--yj-space-6) 0 var(--yj-space-8);
  font-size: var(--yj-font-size-display);
  line-height: 1.25;
  font-weight: var(--yj-font-weight-semibold);
}
button { border: 0; color: inherit; font: inherit; }
button:focus-visible { outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring); outline-offset: 3px; }
.primary, .secondary {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--yj-radius-full);
  font-size: var(--yj-font-size-body);
  font-weight: var(--yj-font-weight-semibold);
}
.primary {
  min-width: 180px;
  min-height: var(--yj-control-height-lg);
  padding: var(--yj-space-2) var(--yj-space-6);
  gap: var(--yj-space-2);
  color: var(--yj-color-on-brand);
  background: var(--yj-color-brand-primary);
}
.login-button { min-height: calc(var(--yj-control-height-md) + 2px); }
.login-button:disabled, .browser-help .secondary { font-weight: var(--yj-font-weight-regular); }
.primary:hover:enabled { background: var(--yj-color-brand-hover); }
.primary:active:enabled { background: var(--yj-color-brand-active); }
.primary:disabled, .secondary { background: var(--yj-color-control-track); color: var(--yj-color-text-primary); }
button:disabled { cursor: default; }
.secondary { min-height: 32px; padding: var(--yj-space-1) var(--yj-space-4); }
.secondary:hover:enabled { background: var(--yj-color-control-pressed); color: var(--yj-color-text-primary); }
.secondary:disabled { color: var(--yj-color-text-disabled); }
.spinner {
  width: 14px;
  height: 14px;
  border: 2px solid currentColor;
  border-right-color: transparent;
  border-radius: 50%;
}
@media (prefers-reduced-motion: no-preference) { .spinner { animation: spin .9s linear infinite; } }
@keyframes spin { to { transform: rotate(360deg); } }
.browser-help { margin-top: var(--yj-space-8); }
h2 { margin: 0; font-size: var(--yj-font-size-card-title); font-weight: var(--yj-font-weight-semibold); }
.browser-help p, .notice {
  color: var(--yj-color-text-secondary);
  font-size: var(--yj-font-size-body);
  line-height: 1.6;
}
.browser-help p { margin: var(--yj-space-2) 0 var(--yj-space-3); }
.actions, footer { display: flex; align-items: center; justify-content: center; gap: var(--yj-space-2); flex-wrap: wrap; }
.text-button, .policy-label {
  padding: var(--yj-space-1);
  background: transparent;
  color: var(--yj-color-text-secondary);
  font-size: var(--yj-font-size-caption);
}
.text-button:hover { color: var(--yj-color-text-primary); text-decoration: underline; }
.policy-label {
  -webkit-user-select: none;
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}
@media (hover: hover) {
  .policy-label:hover { color: var(--yj-color-text-primary); text-decoration: underline; cursor: pointer; }
}
.cancel { margin-top: var(--yj-space-3); }
.notice { max-width: 32em; margin: var(--yj-space-4) 0 0; }
.notice--opening { margin-block: var(--yj-space-1) var(--yj-space-3); }
.notice:empty { display: none; }
.sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
footer { padding: var(--yj-space-2) var(--yj-space-4) clamp(18px, 6vh, 56px); }
.divider { height: 12px; border-inline-start: 1px solid var(--yj-color-border-strong); }
</style>
