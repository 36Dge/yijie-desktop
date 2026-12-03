<script setup lang="ts">
import { computed, ref, shallowRef, useId } from "vue";
import { NButton, NModal, useMessage } from "naive-ui";
import { claimCredits, type CreditOverview } from "../../api/personal-credit-history";
import { formatCredits } from "../../api/turn-credits";
import { formatUsageTime } from "../../domain/credit-usage";
import accountOtter from "../../assets/mascot/otter-operator.webp";
import YjTooltip from "./YjTooltip.vue";

const props = defineProps<{ overview: CreditOverview | null; busy: boolean; error: string }>();
const emit = defineEmits<{ retry: [] }>();
const messages = useMessage();
const titleId = useId();
const claimOpen = ref(false);
const claim = shallowRef<{ account: CreditOverview; key: string }>();
const submitting = ref(false);
const claimError = ref("");
const cancelButton = ref<HTMLButtonElement>();
const rulePoints = (amount: number) => formatCredits(amount).replace(/\.00$/, "");
const unavailable = computed(() => {
  const account = claim.value?.account;
  if (!account) return "";
  const { threshold_hundredths, claimed_count, lifetime_limit } = account.allowance;
  if (claimed_count >= lifetime_limit) return `已达到每人累计 ${lifetime_limit} 次的申领上限。`;
  if (account.balanceHundredths >= threshold_hundredths) {
    return `当前余额为 ${formatCredits(account.balanceHundredths)} 积分，低于 ${rulePoints(threshold_hundredths)} 积分时可申领。`;
  }
  return "";
});

function openClaim() {
  if (!props.overview || submitting.value) return;
  claim.value = { account: props.overview, key: crypto.randomUUID() };
  claimError.value = "";
  claimOpen.value = true;
}

function closeClaim() {
  if (submitting.value) return;
  claimOpen.value = false;
  if (claimError.value) emit("retry");
}

async function confirmClaim() {
  const attempt = claim.value;
  if (!claimOpen.value || !attempt || unavailable.value || submitting.value) return;
  submitting.value = true;
  claimError.value = "";
  try {
    const receipt = await claimCredits(attempt.account, attempt.key);
    claimOpen.value = false;
    messages.success(`申领成功，${rulePoints(receipt.amount_hundredths)} 积分已到账`);
    emit("retry");
  } catch (cause) {
    const code = cause && typeof cause === "object" && "code" in cause ? cause.code : null;
    const reasons: Record<string, string> = {
      balance_not_eligible: `余额低于 ${rulePoints(attempt.account.allowance.threshold_hundredths)} 积分时才可申领。`,
      claim_limit_reached: "已达到累计申领上限。",
      claim_snapshot_changed: "账户积分已更新，请查看最新余额后重新确认。",
      native_auth_signed_out: "请重新登录后查看账户积分。",
      native_auth_session_expired: "登录已过期，请重新登录。",
      native_auth_tenant_invalid: "当前账号无法申领积分。",
    };
    const reason = typeof code === "string" ? reasons[code] : undefined;
    if (reason) {
      claimOpen.value = false;
      messages.warning(reason);
      emit("retry");
    } else {
      claimError.value = "暂时无法确认到账结果，可重试本次申领。";
    }
  } finally {
    submitting.value = false;
  }
}
</script>

<template>
  <div class="credit-overview">
    <section>
      <h3>账户积分</h3>
      <div class="overview-card balance-card" :aria-busy="busy">
        <dl v-if="overview" class="credit-metrics">
          <div class="balance">
            <dt>可用余额</dt>
            <dd><strong>{{ formatCredits(overview.balanceHundredths) }}</strong><span>积分</span></dd>
          </div>
          <div>
            <dt>累计消耗笔数</dt>
            <dd><strong>{{ overview.debitCount.toLocaleString('zh-CN') }}</strong><span>笔</span></dd>
          </div>
          <div>
            <dt>最近一笔消耗</dt>
            <template v-if="overview.latestDatedDebit">
              <dd><strong>{{ formatCredits(overview.latestDatedDebit.pointsHundredths) }}</strong><span>积分</span></dd>
              <dd class="debit-time"><time :datetime="overview.latestDatedDebit.at">{{ formatUsageTime(overview.latestDatedDebit.at) }}</time></dd>
            </template>
            <dd v-else class="metric-empty">{{ overview.debitCount ? '时间未记录' : '暂无消耗' }}</dd>
          </div>
        </dl>
        <div v-else-if="error" class="overview-state" role="alert">
          <span>{{ error }}</span><NButton size="small" @click="$emit('retry')">重试</NButton>
        </div>
        <div v-else class="overview-state" role="status">正在读取账户积分…</div>
      </div>
    </section>
    <section class="acquire-section">
      <h3>获取积分</h3>
      <div class="overview-card acquire-card">
        <img :src="accountOtter" alt="" draggable="false" />
        <template v-if="overview">
          <p>余额低于 {{ rulePoints(overview.allowance.threshold_hundredths) }} 积分时，每次可申领 {{ rulePoints(overview.allowance.amount_hundredths) }} 积分。</p>
          <p class="claim-count">已申领 {{ overview.allowance.claimed_count }} / {{ overview.allowance.lifetime_limit }} 次</p>
        </template>
        <div class="acquire-actions">
          <YjTooltip text="积分购买需要企业资质接通支付，您可以先申领积分">
            <span class="purchase-hint" role="group" aria-label="购买积分" aria-disabled="true" tabindex="0">
              <NButton type="primary" disabled>购买积分</NButton>
            </span>
          </YjTooltip>
          <button type="button" class="yj-control yj-control--regular claim-action" :disabled="!overview || busy" @click="openClaim">申领积分</button>
        </div>
      </div>
    </section>
  </div>
  <NModal :show="claimOpen" transform-origin="center" :mask-closable="!submitting" :close-on-esc="!submitting"
    @update:show="!$event && closeClaim()" @after-enter="cancelButton?.focus({ preventScroll: true })">
    <div v-if="claim" class="credit-claim-dialog" role="alertdialog" aria-modal="true" :aria-labelledby="titleId">
      <h2 :id="titleId">申领积分</h2>
      <p v-if="unavailable">{{ unavailable }}</p>
      <p v-else>确认申领 {{ rulePoints(claim.account.allowance.amount_hundredths) }} 积分？积分将直接计入当前账户。</p>
      <p class="claim-count">已申领 {{ claim.account.allowance.claimed_count }} / {{ claim.account.allowance.lifetime_limit }} 次</p>
      <p v-if="claimError" role="alert">{{ claimError }}</p>
      <div class="confirm-actions">
        <button ref="cancelButton" type="button" class="yj-control yj-control--regular cancel-claim" :disabled="submitting" @click="closeClaim">取消</button>
        <button type="button" class="yj-control yj-control--regular claim-action" :disabled="!!unavailable || submitting" @click="confirmClaim">
          {{ submitting ? '申领中…' : claimError ? '重试申领' : '确认申领' }}
        </button>
      </div>
    </div>
  </NModal>
</template>

<style scoped>
.credit-overview {
  min-height: 0;
  overflow: auto;
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: var(--yj-space-6);
}
.credit-overview h3 {
  margin: 0 0 var(--yj-space-3);
  font-size: var(--yj-font-size-card-title);
  font-weight: var(--yj-font-weight-semibold);
}
.overview-card {
  padding: var(--yj-space-5) var(--yj-space-6);
  border-radius: var(--yj-radius-lg);
  background: var(--yj-color-bg-nav);
}
.balance-card { display: grid; align-content: center; min-height: 7rem; box-sizing: border-box; }
.credit-metrics { display: flex; flex-wrap: wrap; align-items: baseline; gap: var(--yj-space-5); margin: 0; }
.credit-metrics > div { flex: 1 1 8rem; min-width: 0; }
.credit-metrics > .balance { flex: 2 1 14rem; }
.credit-metrics dt { color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-settings-status); }
.credit-metrics dd { display: flex; flex-wrap: wrap; align-items: baseline; gap: var(--yj-space-1); margin: var(--yj-space-1) 0 0; }
.credit-metrics strong {
  font-size: var(--yj-font-size-metric-md);
  font-weight: var(--yj-font-weight-semibold);
  font-variant-numeric: tabular-nums;
  overflow-wrap: anywhere;
}
.credit-metrics .balance strong { font-size: var(--yj-font-size-display); }
.credit-metrics dd span, .debit-time, .metric-empty { color: var(--yj-color-text-secondary); }
.debit-time { font-size: var(--yj-font-size-caption); font-variant-numeric: tabular-nums; }
.overview-state, .acquire-actions { display: flex; align-items: center; flex-wrap: wrap; gap: var(--yj-space-3); }
.overview-state { color: var(--yj-color-text-secondary); }
.acquire-section { display: flex; flex: 1 0 auto; flex-direction: column; }
.acquire-card { display: grid; flex: 1; justify-items: center; align-content: center; gap: var(--yj-space-3); padding-block: var(--yj-space-6); }
.acquire-card img { width: 6rem; height: auto; }
.acquire-card p { margin: 0; color: var(--yj-color-text-secondary); }
.acquire-actions { justify-content: center; }
.purchase-hint { display: inline-flex; border-radius: var(--yj-radius-md); cursor: not-allowed; }
.purchase-hint > :disabled { pointer-events: none; }
.claim-action {
  border: 0;
  background: var(--yj-color-brand-primary);
  color: var(--yj-color-on-brand);
  cursor: pointer;
}
.claim-action:hover:enabled { background: var(--yj-color-brand-hover); }
.claim-action:active:enabled { background: var(--yj-color-brand-active); }
.claim-action:disabled, .cancel-claim:disabled { cursor: default; color: var(--yj-color-text-disabled); background: var(--yj-color-bg-nav); }
.credit-claim-dialog {
  box-sizing: border-box;
  width: min(25rem, calc(var(--yj-ui-viewport-width, 100vw) - var(--yj-space-8)));
  padding: var(--yj-space-6);
  border-radius: var(--yj-radius-xl);
  background: var(--yj-color-bg-elevated);
  color: var(--yj-color-text-primary);
  box-shadow: var(--yj-shadow-modal);
}
.credit-claim-dialog h2 { margin: 0; font-size: var(--yj-font-size-section-title); }
.credit-claim-dialog p { margin: var(--yj-space-3) 0 0; }
.claim-count { color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-caption); }
.credit-claim-dialog [role=alert] { color: var(--yj-color-error); }
.confirm-actions { display: flex; justify-content: flex-end; gap: var(--yj-space-3); margin-top: var(--yj-space-6); }
.cancel-claim { border: var(--yj-border-width) solid var(--yj-color-border-default); background: transparent; color: inherit; cursor: pointer; }
.cancel-claim:hover:enabled { background: var(--yj-color-control-hover); }
.purchase-hint:focus-visible, .claim-action:focus-visible, .cancel-claim:focus-visible { outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring); outline-offset: 2px; }
</style>
