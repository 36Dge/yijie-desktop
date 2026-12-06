<script setup lang="ts">
import YjTooltip from "../../components/yijie/YjTooltip.vue";
import { documentPreviewClient } from "../../api/chat-document-preview-client";
import { messageFileLocationKey, messageFileActionKey, type LocateMessageFile } from "../../composables/useChatMessageLink";
import { provideWebSourceActions } from "../../composables/useWebSources";
import { useChatTurnTimingDetails } from "../../composables/useChatTurnTiming";
import { useChatTurnModels } from "../../composables/useChatTurnModels";
import { nativeCompletedAt } from "../../domain/chat-answer-actions";
import { completedTurnAnswer } from "../../domain/conversation-process";
import { traceIsLive } from "../../domain/conversation-activity-presentation";
import { dailyProductEnabled } from "../../authorization/local-profile";
import { personalLoginEnabled } from "../../authorization/personal-profile";
import ChatTurnCredits from "../../components/chat/ChatTurnCredits.vue";
import { formatCredits } from "../../api/turn-credits";
import { InsufficientPersonalCredits, PersonalSendAlreadyProcessed } from "../../api/personal-sends";
import ChatAnswerActions from "../../components/chat/ChatAnswerActions.vue";
import { liveAnswerArrivalKey } from "../../composables/useChatTextReveal";
import { computed, inject, provide, nextTick, onBeforeUnmount, onMounted, ref, shallowReactive, shallowRef, watch } from "vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { NCard, NModal } from "naive-ui";
import { onBeforeRouteLeave, onBeforeRouteUpdate, useRoute, useRouter, type RouteLocationNormalized } from "vue-router";
import ScheduledDraftPanel from "../../components/schedules/ScheduledDraftPanel.vue";
import { useScheduledDraft } from "../schedules/use-scheduled-draft";
import { queueScheduleDraftIntent, takeScheduleDraftIntent } from "../../domain/scheduled-draft-intent";
import { usePermissionStore } from "../../stores/permission.store";
import ChatPermissionControl from "../../components/chat/ChatPermissionControl.vue";
import ChatUserInput from "../../components/chat/ChatUserInput.vue";
import { useUserInput } from "../../composables/useUserInput";
import { userInputDraftScope } from "../../domain/user-input-draft-scope";
import { useContextWindow } from "../../composables/useContextWindow";
import type { ContextWindowSnapshot } from "../../api/context-window-client";
import { withContextWindowTimeline } from "../../domain/context-window-timeline";
import ChatContextWindow from "../../components/chat/ChatContextWindow.vue";
import RuntimeApprovalList from "../../components/chat/RuntimeApprovalList.vue";
import { useRuntimePermissions } from "../../composables/useRuntimePermissions";
import ChatModelControl from "../../components/chat/ChatModelControl.vue";
import { useChatModels } from "../../composables/useChatModels";
import ChatDeliveryControl from "../../components/chat/ChatDeliveryControl.vue";
import { useChatDelivery } from "../../composables/useChatDelivery";
import { chatModelsEnabled, kimiK31Candidate } from "../../api/chat-model-client";
import ChatComposer from "../../components/chat/ChatComposer.vue";
import ChatScrollToBottomButton from "../../components/chat/ChatScrollToBottomButton.vue";
import ChatAttachmentChip from "../../components/chat/ChatAttachmentChip.vue";
import ChatAttachmentImage from "../../components/chat/ChatAttachmentImage.vue";
import { useChatAttachmentPresentation } from "../../composables/useChatAttachmentPresentation";
import ChatShopControl from "../../components/chat/ChatShopControl.vue";
import ChatConnectorControl from "../../components/chat/ChatConnectorControl.vue";
import ChatSkillControl from "../../components/chat/ChatSkillControl.vue";
import ChatSkillNotice from "../../components/chat/ChatSkillNotice.vue";
import ChatExpertControl from "../../components/chat/ChatExpertControl.vue";
import { explicitExpertInvocation } from "../../domain/explicit-expert";
import { explicitSkillInvocation } from "../../domain/explicit-invocation";
import { useChatExpertPicker } from "../../composables/useChatExpertPicker";
import type { CatalogEntry } from "../../domain/experts-v2.generated";
import { skillMarketplaceUiEnabled } from "../../authorization/skill-marketplace-ui-config";
import { expertsUiEnabled } from "../../authorization/experts-ui-config";
import ChatExpertChip from "../../components/experts/ChatExpertChip.vue";
import { bindingTurnIntent, sameExpertTurnIntent, useChatExpertsStore, type ExpertTurnIntent } from "../../stores/chat-experts.store";
import { useExpertsStore } from "../../stores/experts.store";
import { useChatExpertsBinding } from "../../composables/useChatExpertsBinding";
import { useExpertsBinding } from "../../composables/useExpertsBinding";
import { ExpertClientError } from "../../api/expert-native-client";
import { expertErrorMessage } from "../../domain/expert-ui";
import ChatSubmissionNotice, { type SubmissionNotice } from "../../components/chat/ChatSubmissionNotice.vue";
import { skillNativeFailureMessage, useSkillStore } from "../../stores/skill.store";
import MarketChatActivity from "../../components/chat/MarketChatActivity.vue";
import { useMarketChat } from "../../composables/useMarketChat";
import { MarketChatError, marketChatErrorMessage } from "../../api/market-host-native-client";
import { marketConnectorsEnabled } from "../../api/market-connectors-client";
import { useMarketConnectorStore } from "../../stores/market-connectors.store";
import { useMarketConnectorBinding } from "../../composables/useMarketConnectorBinding";
import { useChatComposerDraftStore } from "../../stores/chat-composer-drafts.store";
import { type ConnectorChipView } from "../../domain/connector-ui";
import { useChatPageState } from "./chat-page-state";
import ChatWorkspaceControl from "../../components/chat/ChatWorkspaceControl.vue";
import { useChatWorkspaces } from "../../composables/useChatWorkspaces";
import ChatHomeOpening from "../../components/chat/ChatHomeOpening.vue";
import ChatHomeMascot from "../../components/chat/ChatHomeMascot.vue";
import type { ChatApprovalDecisionChange } from "../../components/chat/ChatCommandItem.vue";
import ChatDocumentWorkspace from "../../components/chat/ChatDocumentWorkspace.vue";
import { isSidebarFile } from "../../domain/conversation-file-preview";
import { createArtifactProjection, type ArtifactProjection } from "../../domain/chat-artifact";
import ChatArtifactList from "../../components/chat/ChatArtifactList.vue";
import ChatCopyAction from "../../components/chat/ChatCopyAction.vue";
import ChatReasoningDisclosure from "../../components/chat/ChatReasoningDisclosure.vue";
import ChatTimeline from "../../components/chat/ChatTimeline.vue";
import { conversationMessageItemId } from "../../api/chat-conversation-adapter";
import YjIcon from "../../components/yijie/YjIcon.vue";
import { useChatScroll } from "../../composables/useChatScroll";
import { presentMediaTimeline } from "../../domain/chat-media-presentation";
import type {
  ChatDraftTarget,
  ChatHistoryTurn,
  ChatReasoningItem,
} from "../../domain/chat-ipc";
import { ChatClientError } from "../../domain/chat-ipc";
import {
  CHAT_COMPOSER_DEFAULT_PROFILE,
  chatComposerDraftKey,
  chatComposerDraftValue,
  clearChatComposerDraft,
  updateChatComposerDraft,
} from "../../domain/chat-composer-draft";
import type {
  ChatComposerFocusSnapshot,
  ChatComposerHandle,
  ChatComposerSubmissionState,
} from "../../domain/chat-composer";
import {
  createConversationTimelineSelector,
  type ConversationTimelineArtifactReferenceContentBlock,
  type ConversationTimelineAttachmentReferenceContentBlock,
  type ConversationTimelineItemViewModel,
} from "../../domain/conversation-timeline";
import { measureChatRender } from "../../domain/chat-render-performance";
import { copyableTimelineItemText } from "../../domain/conversation-timeline-copy";
import { feat137ApprovalUiEnabled } from "../../authorization/feat137-approval-ui-config";
import { selectConversationTurn, type ConversationView } from "../../domain/conversation-view";
import {
  browserFrameProjectionScheduler,
  createFrameBatchedProjection,
} from "../../domain/frame-batched-projection";
import {
  cleanupNotice,
  errorNotice,
  readinessNotice,
  sortHistoryTurns,
  turnStatusLabel,
} from "../../domain/chat-ui";
import { useChatStore } from "../../stores/chat.store";
import { useChatReadingStore } from "../../stores/chat-reading.store";
import { useArtifactStore } from "../../stores/artifact.store";
import { chatArtifactNativeClient } from "../../api/chat-artifact-native-client";
import { chatArtifactVideoNativeClient } from "../../api/chat-artifact-video-native-client";
import { chatArtifactFileNativeClient } from "../../api/chat-artifact-file-native-client";
import { provideArtifactMediaCache } from "../../composables/chat-artifact-media-cache";
import { chatArtifactReportNativeClient } from "../../api/chat-artifact-report-native-client";
import { browserChatClipboardAdapter } from "../../api/chat-clipboard-adapter";

import { CHAT_AUTHORITY_RETRY_KEY } from "../../authorization/chat-authority-recovery";
import { locateChatTurn } from "../../domain/locate-chat-turn";
import { prepareSkillText, compileSelectedSkillRefs, namedSkillIssue, nativeSkillInputEnabled, selectedSkillIssue, skillInvocationToolNotice, skillSelectionIssue, type ChatSkillChip, type ChatSkillSuggestionCatalog } from "../../domain/chat-skills";
import { insertDraftSkill, type SkillPosition, type SkillSelectionRange } from "../../domain/chat-skill-placement";
import { rememberSubmittedSkillText } from "../../composables/chatSkillPositions";

const route = useRoute();
const router = useRouter();
const chatStore = useChatStore();
// Keep stable field identities so streaming text remains frame-batched even
// when the aggregate reading view changes.
const readingHistory = computed(() => chatStore.readingView.history);
provide(liveAnswerArrivalKey, (target, publicAnswer) => chatStore.takeLiveAnswerArrival(target, publicAnswer));
const readingConversation = computed(() => chatStore.readingView.conversation);
const readingApprovals = computed(() => chatStore.readingView.approvals);
const readingPurpose = computed(() => chatStore.readingView.purpose);
const readingFromCache = computed(() => chatStore.readingView.cached);
const readingStore = useChatReadingStore();
let anchoredSidebarSession: string | null = null;
provideWebSourceActions(() => chatStore.context?.contextId);
provideArtifactMediaCache(() => chatStore.context?.contextId ?? null, () => chatStore.hasAction("read_sessions"));
const { readAttachmentPresentation, localComposerDrafts, localSelectedProjectId, localProfile, shopPreview } = useChatPageState();
const attachmentPresentationScope = computed(() => `${chatStore.context?.contextId ?? ""}:${JSON.stringify(chatStore.draftTarget)}`);

const previewWorkspace = ref<InstanceType<typeof ChatDocumentWorkspace>>();
const previewTrigger = ref<HTMLButtonElement>();
const previewExpanded = ref(false);
function restorePreviewTrigger() { void nextTick(() => previewTrigger.value?.focus({ preventScroll: true })); }
const previewEnabled = computed(() => kimiK31Candidate && !isDraftMode.value && normalPurposeReady.value && chatStore.hasAction("read_sessions"));
const previewScope = computed(() => `${route.fullPath}:${permissionScope.selectedTenantId ?? ""}:${permissionScope.authorizationRevision ?? ""}:${permissionScope.isReady}:${permissionScope.hasCapability("task.read")}`);
provide(messageFileActionKey, computed(() => previewEnabled.value ? (target, file) => {
  if (!previewEnabled.value || !chatStore.context || target.sessionId !== chatStore.selectedSessionId) return;
  previewWorkspace.value?.openFile({ source: { kind: "messageFile", ...target, reference: file.path },
    name: file.name, mediaType: "", status: "ready", expiresAt: null });
} : undefined));
function scopedFileLocator(context: string, session: string, scope: string): LocateMessageFile {
  const pending = new Map<string, Promise<string | null>>();
  let queue = Promise.resolve();
  const active = () => previewEnabled.value && chatStore.context?.contextId === context && chatStore.selectedSessionId === session && previewScope.value === scope;
  return async (target, file) => {
    if (target.sessionId !== session || !active()) return null;
    const source = {kind: "messageFile" as const, ...target, reference: file.path};
    const key = JSON.stringify(source);
    const existing = pending.get(key);
    if (existing) return existing;
    // History may contain many references. Only inspect metadata for the
    // exact message, and give up queued reads if its authority changes.
    const request = queue.then(async () => {
      if (!active()) return null;
      const result = await documentPreviewClient.run(context, {action: "locate", viewId: crypto.randomUUID(), source});
      return active() && result.fileInfo ? result.path ?? null : null;
    }).finally(() => pending.delete(key));
    queue = request.then(() => {}, () => {});
    pending.set(key, request);
    return request;
  };
}
provide(messageFileLocationKey, computed(() => {
  const context = chatStore.context?.contextId;
  const session = chatStore.selectedSessionId;
  return context && session && previewEnabled.value ? scopedFileLocator(context, session, previewScope.value) : undefined;
}));
function openArtifactFile(artifact: ArtifactProjection) {
  if (!previewEnabled.value || artifact.sessionId !== chatStore.selectedSessionId || ["image", "video"].includes(artifact.kind)) return;
  previewWorkspace.value?.openFile({ artifact, source: { kind: "artifact", sessionId: artifact.sessionId, turnId: artifact.turnId, artifactId: artifact.artifactId }, name: artifact.displayName ?? "未命名文件", mediaType: artifact.mediaType ?? "", status: artifact.status, expiresAt: artifact.expiresAt });
}
function attachmentPreview(block: ConversationTimelineAttachmentReferenceContentBlock): (() => void) | undefined {
  if (!previewEnabled.value || !chatStore.selectedSessionId || !isSidebarFile(block.mediaType, block.name)) return;
  const messages = chatStore.history?.turns.flatMap(t => t.messages).filter(m => m.role === "user" && m.contentBlocks?.some(b => b.type !== "text" && b.attachmentId === block.attachmentId)) ?? [];
  if (messages.length !== 1) return;
  const source = { kind: "attachment" as const, sessionId: chatStore.selectedSessionId, messageId: /^[0-9a-f]{8}-[0-9a-f-]{27}$/i.test(messages[0]!.messageId) ? messages[0]!.messageId : null, attachmentId: block.attachmentId };
  return () => previewWorkspace.value?.openFile({ source, name: block.name, mediaType: block.mediaType, status: block.status, expiresAt: block.expiresAt });
}
const artifactStore = useArtifactStore();
const permissionScope = usePermissionStore();
const draftPanel = ref<InstanceType<typeof ScheduledDraftPanel>>();

const retryChatAuthority = inject(CHAT_AUTHORITY_RETRY_KEY, async () => false);
const sharedDrafts = useChatComposerDraftStore();
const chatExperts = useChatExpertsStore(), expertResources = useExpertsStore();
const sharedComposerDraftsEnabled = marketConnectorsEnabled || expertsUiEnabled || skillMarketplaceUiEnabled;
const connectors = useMarketConnectorStore();
const skills = useSkillStore();
// History labels only need the catalog projection; do not scan/install on read.
watch(() => chatStore.context?.contextId, contextId => {
  if (contextId && skillMarketplaceUiEnabled && skills.phase === "idle") void skills.open(false);
}, { immediate: true });
const canManageSkills = computed(() => permissionScope.hasCapability("plugin.manage"));
const skillError = computed(() => skills.lastFailure ? skillNativeFailureMessage(skills.lastFailure) : null);
function refreshSkills(): void { void skills.open(canManageSkills.value); }
function manageSkills(): void { void router.push({ path: "/plugins", query: { tab: "skills" } }); }
const composerDrafts = computed({
  get: () => sharedComposerDraftsEnabled ? sharedDrafts.texts : localComposerDrafts.value,
  set: value => { if (sharedComposerDraftsEnabled) sharedDrafts.texts = value; else localComposerDrafts.value = value; },
});
const leaveScheduledOpen = ref(false);
let resolveScheduledLeave: ((leave: boolean) => void) | null = null;
function finishScheduledLeave(leave: boolean) { leaveScheduledOpen.value = false; resolveScheduledLeave?.(leave); resolveScheduledLeave = null; }
const changingDraftMode = ref(false);
async function guardDraftNavigation(to: RouteLocationNormalized) {
  if (isDraftMode.value && !(await draftPanel.value?.allowLeave() ?? true)) return false;
  if (isNewDraftMode.value && (to.path !== "/chat" || to.query.create !== "schedule")) {
    if (prompt.value.trim() && !draft.pending.value && permissionScope.selectedTenantId && permissionScope.authorizationRevision !== null) {
      queueScheduleDraftIntent(permissionScope.selectedTenantId, permissionScope.authorizationRevision, prompt.value);
    }
    return true;
  }
  const modeChange = (to.query.create === "schedule") !== isNewDraftMode.value && to.path === "/chat";
  if (to.path !== "/scheduled-tasks" && !modeChange) return true;
  if (!Object.values(composerDrafts.value).some(value => value.trim().length > 0) && chatStore.draftAttachments.length === 0) return true;
  changingDraftMode.value = modeChange;
  return new Promise<boolean>(resolve => { resolveScheduledLeave = resolve; leaveScheduledOpen.value = true; });
}
onBeforeRouteLeave(guardDraftNavigation);
onBeforeRouteUpdate(guardDraftNavigation);
const routeSessionId = computed(() => typeof route.params.sessionId === "string"
  ? route.params.sessionId
  : null);
const requestedTurn = computed(() => typeof route.query.turn === "string" && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(route.query.turn) ? route.query.turn : null);
const locatingTurn = ref(false); const turnLocationNotice = ref("");
let locationEpoch = 0;
const isNewDraftMode = computed(() => routeSessionId.value === null && route.query.create === "schedule");
const isDraftMode = computed(() => isNewDraftMode.value || (routeSessionId.value !== null && chatStore.selectedSessionId === routeSessionId.value && chatStore.selectedSessionPurpose === "scheduled_plan_draft"));
const normalPurposeReady = computed(() => routeSessionId.value === null || (chatStore.selectedSessionId === routeSessionId.value && readingPurpose.value === "ordinary"));
const sentImageTarget = computed(() => chatStore.selectedSessionId ? { type: "session" as const, sessionId: chatStore.selectedSessionId } : null);
const sentImageScope = computed(() => `${chatStore.context?.contextId ?? ""}:${chatStore.selectedSessionId ?? ""}:${previewEnabled.value}`);
const readSentImagePresentation = useChatAttachmentPresentation(
  () => chatStore.context?.contextId ?? null,
  () => sentImageTarget.value,
  () => readingHistory.value?.turns.flatMap(turn => turn.messages.filter(message => message.role === "user").flatMap(message => message.contentBlocks?.flatMap(block => block.type !== "text" && block.mediaType.startsWith("image/") && block.status === "bound" ? [block.attachmentId] : []) ?? [])) ?? [],
  () => previewEnabled.value,
  "bound",
  () => chatStore.hasAction("read_sessions"),
);
const composerDraftTargetKey = computed(() => sharedComposerDraftsEnabled && isNewDraftMode.value ? "plan:new" as const : chatComposerDraftKey(routeSessionId.value));
const prompt = computed({
  get: () => chatComposerDraftValue(composerDrafts.value, composerDraftTargetKey.value),
  set: (value: string) => {
    composerDrafts.value = updateChatComposerDraft(
      composerDrafts.value,
      composerDraftTargetKey.value,
      value,
    );
  },
});
watch(isNewDraftMode, (active, previous) => {
  if (sharedComposerDraftsEnabled && active && !previous) sharedDrafts.preparePlanDraft();
  if (previous && !active) composerDrafts.value = clearChatComposerDraft(composerDrafts.value, sharedComposerDraftsEnabled ? "plan:new" : chatComposerDraftKey(null));
}, { flush: "post" });
if (expertsUiEnabled) {
  const context = computed(() => chatStore.context?.contextId ?? null);
  useChatExpertsBinding(context, routeSessionId);
  useExpertsBinding(context);
}
const expertBinding = computed(() => routeSessionId.value ? chatExperts.bindings[routeSessionId.value] : null);
const expertSubmission = computed(() => expertsUiEnabled ? chatExperts.submissions[routeSessionId.value ?? "new"] : undefined);
const expertSubmissionStatus = computed(() => chatExperts.submissionStatus(routeSessionId.value ?? "new"));
const expertSubmitError = ref<ExpertClientError["code"] | null>(null);
const submitRequested = ref(false);
const selectedExpert = computed(() => !expertsUiEnabled || isDraftMode.value ? null : routeSessionId.value ? expertBinding.value?.expert ?? null : sharedDrafts.expert("new"));
const expertPicker = useChatExpertPicker(() => routeSessionId.value, () =>
  !expertsUiEnabled || isDraftMode.value || !normalPurposeReady.value || !permissionScope.hasCapability("plugin.read") ||
  expertRemovalBlocked.value || expertContextBlocked.value,
);
const expertPendingKeys = computed(() => Object.entries(expertResources.operations).filter(([, operation]) => ["pending", "unknown"].includes(operation.state)).map(([key]) => key));
async function refreshExpertPicker(): Promise<void> {
  expertPicker.error.value = null;
  await expertResources.refresh();
}
async function selectExpert(entry: CatalogEntry, close: () => void): Promise<void> {
  if (!await expertPicker.select(entry)) return;
  expertSubmitError.value = null;
  close();
  await nextTick();
  composer.value?.focusInput?.();
}
const expertContextBlocked = computed(() => expertsUiEnabled && !isDraftMode.value && !!routeSessionId.value && (
  !expertBinding.value || chatExperts.busy.has(routeSessionId.value) || !!chatExperts.errors[routeSessionId.value] || !["none", "ready"].includes(expertBinding.value.state)
));
const expertBusy = computed(() => expertContextBlocked.value || !!expertSubmission.value || expertPicker.pending.value);
const expertResourceReady = computed(() => !selectedExpert.value || (
  expertResources.snapshot?.executionAvailable === true && (
    // Native refresh checks the exact retained version for an existing binding.
    // The market directory contains only the latest version of each expert.
    routeSessionId.value ? expertBinding.value?.state === "ready" :
      expertResources.entries.some(entry => entry.display.expertId === selectedExpert.value?.expertId && entry.display.version === selectedExpert.value?.version && entry.state === "ready")
  )
));
const expertSendReady = computed(() => !expertBusy.value && expertResourceReady.value);
const expertIntent = computed<ExpertTurnIntent | undefined>(() => {
  if (!expertsUiEnabled || isDraftMode.value) return undefined;
  if (routeSessionId.value) return bindingTurnIntent(expertBinding.value);
  return selectedExpert.value ? { expectedBindingRevision: 0, expert: { expertId: selectedExpert.value.expertId, version: selectedExpert.value.version } } : undefined;
});
const expertRecoveryOperation = computed(() => {
  const session = routeSessionId.value;
  if (!expertsUiEnabled || !session || expertSubmission.value || !expertBinding.value || !["applying", "unknown"].includes(expertBinding.value.state)) return null;
  const operation = chatExperts.pending[session]?.operationId ?? expertBinding.value.operationId;
  return operation ? { session, operation } : null;
});
const expertRecoveryBlocked = computed(() => {
  const original = expertRecoveryOperation.value;
  return !original || submitting.value || chatExperts.busy.has(original.session) || isStreaming.value ||
    permissions.saving.value || permissions.deciding.value !== null || permissions.state.value?.busy === true || permissions.hasBlockingApproval.value ||
    !permissionScope.hasCapability("task.read") || !permissionScope.hasCapability("task.create") ||
    (chatExperts.pending[original.session]?.expert !== null && !permissionScope.hasCapability("plugin.read"));
});
async function recoverExpertBinding(): Promise<void> {
  const original = expertRecoveryOperation.value;
  if (!original || expertRecoveryBlocked.value) return;
  await chatExperts.recover(original.session, original.operation);
}
async function refreshExpert(): Promise<void> {
  expertSubmitError.value = null;
  expertPicker.error.value = null;
  await expertResources.refresh();
  if (routeSessionId.value) await chatExperts.refresh(routeSessionId.value);
}
async function removeExpert(): Promise<void> {
  if (expertRemovalBlocked.value || expertPicker.pending.value) return;
  if (routeSessionId.value) {
    const target = chatComposerDraftKey(routeSessionId.value);
    if (await chatExperts.select(routeSessionId.value, null)) sharedDrafts.clearExpertPrompt(target);
  }
  else sharedDrafts.setExpert("new", null);
}
function showExpertDetails(): void {
  if (!selectedExpert.value) return;
  void router.push({ path: "/plugins", query: { tab: "experts", from: routeSessionId.value ? `/chat/${routeSessionId.value}` : "/chat", expert: selectedExpert.value.expertId, expertVersion: selectedExpert.value.version } });
}
const selectedProjectId = computed({
  get: () => sharedComposerDraftsEnabled ? sharedDrafts.workspaceId : localSelectedProjectId.value,
  set: value => { if (sharedComposerDraftsEnabled) sharedDrafts.workspaceId = value; else localSelectedProjectId.value = value; },
});
// A new task owns its picker state. Historical session projects may be removed
// or internal, and must never become a hidden destination for a new submission.
const availableProjectId = computed(() => chatStore.projects.find(project =>
  project.projectId === selectedProjectId.value && project.available,
)?.projectId ?? null);
const submitting = ref(false);
const workspacePicker = useChatWorkspaces({
  context: () => chatStore.context?.contextId ?? null,
  enabled: () => routeSessionId.value === null && !isDraftMode.value,
  projects: () => chatStore.projects,
  selected: () => selectedProjectId.value,
  select: id => { selectedProjectId.value = id; },
  create: name => chatStore.createWorkspace(name),
});
const composer = ref<ChatComposerHandle | null>(null);
const newChatPermissionControl = ref<InstanceType<typeof ChatPermissionControl> | null>(null);
const homeOpening = ref<InstanceType<typeof ChatHomeOpening> | null>(null);
const homeOpeningDone = ref(false);
watch([() => route.query.focus, () => composer.value], async ([focus]) => {
  if (focus !== "composer" || !composer.value) return;
  await nextTick();
  await nextTick(); // Follow the existing route heading focus after navigation.
  composer.value?.focusInput?.();
}, { flush: "post" });
function handleEntryFocus(event: FocusEvent): void {
  // Route navigation focuses the heading for accessibility; only controls interrupt the opening.
  if (event.target instanceof Element && event.target.closest("button, input, textarea, select, a[href], [contenteditable]")) {
    homeOpening.value?.finish();
  }
}
const composerSubmissionState = computed<ChatComposerSubmissionState>(() => {
  if (draft.writing.value) return "submitting";
  if (chatStore.submissionState !== "idle") return chatStore.submissionState;
  return submitting.value || (expertsUiEnabled && expertSubmissionStatus.value === "sending") ? "submitting" : "idle";
});
const actionErrorCode = ref<string | null>(null);
const transientNotice = ref<string | null>(null);
const permissionDialogOpen = ref(false);
const insufficientCredits = shallowRef<InsufficientPersonalCredits | null>(null);
let creditDialogContext: string | undefined;
let creditDialogRoute = "";
watch([() => route.fullPath, () => chatStore.context?.contextId], () => {
  insufficientCredits.value = null;
});
function restoreCreditDialogFocus() {
  if (chatStore.context?.contextId === creditDialogContext && route.fullPath === creditDialogRoute) {
    composer.value?.focusInput?.();
  }
}
function dismissInsufficientCredits() {
  insufficientCredits.value = null;
  void nextTick(restoreCreditDialogFocus);
}
const dragActive = ref(false);
const reasoningItems = ref<Readonly<Record<string, readonly ChatReasoningItem[]>>>({});
const reasoningLoading = ref<ReadonlySet<string>>(new Set());
const reasoningFailed = ref<ReadonlySet<string>>(new Set());
const conversationScroller = ref<HTMLElement | null>(null);
const conversationColumn = ref<HTMLElement | null>(null);
const renderedConversationView = shallowRef(readingConversation.value);
let dragDropUnlisten: UnlistenFn | null = null;
let dragDropDisposed = false;
const {
  showBottomButton,
  update: updateScrollPosition,
  scrollToBottom,
  scrollToAnchor,
  scrollToSubmittedTurn,
  followNewContent,
  preservePositionWhile,
} = useChatScroll(conversationScroller, conversationColumn);
const submittedTurnAnchor = ref<{ sessionId: string; turnId: string; contextId: string | undefined } | null>(null);
// Capture confirmed catalog facts for the accepted turn. Rendering history
// against today's catalog would change what the user was told at invocation.
const skillToolNotices = shallowReactive(new Map<string, Readonly<Record<string, string>>>());
watch(() => chatStore.context?.contextId, () => skillToolNotices.clear(), { flush: "sync" });

const isSessionRoute = computed(() => routeSessionId.value !== null);
const selectedSession = computed(() => chatStore.sessions.find((session) =>
  session.sessionId === chatStore.selectedSessionId,
) ?? null);
const activeProject = computed(() => chatStore.projects.find((project) =>
  project.projectId === selectedSession.value?.projectId,
) ?? null);
const displayTurns = computed(() => sortHistoryTurns(readingHistory.value?.turns ?? []));
function timelineSelectionActive(): boolean {
  const scroller = conversationScroller.value;
  const selection = document.getSelection();
  if (scroller === null || selection === null || selection.isCollapsed) return false;
  return selection.anchorNode !== null && selection.focusNode !== null &&
    scroller.contains(selection.anchorNode) && scroller.contains(selection.focusNode);
}

const timelineFrameProjection = createFrameBatchedProjection(
  (state: ConversationView) => { renderedConversationView.value = state; },
  browserFrameProjectionScheduler(),
  () => !timelineSelectionActive(),
);
const selectConversationTimeline = createConversationTimelineSelector();
const contextDetails = shallowRef<ContextWindowSnapshot | null>(null);
const rawConversationTimeline = computed(() => {
  const sessionId = chatStore.selectedSessionId;
  return sessionId === null
    ? null
    : measureChatRender("timeline", () => withContextWindowTimeline(selectConversationTimeline(
        renderedConversationView.value,
        sessionId,
        readingApprovals.value,
        { protectApprovalProcessContent: feat137ApprovalUiEnabled, liveTurnId: chatStore.nativeLiveTurnId },
      ), contextDetails.value));
});
const mediaPresentation = computed(() => presentMediaTimeline(rawConversationTimeline.value, artifactsForTimelineReference));
const conversationTimeline = computed(() => mediaPresentation.value.timeline);
const creditAnswerIds = computed(() => new Set(conversationTimeline.value?.turns.map(turn => completedTurnAnswer(turn)?.identity)));
const liveNativeTurnId = computed(() => conversationTimeline.value?.turns.find(traceIsLive)?.nativeTurnId);
const turnTiming = useChatTurnTimingDetails({
  scope: () => chatStore.context && chatStore.selectedSessionId && chatStore.hasAction("read_sessions")
    ? `${chatStore.context.contextId}:${chatStore.selectedSessionId}` : null,
  turns: () => conversationTimeline.value?.turns ?? [],
  read: (turnId, signal) => chatStore.readTurnTiming(turnId, signal),
});
const turnTimingLabels = turnTiming.labels;
const deliveredArtifactTurnIds = computed(() => new Set((conversationTimeline.value?.turns ?? [])
  .filter(turn => turn.items.some(item => item.contentBlocks.some(block => block.type === "artifact_reference"
    && artifactsForTimelineReference(item, block).some(artifact => artifact.status === "ready"))))
  .map(turn => turn.turnId)));
const turnTimingFacts = turnTiming.facts;
const turnModels = useChatTurnModels({
  scope: () => chatStore.context && chatStore.selectedSessionId && chatStore.hasAction("read_sessions")
    ? {contextId: chatStore.context.contextId, sessionId: chatStore.selectedSessionId} : null,
  turnIds: () => (conversationTimeline.value?.turns ?? []).filter(completedTurnAnswer).map(turn => turn.turnId),
});
const userMessageTimes = computed(() => {
  const times: Record<string, { datetime: string; label: string; title: string }> = {};
  for (const turn of displayTurns.value) {
    const messages = turn.messages.filter(message => message.role === "user");
    // Use the local submission time only when this Turn has one unambiguous input.
    // Native Items do not provide their own timestamps; never substitute the read time.
    if (messages.length !== 1 || conversationTimeline.value?.turns
      .find(candidate => candidate.turnId === turn.turnId)?.items
      .filter(item => item.presentation === "user_message").length !== 1) continue;
    const message = messages[0]!;
    // Persisted history uses epoch seconds; the accepted in-memory placeholder uses milliseconds.
    const timestamp = message.messageId === conversationMessageItemId(turn.turnId, "user")
      ? message.createdAt
      : message.createdAt * 1000;
    const date = new Date(timestamp);
    if (timestamp <= 0 || !Number.isFinite(date.getTime())) continue;
    times[turn.turnId] = {
      datetime: date.toISOString(),
      label: date.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false }),
      title: date.toLocaleString("zh-CN", { hour12: false }),
    };
  }
  return times;
});
const draftLatestTurn = computed(() => {
  if (!routeSessionId.value) return null;
  return Object.values(chatStore.conversationState.turns)
    .filter(turn => turn.threadId === routeSessionId.value)
    .sort((a, b) => b.ordinal - a.ordinal)[0]?.turnId ?? null;
});
const draftExecutionPending = computed(() => Object.values(chatStore.conversationState.turns).some(turn =>
  turn.threadId === routeSessionId.value && ["queued", "in_progress", "waiting_approval", "unknown", "recovery_required"].includes(turn.status) &&
  !(turn.source === "local_submission" && (turn.submissionStatus === "failed" || turn.submissionStatus === "cancelled")),
));
const uncertainLocalSubmission = computed(() => !isDraftMode.value && Object.values(chatStore.conversationState.turns).some(turn =>
  turn.threadId === routeSessionId.value && turn.source === "local_submission" && turn.submissionStatus === "uncertain",
));
watch([routeSessionId, () => chatStore.context?.contextId, () => selectedExpert.value?.expertId, () => selectedExpert.value?.version], () => {
  expertSubmitError.value = null;
});
const submissionNotice = computed<SubmissionNotice | null>(() => {
  if (isDraftMode.value) return null;
  const unknown = "暂时无法确认这次提交的结果。";
  if (expertSubmission.value) {
    if (expertSubmissionStatus.value === "sending" || submitRequested.value) return null;
    if (expertSubmissionStatus.value === "accepted") {
      return { tone: "neutral", message: "这次提交已受理。", actionLabel: "查看已提交的任务", action: () => submit(true) };
    }
    // Native checks the original receipt first and can finish admission with the same ID.
    const detail = expertSubmitError.value ? expertErrorMessage(expertSubmitError.value) : "";
    return { tone: "warning", message: unknown + detail + "核对时，尚未受理的原请求会继续提交。", actionLabel: "查看提交状态", action: () => submit(true) };
  }
  if (uncertainLocalSubmission.value) {
    return { tone: "warning", message: unknown, actionLabel: "查看提交状态", action: () => chatStore.resyncSelected(),
      disabled: chatStore.phase === "resyncing" || !chatStore.hasAction("read_sessions") };
  }
  if (!expertsUiEnabled) return null;
  const code = expertSubmitError.value;
  if (code) {
    const message = expertErrorMessage(code);
    if (["not_found", "version_unavailable", "resource_unavailable", "selection_stale"].includes(code)) {
      return { tone: "error", message, actionLabel: "重新选择专家", action: () => composer.value?.openExpertPicker(),
        disabled: expertRemovalBlocked.value || !permissionScope.hasCapability("plugin.read") };
    }
    if (code === "model_unavailable") {
      return { tone: "error", message, actionLabel: "刷新模型状态", action: () => { expertSubmitError.value = null; return models.refresh(); } };
    }
    if (code === "permission_denied" || code === "context_invalid") {
      return { tone: "error", message, actionLabel: "刷新权限", action: async () => { if (await retryChatAuthority()) expertSubmitError.value = null; } };
    }
    if (code === "permission_mode_unavailable") {
      return { tone: "error", message, actionLabel: "刷新会话权限", action: () => { expertSubmitError.value = null; return permissions.refresh(); } };
    }
    return { tone: "error", message, actionLabel: "重新读取", action: refreshExpert };
  }
  const session = routeSessionId.value;
  if (expertPicker.pending.value || (session && chatExperts.busy.has(session))) return null;
  const binding = expertBinding.value;
  const bindingError = session && chatExperts.errors[session];
  if (binding?.state === "unknown" || binding?.state === "applying") {
    return { tone: "warning", message: bindingError || "暂时无法确认专家切换结果。", actionLabel: "重新读取", action: refreshExpert };
  }
  const error = expertPicker.error.value || bindingError || (selectedExpert.value && expertResources.error);
  if (error) return { tone: "error", message: error, actionLabel: "重新读取", action: refreshExpert };
  if (binding?.state === "unavailable" || (selectedExpert.value && expertResources.snapshot && !expertResourceReady.value)) {
    return { tone: "error", message: "所选专家资源或执行环境暂不可用，请重新读取或移除专家。", actionLabel: "重新读取", action: refreshExpert };
  }
  return null;
});
const draft = useScheduledDraft(() => isDraftMode.value, () => routeSessionId.value, () => draftLatestTurn.value, () => draftExecutionPending.value);
let entryPrefilled = false;
watch([isNewDraftMode, () => chatStore.context?.contextId, () => permissionScope.selectedTenantId, () => permissionScope.authorizationRevision], () => {
  if (!isNewDraftMode.value) { entryPrefilled = false; return; }
  if (entryPrefilled || !chatStore.context || !permissionScope.selectedTenantId || permissionScope.authorizationRevision === null) return;
  const text = takeScheduleDraftIntent(permissionScope.selectedTenantId, permissionScope.authorizationRevision);
  entryPrefilled = true;
  if (text !== null) prompt.value = text;
}, { immediate: true, flush: "post" });
async function openDraftConversation(id: string) {
  await chatStore.reloadSessions();
  if (routeSessionId.value !== id) await router.push(`/chat/${id}`);
  else await chatStore.selectSession(id);
}
function viewDraftPlan(id: string) { void router.push({ path: "/scheduled-tasks", query: { plan: id } }); }
async function recoverDraft() { await retryChatAuthority(); await recoverReadiness(); await draft.refresh(); }
const readiness = computed(() => readinessNotice(chatStore.localReadiness));
const cleanup = computed(() => isSessionRoute.value && routeSessionId.value === chatStore.selectedSessionId
  ? cleanupNotice(chatStore.cleanupStatus, chatStore.cleanupNeedsStatusCheck) : null);
const stableError = computed(() => errorNotice(
  actionErrorCode.value ?? (
    chatStore.selectedAccessMode === "history-only"
      ? chatStore.lastErrorCode
      : chatStore.controlPlane?.issueCode ?? chatStore.lastErrorCode
  ),
));
const isStreaming = computed(() => chatStore.phase === "streaming");
const runtimePermissionsEnabled = import.meta.env.VITE_YIJIE_RUNTIME_PERMISSIONS_ENABLED === "true" && dailyProductEnabled;
const runtimePermissionContextId = computed(() => {
  const sessionId = routeSessionId.value;
  if (!runtimePermissionsEnabled || isDraftMode.value || sessionId !== chatStore.selectedSessionId) return null;
  // A null session reads new-chat defaults. Suspend the context itself while a task is being cleaned up.
  const allowed = sessionId === null ? chatStore.hasAction("create_session")
    : normalPurposeReady.value && chatStore.selectedAccessMode === "live" && chatStore.hasAction("read_sessions") &&
      !chatStore.deleteRequestPending && chatStore.cleanupStatus === null;
  return allowed ? chatStore.context?.contextId ?? null : null;
});
const permissions = useRuntimePermissions(
  () => runtimePermissionContextId.value,
  () => routeSessionId.value,
  () => expertBusy.value || isStreaming.value || composerSubmissionState.value !== "idle",
);
const permissionLoading = computed(() => runtimePermissionContextId.value !== null && permissions.state.value === null && permissions.error.value === null);
const interactionToolsEnabled = runtimePermissionsEnabled && import.meta.env.VITE_YIJIE_INTERACTION_TOOLS === "true";
const questionDraftScope = computed(() => {
  if (!interactionToolsEnabled || isDraftMode.value || chatStore.selectedAccessMode === "history-only") return null;
  return userInputDraftScope({
    ready: permissionScope.isReady,
    tenantId: permissionScope.selectedTenantId,
    authorizationRevision: permissionScope.authorizationRevision,
    expiresAt: permissionScope.expiresAt,
    capabilities: permissionScope.capabilities,
  });
});
const userInput = useUserInput(
  () => interactionToolsEnabled && isSessionRoute.value ? runtimePermissionContextId.value : null,
  () => chatStore.cleanupStatus === null ? routeSessionId.value : null,
  () => chatStore.hasAction("submit_turn") && permissionScope.hasCapability("task.create"),
  () => questionDraftScope.value,
);
const activeUserInput = computed(() => {
  const request = userInput.current.value;
  return request && ["pending", "submitting"].includes(request.state) ? request : null;
});
const permissionCanSend = computed(() => !runtimePermissionsEnabled || (permissions.ready.value && !permissions.saving.value && !permissions.deciding.value && !permissions.hasBlockingApproval.value));
const liveRuntimeApprovals = computed(() => isSessionRoute.value && runtimePermissionContextId.value !== null);
const showRuntimeApproval = computed(() => liveRuntimeApprovals.value && permissions.approvals.value.length > 0);
const canReviewActions = computed(() => liveRuntimeApprovals.value && permissions.approvalsConnected.value && chatStore.hasAction("submit_turn"));

const modelBusy = computed(() => expertBusy.value || isStreaming.value || composerSubmissionState.value !== "idle" || draftExecutionPending.value || permissions.busy.value || draft.writing.value || Boolean(draft.pending.value));
const expertRemovalBlocked = computed(() => modelReadOnly.value || !!expertSubmission.value || isStreaming.value || composerSubmissionState.value !== "idle" || draftExecutionPending.value || permissions.saving.value || permissions.deciding.value !== null || permissions.state.value?.busy === true || permissions.hasBlockingApproval.value || marketChat.pending.value || !!marketChat.deciding.value || (!!routeSessionId.value && (
  !expertBinding.value || chatExperts.busy.has(routeSessionId.value) || !!chatExperts.pending[routeSessionId.value] || ["applying", "unknown"].includes(expertBinding.value.state) || (!!chatExperts.errors[routeSessionId.value] && expertBinding.value.state !== "unavailable")
)));
const modelReadOnly = computed(() => !chatStore.hasAction(isSessionRoute.value ? "submit_turn" : "create_session") || (isSessionRoute.value && chatStore.selectedAccessMode !== "live"));
const modelBlocked = computed(() => modelBusy.value || modelReadOnly.value);
const modelDisabledReason = computed(() => modelReadOnly.value ? "当前聊天仅可查看或操作权限尚未就绪，无法切换模型" : "当前任务结束后可切换模型");
const models = useChatModels(() => chatStore.context?.contextId ?? null, () => routeSessionId.value, () => modelBlocked.value, sharedComposerDraftsEnabled ? {
  get: () => isNewDraftMode.value ? sharedDrafts.planProfile : sharedDrafts.newProfile,
  set: profile => { if (isNewDraftMode.value) sharedDrafts.planProfile = profile; else sharedDrafts.newProfile = profile; },
} : { get: () => localProfile.value, set: profile => { localProfile.value = profile; } });
const composerSendReadiness = computed(() => {
  const workspaceReady = isSessionRoute.value || !workspacePicker.creating.value;
  const canSubmit = isDraftMode.value ? draft.canSubmit.value
    : normalPurposeReady.value && chatStore.canSend && permissionCanSend.value && expertSendReady.value;
  return workspaceReady && canSubmit ? models.readiness.value : "unavailable";
});
const contextWindow = useContextWindow(
  () => runtimePermissionsEnabled && chatStore.hasAction("read_sessions") && chatStore.selectedAccessMode === "live" ? chatStore.context?.contextId ?? null : null,
  () => routeSessionId.value === chatStore.selectedSessionId ? routeSessionId.value : null,
  () => models.profile.value,
  () => models.state.value?.revision ?? null,
  () => models.saving.value || models.loading.value || models.state.value?.state !== "ready",
);
watch(contextWindow.compactionSnapshot, value => { contextDetails.value = value; }, { immediate: true, flush: "sync" });
const delivery = useChatDelivery(
  () => kimiK31Candidate && chatModelsEnabled && !isDraftMode.value && normalPurposeReady.value && chatStore.hasAction("read_sessions") ? chatStore.context?.contextId ?? null : null,
  () => routeSessionId.value,
  () => chatStore.hasAction("interrupt_turn"),
  () => Object.values(chatStore.conversationState.turns).filter(turn => turn.threadId === routeSessionId.value && turn.source === "local_submission").map(turn => `${turn.turnId}:${turn.submissionStatus}`).join("|"),
  async () => { await chatStore.resyncSelected(); await models.refresh(); },
);
watch(isNewDraftMode, (active, previous) => {
  // Match the existing new-draft discard lifecycle, including its model intent.
  if (previous && !active) { if (sharedComposerDraftsEnabled) sharedDrafts.planProfile = CHAT_COMPOSER_DEFAULT_PROFILE; else models.resetNew(); }
}, { flush: "post" });

const marketChat = useMarketChat(
  () => marketConnectorsEnabled && !isDraftMode.value && normalPurposeReady.value ? chatStore.context?.contextId ?? null : null,
  () => routeSessionId.value,
  () => isStreaming.value,
  undefined,
  () => chatStore.marketNativeRevision,
);
// Labels come from each accepted turn's immutable display snapshot, never the
// current composer selection or renamed/uninstalled catalog entries.
const connectorNamesByTurn = computed(() => Object.fromEntries(
  (marketChat.observation.value?.availableTurns ?? []).map(turn => [turn.nativeTurnId, turn.selectionDisplay.map(item => item.displayName)]),
));
const connectorSelection = computed(() => marketConnectorsEnabled && !isDraftMode.value ? sharedDrafts.selection(composerDraftTargetKey.value) : []);
const skillSelection = computed(() => skillMarketplaceUiEnabled && !isDraftMode.value ? sharedDrafts.skillSelection(composerDraftTargetKey.value) : []);
const skillPickerDisabled = computed(() => modelBusy.value || Boolean(expertSubmission.value) || isDraftMode.value || chatStore.selectedAccessMode === "history-only");
const skillSuggestions = computed<ChatSkillSuggestionCatalog | undefined>(() => {
  if (!skillMarketplaceUiEnabled || isDraftMode.value) return undefined;
  const selectedIds = new Set(skillSelection.value.map(skill => skill.id));
  return {
    entries: skills.skills.filter(entry => !selectedIds.has(entry.id) && !skills.operations[entry.id] && !skillSelectionIssue(entry)),
    disabled: skillPickerDisabled.value,
    loading: skills.phase === "idle" || skills.phase === "loading",
    error: skillError.value,
  };
});
function readSkillSuggestions(): void {
  if (skills.phase !== "loading" && !skills.refreshing) void skills.open(false);
}
const skillChips = computed<readonly ChatSkillChip[]>(() => skillSelection.value.map(selected => ({
  ...selected,
  unavailableReason: skills.operations[selected.id] ? "技能正在更新，请稍后重试" : skills.phase === "ready" || skills.phase === "empty" ? selectedSkillIssue(selected, skills.skills) : null,
})));
const skillFeedback = ref("");
const skillNotice = computed(() => {
  const unavailable = skillChips.value.find(skill => skill.unavailableReason);
  return skillFeedback.value || (unavailable?.unavailableReason ? namedSkillIssue(unavailable.displayName, unavailable.unavailableReason) : "");
});
watch([composerDraftTargetKey, () => chatStore.context?.contextId, prompt, skillSelection], () => { skillFeedback.value = ""; });
watch(skillNotice, message => { if (message && isSessionRoute.value) void nextTick(() => scrollToBottom(true)); });
function addSkill(id: string, range: SkillSelectionRange, fromSlash: boolean): void {
  const catalog = skillSuggestions.value;
  if (!catalog || catalog.disabled || (fromSlash && (catalog.error || catalog.loading))) return;
  const entry = catalog.entries.find(skill => skill.id === id);
  if (!entry) return;
  const { version, runtimeName, displayName, category } = entry;
  const draft = insertDraftSkill(prompt.value, skillSelection.value, { id, version, runtimeName, displayName, category }, range);
  prompt.value = draft.text;
  sharedDrafts.setSkills(composerDraftTargetKey.value, draft.skills);
}
function removeSkill(id: string): void {
  if (skillPickerDisabled.value) return;
  sharedDrafts.setSkills(composerDraftTargetKey.value, skillSelection.value.filter(skill => skill.id !== id));
}
function editSkillDraft(text: string, positions: readonly SkillPosition[]): void {
  const selected = skillSelection.value;
  prompt.value = text;
  if (positions.length === selected.length && positions.every((p, i) => p.id === selected[i]!.id && p.offset === selected[i]!.offset)) return;
  const byId = new Map(selected.map(skill => [skill.id, skill]));
  sharedDrafts.setSkills(composerDraftTargetKey.value, positions.flatMap(({ id, offset }) => {
    const skill = byId.get(id);
    byId.delete(id);
    return skill ? [{ ...skill, offset }] : [];
  }));
}
const connectorChips = computed<readonly ConnectorChipView[]>(() => connectorSelection.value.map(selected => {
  const entry = connectors.entries.find(item => item.id === selected.serviceId);
  const installation = connectors.installation(selected.serviceId);
  const sameConnection = installation?.installationId === selected.reference.installationId && installation.revision === selected.reference.revision && installation.generation === selected.reference.generation;
  return { id: selected.serviceId, name: selected.displayName, iconAssetId: entry?.iconAssetId ?? selected.serviceId,
    unavailableReason: !sameConnection ? "连接已变化，请重新选择" : !entry?.selectable ? entry?.status.label === "已启用" ? "当前环境暂不支持" : entry?.status.label ?? "状态待确认" : null };
}));
if (marketConnectorsEnabled) useMarketConnectorBinding(computed(() => chatStore.context?.contextId ?? null));
// Refresh only choices this conversation already made. A global enable or
// startup reconnect never silently opts another conversation into a connector.
watch(
  [() => connectors.entries, () => connectors.selectionAvailable, () => connectors.selectionExcluded, () => connectors.phase,
    composerDraftTargetKey, modelBusy, () => chatStore.selectedAccessMode, connectorSelection],
  () => {
    if (!marketConnectorsEnabled || isDraftMode.value || modelBusy.value || chatStore.selectedAccessMode === "history-only") return;
    const current = connectorSelection.value;
    const next = current.flatMap(selected => {
      if (connectors.selectionExcluded.has(selected.serviceId)) return [];
      if (connectors.phase !== "ready" || connectors.error) return [selected];
      const entry = connectors.entries.find(item => item.id === selected.serviceId);
      const item = connectors.installation(selected.serviceId);
      if (!entry || !item || (!item.desiredEnabled && !entry.busy) ||
        item.installationId !== selected.reference.installationId || item.generation !== selected.reference.generation) return [];
      if (!connectors.selectionAvailable || !entry.selectable) return [selected];
      return [{ ...selected, displayName: entry.name, reference: {
        installationId: item.installationId, revision: item.revision, generation: item.generation,
      } }];
    });
    if (JSON.stringify(current) !== JSON.stringify(next)) sharedDrafts.setSelection(composerDraftTargetKey.value, next);
  }, { immediate: true, deep: true },
);
function manageConnectors(): void {
  void router.push({ path: "/connectors", query: { from: routeSessionId.value ? `/chat/${routeSessionId.value}` : "/chat" } });
}
const connectorSelectionLocked = computed(() => modelBusy.value || submitting.value || Boolean(expertSubmission.value) || isDraftMode.value || chatStore.selectedAccessMode === "history-only");
function connectorSelectionChange(id: string, selected: boolean): void {
  if (connectorSelectionLocked.value) return;
  const current = connectorSelection.value;
  if (!selected) { sharedDrafts.setSelection(composerDraftTargetKey.value, current.filter(item => item.serviceId !== id)); return; }
  const entry = connectors.entries.find(item => item.id === id);
  const item = connectors.installation(id);
  if (!connectors.selectionAvailable || !entry?.selectable || !item || current.some(value => value.serviceId === id) || current.length >= 58) return;
  sharedDrafts.setSelection(composerDraftTargetKey.value, [...current, { serviceId: id, displayName: entry.name, reference: {
    installationId: item.installationId, revision: item.revision, generation: item.generation,
  } }]);
}
function retryConnectorOperation(id: string): void {
  if (modelBusy.value || isDraftMode.value || chatStore.selectedAccessMode === "history-only") return;
  void connectors.execute("retry", id);
}
function observeConnectorOperations(): void {
  connectors.setOperationObservation(document.visibilityState === "visible");
}
function refreshConnectorsOnFocus(): void {
  observeConnectorOperations();
  void connectors.refresh();
}
function browseExperts(): void {
  if (!expertsUiEnabled || isDraftMode.value || modelBusy.value || !permissionScope.hasCapability("plugin.read")) return;
  void router.push({ path: "/plugins", query: { tab: "experts", from: routeSessionId.value ? `/chat/${routeSessionId.value}` : "/chat" } });
}
function prepareConnectorSubmit(): boolean {
  if (!marketConnectorsEnabled) return true;
  if (routeSessionId.value && !marketChat.ready.value) {
    transientNotice.value = "正在核对会话的连接器状态，请稍后重试。";
    void marketChat.refresh();
    return false;
  }
  if (marketChat.pending.value || marketChat.deciding.value) {
    transientNotice.value = "请先处理当前连接器操作的审批。";
    return false;
  }
  if (connectorSelection.value.length === 0) return true;
  if (!connectors.selectionAvailable || connectorChips.value.some(chip => chip.unavailableReason)) {
    transientNotice.value = "所选连接器尚未就绪或已变化，请在管理连接器中检查后重新选择。";
    return false;
  }
  return true;
}

const isHistoryLoading = computed(() =>
  isSessionRoute.value &&
  readingHistory.value === null &&
  ["binding", "loading", "binding-pending", "resyncing", "ready"].includes(chatStore.phase),
);
const canRecoverReadiness = computed(() => readiness.value.actionLabel !== null);
const attachmentInteractionAllowed = computed(() =>
  !expertBusy.value && !isDraftMode.value && normalPurposeReady.value && chatStore.canAttach && composerSubmissionState.value === "idle" && !isStreaming.value,
);
const permissionDenied = computed(() =>
  chatStore.lastErrorCode === "chat_capability_denied" ||
  (chatStore.controlPlane?.state === "denied" &&
    chatStore.controlPlane.issueCode === "chat_capability_denied") ||
  (chatStore.context !== null && !chatStore.hasAction(
    isSessionRoute.value ? "read_sessions" : "create_session",
  )),
);
const statusAnnouncement = computed(() => {
  if (chatStore.phase === "binding-pending") return "正在建立安全任务连接";
  if (chatStore.phase === "resyncing") return "正在同步任务历史";
  if (isStreaming.value) return "模型正在生成回答";
  if (chatStore.liveTurnStatus) return turnStatusLabel(chatStore.liveTurnStatus);
  return "";
});

watch(
  [
    () => readingConversation.value,
    () => chatStore.phase,
  ],
  ([state, currentPhase]) => {
    timelineFrameProjection.push(
      state,
      currentPhase === "streaming" || timelineSelectionActive(),
    );
  },
  { flush: "sync" },
);

function flushTimelineAfterSelection(): void {
  if (!timelineSelectionActive()) timelineFrameProjection.flush();
}

watch(
  // Binding loads the projects and local readiness together. The temporary
  // empty list during a rebind must not discard a saved draft selection.
  [() => chatStore.isReady && chatStore.localReadiness !== null, selectedProjectId, availableProjectId],
  ([ready, selected, available]) => {
    if (ready && selected !== null && available === null) selectedProjectId.value = null;
  },
  { immediate: true },
);

watch(
  () => chatStore.selectedSessionId,
  (sessionId, previousSessionId) => {
    anchoredSidebarSession = null;
    // Replace any presentation frame queued for the previous session. The
    // native view remains synchronous; only its DOM projection
    // is frame-batched.
    timelineFrameProjection.push(readingConversation.value, false);
    reasoningItems.value = {};
    reasoningLoading.value = new Set();
    reasoningFailed.value = new Set();
    actionErrorCode.value = null;
    transientNotice.value = null;
    if (!sharedComposerDraftsEnabled && sessionId === null && previousSessionId !== null) selectedProjectId.value = null;
    void nextTick(() => {
      if (!requestedTurn.value && readingStore.latestRequest?.sessionId !== sessionId && anchoredSidebarSession !== sessionId) scrollToBottom();
    });
  },
);

// The sidebar chooses an existing workspace only after navigation succeeds.
// Consume once so later picker changes and ordinary new-task navigation remain independent.
watch(
  [() => sharedDrafts.newWorkspaceTask, routeSessionId, () => chatStore.selectedSessionId, () => chatStore.context?.contextId],
  async ([request, sessionId, selectedSessionId, contextId]) => {
    if (!request || sessionId !== null || selectedSessionId !== null || isDraftMode.value) return;
    sharedDrafts.newWorkspaceTask = null;
    if (request.contextId !== contextId || !chatStore.hasAction("create_session") || !chatStore.hasAction("use_project")) return;
    selectedProjectId.value = request.projectId;
    await nextTick();
    if (routeSessionId.value === null && availableProjectId.value === request.projectId) composer.value?.focusInput?.();
  },
  { immediate: true, flush: "post" },
);

watch(
  attachmentInteractionAllowed,
  (allowed) => {
    if (!allowed) dragActive.value = false;
  },
);

watch([submittedTurnAnchor, conversationTimeline, () => chatStore.selectedSessionId, routeSessionId, () => chatStore.context?.contextId], async ([request]) => {
  if (!request) return;
  if (request.contextId !== chatStore.context?.contextId || routeSessionId.value !== request.sessionId) {
    submittedTurnAnchor.value = null;
    return;
  }
  if (chatStore.selectedSessionId !== request.sessionId) return;
  await nextTick();
  if (submittedTurnAnchor.value !== request || routeSessionId.value !== request.sessionId) return;
  const anchor = conversationScroller.value?.querySelector<HTMLElement>(`[data-turn-id="${request.turnId}"]`);
  if (!anchor) return; // The local submission may still be waiting for the presentation frame.
  scrollToSubmittedTurn(anchor);
  submittedTurnAnchor.value = null;
}, { flush: "post" });

const presentedConversationChange = computed(() => [renderedConversationView.value, readingApprovals.value]);

watch(
  presentedConversationChange,
  () => { if (!requestedTurn.value && readingStore.latestRequest?.sessionId !== routeSessionId.value) void followNewContent(); },
  { flush: "post" },
);

watch(
  [() => readingStore.latestRequest, routeSessionId, selectedSession, conversationTimeline, conversationScroller, () => chatStore.history, () => chatStore.phase, requestedTurn],
  () => {
    const session = selectedSession.value;
    const timeline = conversationTimeline.value;
    const request = readingStore.latestRequest;
    if (request && (request.sessionId !== routeSessionId.value || requestedTurn.value)) readingStore.cancelLatest();
    if (!session || session.sessionId !== routeSessionId.value || !chatStore.history
      || ["binding", "loading", "binding-pending", "resyncing"].includes(chatStore.phase)
      || timeline?.threadId !== session.sessionId) return;
    const latest = timeline.turns[timeline.turns.length - 1];
    if (!latest) return;
    readingStore.observeLatestTurn(session, latest.turnId, latest.domainStatus === "completed");
    if (!request || request !== readingStore.latestRequest || requestedTurn.value) return;
    const anchor = [...(conversationScroller.value?.querySelectorAll<HTMLElement>("[data-turn-id]") ?? [])]
      .find(element => element.dataset.turnId === latest.turnId);
    if (!anchor) return;
    scrollToAnchor(anchor);
    anchoredSidebarSession = session.sessionId;
    readingStore.finishLatest(request.id, session, latest.turnId, latest.domainStatus === "completed");
  },
  { flush: "post", immediate: true },
);

async function locateRequestedTurn() {
  const turnId = requestedTurn.value; const session = routeSessionId.value;
  const context = chatStore.context?.contextId; const epoch = ++locationEpoch;
  if (!turnId || !session || chatStore.selectedSessionId !== session || !context || !chatStore.history) return;
  locatingTurn.value = true; turnLocationNotice.value = "正在定位本次运行对应的轮次…";
  const current = () => epoch === locationEpoch && routeSessionId.value === session && requestedTurn.value === turnId && chatStore.context?.contextId === context;
  try {
    const result = await locateChatTurn({ current, found: () => selectConversationTurn(chatStore.conversationState, session, turnId) !== null,
      cursor: () => chatStore.history?.nextCursor, loadOlder: () => chatStore.loadOlderHistory() });
    if (!current()) return;
    if (result === "found") {
      timelineFrameProjection.push(chatStore.conversationState, false);
      await nextTick();
      const element = conversationScroller.value?.querySelector<HTMLElement>(`[data-turn-id="${turnId}"]`);
      if (element) { scrollToAnchor(element); turnLocationNotice.value = "已定位本次运行对应的轮次。"; }
      else turnLocationNotice.value = "已读取目标轮次，暂未呈现，请重新定位。";
    } else turnLocationNotice.value = result === "more" ? "目标轮次较早，可继续有界加载定位。" : "目标轮次尚未加载或已不可用，没有使用最新轮次替代。";
  } catch { if (current()) turnLocationNotice.value = "对应轮次读取失败，可重试定位。"; }
  finally { if (current()) locatingTurn.value = false; }
}
watch([requestedTurn, routeSessionId, () => chatStore.context?.contextId, () => chatStore.selectedSessionId, () => chatStore.history !== null], () => {
  locationEpoch++; locatingTurn.value = false; turnLocationNotice.value = "";
  if (requestedTurn.value) void locateRequestedTurn();
}, { flush: "post", immediate: true });
onBeforeUnmount(() => { locationEpoch++; });

function captureError(error: unknown): void {
  if (error instanceof ExpertClientError) { transientNotice.value = expertErrorMessage(error.code); return; }
  if (error instanceof MarketChatError) { transientNotice.value = marketChatErrorMessage(error); return; }
  actionErrorCode.value = error instanceof ChatClientError
    ? error.shape.code
    : "chat_temporarily_unavailable";
}

function decideApproval(change: ChatApprovalDecisionChange): void {
  void chatStore.decideApproval(change);
}

async function pickAttachments(): Promise<void> {
  if (!attachmentInteractionAllowed.value) return;
  actionErrorCode.value = null;
  transientNotice.value = null;
  try {
    await chatStore.pickAttachments();
  } catch {
    return;
  }
}

async function importDroppedAttachments(paths: readonly string[]): Promise<void> {
  if (!attachmentInteractionAllowed.value || paths.length === 0) return;
  actionErrorCode.value = null;
  transientNotice.value = null;
  try {
    await chatStore.importAttachmentPaths(paths);
  } catch {
    return;
  }
}

function composerContainsPhysicalPosition(position: { x: number; y: number }): boolean {
  if (!Number.isFinite(position.x) || !Number.isFinite(position.y)) return false;
  const composer = document.querySelector<HTMLElement>(".chat-composer");
  if (!composer) return false;
  const bounds = composer.getBoundingClientRect();
  // Wry reports macOS drag positions in the WebView's AppKit point coordinates.
  return position.x >= bounds.left && position.x <= bounds.right &&
    position.y >= bounds.top && position.y <= bounds.bottom;
}

async function removeAttachment(attachmentId: string): Promise<void> {
  actionErrorCode.value = null;
  try {
    await chatStore.removeDraftAttachment(attachmentId);
  } catch {
    return;
  }
}

function dismissAttachmentImport(operationId: string): void {
  chatStore.dismissAttachmentImportAttempt(operationId);
}

async function pickProject(): Promise<void> {
  actionErrorCode.value = null;
  transientNotice.value = null;
  try {
    const project = await chatStore.pickProject();
    if (project && routeSessionId.value === null && !isDraftMode.value) {
      selectedProjectId.value = project.projectId;
      void workspacePicker.refresh();
    }
  } catch (error: unknown) {
    captureError(error);
  }
}

async function submit(recoverExpert = false): Promise<void> {
  if (submitRequested.value || submitting.value || (!recoverExpert && !models.ready.value)) return;
  submitRequested.value = true;
  try {
    await submitDraft(recoverExpert);
  } finally {
    submitRequested.value = false;
  }
}
async function submitDraft(recoverExpert: boolean): Promise<void> {
  if (isDraftMode.value) {
    const target = composerDraftTargetKey.value;
    const result = await draft.submit(prompt.value, models.intent.value);
    if (result && "conversation_id" in result) {
      composerDrafts.value = clearChatComposerDraft(composerDrafts.value, target);
      models.resetNew();
      await openDraftConversation(result.conversation_id);
    }
    return;
  }
  if (!normalPurposeReady.value || (!recoverExpert && !permissionCanSend.value)) return;
  if (!recoverExpert && !expertSendReady.value) return;
  const frozenExpert = recoverExpert ? expertSubmission.value : undefined;
  if (recoverExpert && !frozenExpert) return;
  let turnExpert = frozenExpert
    ? { expectedBindingRevision: frozenExpert.expectedBindingRevision, expert: frozenExpert.expert }
    : expertIntent.value;
  expertSubmitError.value = null;
  const draftTargetAtStart = composerDraftTargetKey.value;
  const draftTextAtStart = prompt.value;
  const contextAtStart = chatStore.context?.contextId;
  const pickedSkills = skillSelection.value;
  const connectorRefs = () => JSON.stringify(connectorSelection.value.map(item => item.reference));
  const connectorsAtStart = connectorRefs();
  const routeAtStart = route.fullPath;
  const profileAtStart = models.profile.value;
  const projectAtStart = availableProjectId.value;
  const attachmentIds = () => chatStore.draftAttachments.map(item => item.attachmentId).join(",");
  const attachmentsAtStart = attachmentIds();
  const currentDraft = () => {
    if (route.fullPath !== routeAtStart || composerDraftTargetKey.value !== draftTargetAtStart || chatStore.context?.contextId !== contextAtStart) return false;
    if (!sameExpertTurnIntent(turnExpert, expertIntent.value)) {
      transientNotice.value = "专家选择已变化，已保留草稿，请核对当前专家后发送。";
      return false;
    }
    return prompt.value === draftTextAtStart && skillSelection.value === pickedSkills && connectorRefs() === connectorsAtStart &&
      models.profile.value === profileAtStart && availableProjectId.value === projectAtStart && attachmentIds() === attachmentsAtStart;
  };
  const permission = permissions.state.value;
  if (!recoverExpert && !isSessionRoute.value && permission?.mode === "full" && !permission.fullAccessConfirmed) {
    if (!prepareConnectorSubmit()) return;
    if (!await newChatPermissionControl.value?.requestFullAccess() || !currentDraft() ||
      !permissionCanSend.value || permissions.state.value?.mode !== "full") return;
    if (!await permissions.setMode("full", true) || !currentDraft() || !permissionCanSend.value) return;
    const modelReady = await models.readyAfterRefresh();
    if (!currentDraft() || !permissionCanSend.value || permissions.state.value?.mode !== "full" || !permissions.state.value.fullAccessConfirmed) return;
    if (!modelReady) {
      transientNotice.value = "完全访问已确认，模型尚未就绪，原消息已保留在草稿中。";
      return;
    }
  }
  const turnSkills = [...pickedSkills];
  let toolNotice = "";
  let addressesSkill = false;
  transientNotice.value = null;
  if (!recoverExpert && skillMarketplaceUiEnabled) {
    const resolve = () => explicitSkillInvocation(draftTextAtStart, skills.skills, pickedSkills);
    const initial = resolve();
    const catalogReady = () => skills.phase === "ready" || skills.phase === "empty";
    const hasSkillRequest = Boolean(pickedSkills.length || initial.mentions.length || initial.nativeMentions.length || initial.issue);
    if (hasSkillRequest || skills.phase === "loading" || skills.phase === "idle" || (!catalogReady() && initial.directed)) {
      await skills.open(false);
      if (!currentDraft()) return;
      if ((skills.lastFailure || !catalogReady()) && (hasSkillRequest ||
        (expertsUiEnabled && explicitExpertInvocation(draftTextAtStart, expertResources.entries, selectedExpert.value).kind === "ambiguous"))) {
        skillFeedback.value = "暂时无法核对技能状态，请重试。";
        return;
      }
      const named = resolve();
      if (named.issue) { skillFeedback.value = named.issue; return; }
      addressesSkill = named.addressesFirst;
      // A picker choice fixes the identity and version even if the text also names it.
      const removed = [...initial.mentions, ...initial.nativeMentions].filter(skill => !skills.skills.some(current => current.id === skill.id));
      for (const skill of named.mentions) {
        if (!turnSkills.some(picked => picked.id === skill.id)) turnSkills.push(skill);
      }
      for (const skill of [...turnSkills, ...named.nativeMentions, ...removed]) {
        const issue = skills.operations[skill.id] ? "技能正在更新，请稍后重试" : selectedSkillIssue(skill, skills.skills);
        if (issue) { skillFeedback.value = namedSkillIssue(skill.displayName, issue); return; }
      }
      const requested = new Set([...turnSkills, ...named.nativeMentions].map(skill => skill.id));
      toolNotice = skills.skills.filter(skill => requested.has(skill.id)).map(skillInvocationToolNotice).filter(Boolean).join("\n");
    }
  }
  if (!recoverExpert && expertsUiEnabled && !addressesSkill) {
    const named = explicitExpertInvocation(draftTextAtStart, expertResources.entries, selectedExpert.value);
    if (named.kind === "ambiguous") {
      transientNotice.value = "请从专家选择器中选定要使用的专家，再发送这条消息。";
      return;
    }
    if (named.kind === "select") {
      if (!await expertPicker.select(named.entry)) {
        transientNotice.value = expertPicker.error.value ?? "专家选择未完成，请检查专家状态后再发送。";
        return;
      }
      // This successful text selection is the only binding change initiated by
      // this send. Freeze it before waiting for the normal model-catalog refresh.
      const applied = expertIntent.value;
      if (applied?.expert?.expertId !== named.entry.display.expertId || applied.expert.version !== named.entry.display.version) {
        transientNotice.value = "已保留草稿，请核对当前专家后发送。";
        return;
      }
      turnExpert = applied;
      await nextTick();
      if (!models.ready.value) await models.refresh();
      if (!currentDraft() || !expertSendReady.value || !permissionCanSend.value || !models.ready.value) {
        transientNotice.value = "已保留草稿，请核对当前专家、模型和附件后发送。";
        return;
      }
    }
  }
  if (!recoverExpert && (!currentDraft() || !normalPurposeReady.value ||
    !permissionCanSend.value || !models.ready.value || !expertSendReady.value)) return;
  if (!recoverExpert && !prepareConnectorSubmit()) return;
  const focusSnapshot: ChatComposerFocusSnapshot | null = composer.value?.captureInputFocus() ?? null;
  submitting.value = true;
  actionErrorCode.value = null;
  transientNotice.value = null;
  skillFeedback.value = "";
  let focusRestoreTarget = draftTargetAtStart;
  const sameTarget = () => route.fullPath === routeAtStart && chatStore.context?.contextId === contextAtStart;
  function reportNotAccepted(): void {
    if (sameTarget() && !(turnExpert && expertSubmission.value)) actionErrorCode.value = chatStore.lastErrorCode ?? "chat_host_not_ready";
  }
  const marketSelection = frozenExpert?.submission.selection ?? (marketConnectorsEnabled && (connectorSelection.value.length > 0 || marketChat.managed.value)
    ? connectorSelection.value.map(item => ({ ...item.reference })) : undefined);
  try {
    const legacyMentions = import.meta.env.VITE_YIJIE_FEAT174_NATIVE_SKILLS !== "true" || !nativeSkillInputEnabled();
    const submission = prepareSkillText(draftTextAtStart, recoverExpert ? [] : turnSkills, legacyMentions);
    function rememberSkillUse(sessionId: string, turnId: string): void {
      if (recoverExpert) return;
      rememberSubmittedSkillText(sessionId, turnId, submission, pickedSkills.length);
      if (toolNotice && contextAtStart && contextAtStart === chatStore.context?.contextId) {
        skillToolNotices.set(sessionId, { ...skillToolNotices.get(sessionId), [turnId]: toolNotice });
      }
    }
    const input = submission.text;
    const selectedRefs = nativeSkillInputEnabled() && !recoverExpert ? compileSelectedSkillRefs(turnSkills) : undefined;
    if (isSessionRoute.value) {
      const result = await (selectedRefs?.length
        ? chatStore.submitTurnWithResult(input, frozenExpert?.submission.intent ?? models.intent.value ?? undefined, marketSelection, turnExpert, selectedRefs)
        : turnExpert !== undefined
        ? chatStore.submitTurnWithResult(input, frozenExpert?.submission.intent ?? models.intent.value ?? undefined, marketSelection, turnExpert)
        : marketSelection !== undefined
        ? chatStore.submitTurnWithResult(input, models.intent.value ?? undefined, marketSelection)
        : models.intent.value ? chatStore.submitTurnWithResult(input, models.intent.value) : chatStore.submitTurnWithResult(input));
      if (result.status !== "local_durable_accepted") {
        reportNotAccepted();
        return;
      }
      rememberSkillUse(result.sessionId, result.turnId);
      if (
        chatComposerDraftKeyFromTarget(result.draftTarget) !== draftTargetAtStart ||
        composerDraftTargetKey.value !== draftTargetAtStart
      ) return;
      composerDrafts.value = clearChatComposerDraft(composerDrafts.value, draftTargetAtStart);
      sharedDrafts.clearSkills(draftTargetAtStart);

      if (turnExpert) chatExperts.acknowledgeSubmission(result.operationId);
      submittedTurnAnchor.value = { sessionId: result.sessionId, turnId: result.turnId, contextId: contextAtStart };
      return;
    }
    const result = await (selectedRefs?.length
      ? chatStore.createSessionWithResult(frozenExpert ? frozenExpert.submission.projectId : availableProjectId.value, input, frozenExpert?.submission.intent ?? models.intent.value ?? undefined, marketSelection, turnExpert, selectedRefs)
      : turnExpert !== undefined
      ? chatStore.createSessionWithResult(frozenExpert ? frozenExpert.submission.projectId : availableProjectId.value, input, frozenExpert?.submission.intent ?? models.intent.value ?? undefined, marketSelection, turnExpert)
      : marketSelection !== undefined
      ? chatStore.createSessionWithResult(availableProjectId.value, input, models.intent.value ?? undefined, marketSelection)
      : models.intent.value ? chatStore.createSessionWithResult(availableProjectId.value, input, models.intent.value) : chatStore.createSessionWithResult(availableProjectId.value, input));
    if (result.status !== "local_durable_accepted") {
      reportNotAccepted();
      return;
    }
    rememberSkillUse(result.sessionId, result.turnId);
    if (
      chatComposerDraftKeyFromTarget(result.draftTarget) !== draftTargetAtStart ||
      composerDraftTargetKey.value !== draftTargetAtStart
    ) return;
    composerDrafts.value = clearChatComposerDraft(composerDrafts.value, draftTargetAtStart);
    sharedDrafts.clearSkills(draftTargetAtStart);
    if (marketConnectorsEnabled) {
      sharedDrafts.setSelection(chatComposerDraftKey(result.sessionId), sharedDrafts.selection(draftTargetAtStart));
      sharedDrafts.clearSelection(draftTargetAtStart);
    }
    if (turnExpert) { sharedDrafts.setExpert("new", null); chatExperts.acknowledgeSubmission(result.operationId); }
    models.resetNew();
    shopPreview.adoptNewChat(result.sessionId);
    await router.push(`/chat/${result.sessionId}`);
    if (routeSessionId.value === result.sessionId) submittedTurnAnchor.value = { sessionId: result.sessionId, turnId: result.turnId, contextId: contextAtStart };
    focusRestoreTarget = chatComposerDraftKey(result.sessionId);
  } catch (error: unknown) {
    if (sameTarget()) {
      if (error instanceof InsufficientPersonalCredits) {
        creditDialogContext = contextAtStart;
        creditDialogRoute = routeAtStart;
        insufficientCredits.value = error;
      } else if (error instanceof PersonalSendAlreadyProcessed) {
        transientNotice.value = "这次发送已有受理记录。请核对原会话的执行状态，草稿已保留。";
      } else if (turnExpert && error instanceof ExpertClientError) {
        // A failed check cannot turn a retained original into a definite rejection.
        if (!expertSubmission.value || !["outcome_unknown", "operation_pending", "temporarily_unavailable"].includes(error.code)) {
          expertSubmitError.value = error.code;
        }
      } else if (!(turnExpert && expertSubmission.value)) captureError(error);
    }
  } finally {
    submitting.value = false;
    await nextTick();
    if (
      !insufficientCredits.value && focusSnapshot !== null &&
      composerDraftTargetKey.value === focusRestoreTarget &&
      !timelineSelectionActive()
    ) composer.value?.restoreInputFocus(focusSnapshot);
  }
}

function chatComposerDraftKeyFromTarget(target: ChatDraftTarget) {
  return chatComposerDraftKey(target.type === "session" ? target.sessionId : null);
}

async function interrupt(): Promise<void> {
  actionErrorCode.value = null;
  try {
    await chatStore.interruptSelected();
  } catch (error: unknown) {
    captureError(error);
  }
}

async function recoverReadiness(): Promise<void> {
  actionErrorCode.value = null;
  transientNotice.value = null;
  try {
    const recovery = chatStore.localReadiness?.recovery;
    if (recovery === "start_or_retry" || recovery === "retry") await chatStore.requestLocalRecovery();
    else await chatStore.refreshLocalReadiness();
  } catch (error: unknown) {
    captureError(error);
  }
}

async function handleStableErrorAction(): Promise<void> {
  const code = actionErrorCode.value ?? chatStore.lastErrorCode;
  if (code === "chat_resource_not_found") {
    if (route.path !== "/chat") return void router.replace("/chat");
    await chatStore.clearSelectedSession();
    return;
  }
  if (code === "chat_project_invalid") return void pickProject();
  if (code === "chat_context_invalid" || code === "chat_unauthenticated") {
    if (!personalLoginEnabled) return void router.replace("/settings");
    await permissionScope.refresh();
    if (permissionScope.isReady && await retryChatAuthority()) actionErrorCode.value = null;
    return;
  }
  if (chatStore.context === null && chatStore.lastBindFailureStage !== null) {
    actionErrorCode.value = null;
    transientNotice.value = null;
    await retryChatAuthority();
    return;
  }
  if (chatStore.selectedSessionId !== null && chatStore.selectedAccessMode === null) {
    await chatStore.selectSession(chatStore.selectedSessionId);
    return;
  }
  if (chatStore.selectedAccessMode === "history-only") {
    if (code === "chat_cleanup_incomplete") await chatStore.refreshSelectedCleanup();
    else await chatStore.resyncSelected();
    return;
  }
  if (!chatStore.draftTargetReady) {
    await chatStore.retryDraftRecovery();
    return;
  }
  if (code === "chat_protocol_error" || code === "chat_cursor_invalid" || code === "chat_conflict") {
    await chatStore.resyncSelected();
    return;
  }
  if (code === "chat_cleanup_incomplete") {
    await chatStore.refreshSelectedCleanup();
    return;
  }
  await recoverReadiness();
}

async function loadReasoning(turn: ChatHistoryTurn): Promise<void> {
  if (reasoningLoading.value.has(turn.turnId) || reasoningItems.value[turn.turnId]) return;
  reasoningLoading.value = new Set([...reasoningLoading.value, turn.turnId]);
  const selectedAtStart = chatStore.selectedSessionId;
  try {
    const items = await chatStore.loadReasoning(turn.turnId);
    if (chatStore.selectedSessionId !== selectedAtStart) return;
    reasoningItems.value = Object.freeze({ ...reasoningItems.value, [turn.turnId]: items });
    reasoningFailed.value = new Set([...reasoningFailed.value].filter((id) => id !== turn.turnId));
  } catch {
    reasoningFailed.value = new Set([...reasoningFailed.value, turn.turnId]);
  } finally {
    reasoningLoading.value = new Set([...reasoningLoading.value].filter((id) => id !== turn.turnId));
  }
}

async function loadOlderHistory(): Promise<void> {
  actionErrorCode.value = null;
  try {
    await preservePositionWhile(() => chatStore.loadOlderHistory());
  } catch (error: unknown) {
    captureError(error);
  }
}

async function refreshCleanup(): Promise<void> {
  try {
    if (chatStore.cleanupStatus?.outcomeCode === "retry_limit_exceeded") {
      await chatStore.deleteSelected();
    } else {
      await chatStore.refreshSelectedCleanup();
    }
  } catch (error: unknown) {
    captureError(error);
  }
}

function showUnsupportedInput(message: string): void {
  transientNotice.value = message;
}








function itemCopyText(item: ConversationTimelineItemViewModel): string {
  return copyableTimelineItemText(item) ?? "";
}

function artifactsForTimelineReference(
  item: ConversationTimelineItemViewModel,
  block: ConversationTimelineArtifactReferenceContentBlock,
) {
  const authority = artifactStore.authority;
  const context = chatStore.context;
  const selectedSessionId = chatStore.selectedSessionId;
  if (readingFromCache.value && context && item.threadId === selectedSessionId) {
    const records = readingHistory.value?.turns.find(turn => turn.turnId === item.turnId)?.artifacts ?? [];
    // The history adapter keeps the last snapshot for each registered item ID.
    const record = [...records].reverse().find(artifact => artifact.artifactId === block.artifactId);
    return record ? [createArtifactProjection(item.threadId, item.turnId, record)] : [];
  }
  if (
    authority === null ||
    context === null ||
    selectedSessionId === null ||
    authority.contextId !== context.contextId ||
    authority.sessionId !== selectedSessionId ||
    item.threadId !== selectedSessionId
  ) return Object.freeze([]);
  const record = artifactStore.artifactsForTurn(item.threadId, item.turnId)
    .find(artifact => artifact.artifactId === block.artifactId);
  return record ? [record] : [];
}

async function installDragDropListener(): Promise<void> {
  try {
    // File drops originate from the WebView. A Window-only subscription misses
    // WebView-targeted events in the current native runtime.
    const unlisten = await getCurrentWebview().onDragDropEvent((event) => {
      if (!attachmentInteractionAllowed.value) {
        dragActive.value = false;
        return;
      }
      if (event.payload.type === "enter" || event.payload.type === "over") {
        dragActive.value = composerContainsPhysicalPosition(event.payload.position);
        return;
      }
      dragActive.value = false;
      if (event.payload.type === "drop" && composerContainsPhysicalPosition(event.payload.position)) {
        void importDroppedAttachments(event.payload.paths);
      }
    });
    if (dragDropDisposed) unlisten();
    else dragDropUnlisten = unlisten;
  } catch {
    dragActive.value = false;
  }
}

onMounted(() => {
  if (marketConnectorsEnabled) {
    observeConnectorOperations();
    window.addEventListener("focus", refreshConnectorsOnFocus);
    document.addEventListener("visibilitychange", observeConnectorOperations);
  }
  dragDropDisposed = false;
  updateScrollPosition();
  void installDragDropListener();
  document.addEventListener("selectionchange", flushTimelineAfterSelection);
  if (isSessionRoute.value) void nextTick(() => {
    if (!requestedTurn.value && readingStore.latestRequest?.sessionId !== routeSessionId.value
      && anchoredSidebarSession !== routeSessionId.value) scrollToBottom();
  });
});

onBeforeUnmount(() => {
  if (marketConnectorsEnabled) {
    connectors.setOperationObservation(false);
    window.removeEventListener("focus", refreshConnectorsOnFocus);
    document.removeEventListener("visibilitychange", observeConnectorOperations);
  }
  dragDropDisposed = true;
  dragDropUnlisten?.();
  dragDropUnlisten = null;
  document.removeEventListener("selectionchange", flushTimelineAfterSelection);
  timelineFrameProjection.dispose();
});
defineExpose({ committingDraft: computed(() => submitRequested.value || composerSubmissionState.value !== "idle") });
</script>

<template>
  <section v-if="!isSessionRoute" class="chat-entry" :class="{ 'chat-entry--conversation': skillNotice }" :aria-label="skillNotice ? '新对话' : undefined" :aria-labelledby="skillNotice ? undefined : 'new-task-title'" @focusin="handleEntryFocus" @pointerdown="homeOpening?.finish()">
    <div class="chat-entry__content">
      <section v-if="skillNotice" class="chat-entry__skill-conversation" role="log" aria-label="任务对话记录">
        <ChatSkillNotice :message="skillNotice" @manage="manageSkills" />
      </section>
      <ChatHomeOpening v-else ref="homeOpening" :skip-animation="prompt.length > 0 || chatStore.draftAttachments.length > 0 || submitting || dragActive || Boolean(stableError)" @started="homeOpeningDone = false" @settled="homeOpeningDone = true" />

      <div v-if="stableError" class="chat-notice" :class="`chat-notice--${stableError.tone}`" role="alert">
        <YjIcon :name="stableError.tone === 'error' ? 'warning' : 'pending'" size="lg" :tone="stableError.tone === 'error' ? 'error' : 'warning'" />
        <div class="chat-notice__copy">
          <strong>{{ stableError.title }}</strong>
          <span>{{ stableError.detail }}</span>
        </div>
        <button v-if="stableError.actionLabel" class="chat-notice__action yj-control" type="button" @click="handleStableErrorAction">
          {{ stableError.actionLabel }}
        </button>
      </div>
      <p v-if="transientNotice" class="chat-entry__unsupported" role="alert">{{ transientNotice }}</p>

      <p v-if="!isDraftMode && runtimePermissionsEnabled && permissions.error.value" class="chat-workspace__composer-error" role="alert">{{ permissions.error.value }} <button type="button" @click="permissions.refresh">重试</button></p>
      <ScheduledDraftPanel v-if="isDraftMode" ref="draftPanel" :model="draft" @accepted="openDraftConversation" @view-plan="viewDraftPlan" @recover="recoverDraft" />
      <p v-if="chatModelsEnabled && (models.error.value || models.notice.value)" class="chat-workspace__composer-note chat-workspace__model-notice" role="status">
        {{ models.error.value || models.notice.value }}
        <button v-if="models.error.value" type="button" class="yj-control" :disabled="modelBlocked || models.saving.value || models.loading.value" @click="models.retry">{{ models.retryLabel.value }}</button>
      </p>
      <ChatSubmissionNotice v-if="submissionNotice" :notice="submissionNotice" :disabled="submitRequested"
        :recoverable="!!expertRecoveryOperation" :recovery-disabled="expertRecoveryBlocked" @recover="recoverExpertBinding" />
      <ChatDeliveryControl v-if="kimiK31Candidate && chatModelsEnabled && !isDraftMode && normalPurposeReady && routeSessionId && chatStore.hasAction('read_sessions')" :states="delivery.states.value" :loading="delivery.loading.value" :cancelling="delivery.cancelling.value" :can-cancel="chatStore.hasAction('interrupt_turn')" :error="delivery.error.value" :notice="delivery.notice.value" @refresh="delivery.refresh" @cancel="delivery.cancel" />
      <ChatComposer
        :read-attachment-presentation="readAttachmentPresentation"
        :presentation-scope="attachmentPresentationScope"
        ref="composer"
        v-model="prompt"
        mode="new"
        :text-locked="!!expertSubmission"
        :experts-available="expertsUiEnabled && !isDraftMode && permissionScope.hasCapability('plugin.read')"
        :projects="chatStore.projects"
        :selected-project-id="availableProjectId"
        :readiness="readiness"
        :text-only="isDraftMode"
        :connectors="connectorChips"
        :connector-selection-disabled="connectorSelectionLocked"
        @remove-connector="connectorSelectionChange($event, false)"
        :skills="skillChips"
        :skill-suggestions="skillSuggestions"
        @read-skill-suggestions="readSkillSuggestions"
        @insert-skill="addSkill"
        @edit-skill-draft="editSkillDraft"
        @remove-skill="removeSkill"
        :can-send="composerSendReadiness === 'ready'"
        :waiting-for-model="composerSendReadiness === 'pending'"
        :can-attach="attachmentInteractionAllowed"
        :submission-state="composerSubmissionState"
        :preparing-submit="submitRequested"
        :streaming="false"
        :recovery-available="canRecoverReadiness"
        :attachments="isDraftMode ? [] : chatStore.draftAttachments"
        :attachment-import-attempt="isDraftMode ? null : chatStore.attachmentImportAttempt"
        :attachment-importing="!isDraftMode && chatStore.attachmentImporting"
        :attachment-error-code="isDraftMode ? null : chatStore.attachmentErrorCode"
        :drag-active="dragActive"
        @pick-project="pickProject"
        @pick-attachments="pickAttachments"
        @remove-attachment="removeAttachment"
        @dismiss-attachment-import="dismissAttachmentImport"
        @show-permission="permissionDialogOpen = true"
        @submit="submit"
        @recover="recoverReadiness"
        @unsupported-input="showUnsupportedInput"
      >
        <template v-if="!isDraftMode" #home-decoration>
          <ChatHomeMascot :ready="homeOpeningDone" :skip-animation="prompt.length > 0 || chatStore.draftAttachments.length > 0 || submitting || dragActive || Boolean(stableError)" />
        </template>
        <template v-if="!isDraftMode" #workspace-control>
          <ChatWorkspaceControl
            :entries="workspacePicker.entries.value" :selected-project-id="availableProjectId"
            :disabled="expertBusy || composerSubmissionState !== 'idle' || workspacePicker.creating.value || !chatStore.context?.allowedActions.includes('use_project')"
            :loading="workspacePicker.loading.value" :error="workspacePicker.error.value" :root-path="workspacePicker.rootPath.value"
            :create-open="workspacePicker.createOpen.value" :creating="workspacePicker.creating.value" :create-error="workspacePicker.createError.value"
            @refresh="workspacePicker.refresh" @select="selectedProjectId = $event" @open-local="pickProject"
            @update:create-open="workspacePicker.setCreateOpen" @create="workspacePicker.create"
          />
        </template>
        <template v-if="selectedExpert" #expert-control><ChatExpertChip :expert="selectedExpert" :disabled="expertRemovalBlocked || expertPicker.pending.value" :pending="expertBinding?.state === 'applying'" @details="showExpertDetails" @remove="removeExpert" /></template>
        <template v-if="expertsUiEnabled && !isDraftMode && permissionScope.hasCapability('plugin.read')" #expert-picker="{ close }">
          <ChatExpertControl :entries="expertResources.entries" :selected="selectedExpert" :disabled="expertRemovalBlocked || expertContextBlocked || expertPicker.pending.value" :loading="!expertResources.snapshot && expertResources.refreshing" :refreshing="!!expertResources.snapshot && expertResources.refreshing" :error="expertPicker.error.value ?? expertResources.error" :execution-available="expertResources.snapshot?.executionAvailable === true" :can-manage="expertResources.canManage" :busy-keys="expertResources.busy" :operation-errors="expertResources.operationErrors" :pending-keys="expertPendingKeys" @refresh="refreshExpertPicker" @select="selectExpert($event, close)" @close="close" @manage="browseExperts" />
        </template>
        <template v-if="!isDraftMode" #shop-control>
          <ChatShopControl :model="shopPreview" :disabled="composerSubmissionState !== 'idle'" />
        </template>
        <template v-if="!isDraftMode && marketConnectorsEnabled" #connector-control="{ close }">
          <ChatConnectorControl
            :entries="connectors.entries"
            :selected-ids="connectorSelection.map(item => item.serviceId)"
            :disabled="connectorSelectionLocked"
            :selection-available="connectors.selectionAvailable"
            :loading="connectors.refreshing"
            :error="connectors.error"
            :operation-errors="connectors.operationErrors"
            @selection-change="connectorSelectionChange"
            @close="close"
            @refresh="connectors.refresh"
            @retry="retryConnectorOperation"
            @manage="manageConnectors"
          />
        </template>
        <template v-if="!isDraftMode && skillMarketplaceUiEnabled" #skill-control="{ close, select }">
          <ChatSkillControl :entries="skills.skills" :selected-ids="skillSelection.map(skill => skill.id)" :disabled="skillPickerDisabled" :loading="skills.phase === 'loading'" :refreshing="skills.refreshing" :error="skillError" :operations="skills.operations" :operation-errors="skills.operationErrors" @refresh="refreshSkills" @select="select" @manage="manageSkills" @close="close" />
        </template>
        <template v-if="chatModelsEnabled" #model-control>
          <ChatModelControl :catalog="models.catalog.value" :profile="models.profile.value" :disabled="modelBlocked || models.selectionLocked.value" :disabled-reason="models.selectionLocked.value ? models.error.value : modelDisabledReason" :loading="models.loading.value" :saving="models.saving.value" @select="models.select" />
        </template>
        <template v-if="!isDraftMode && runtimePermissionsEnabled" #permission-control>
          <ChatPermissionControl ref="newChatPermissionControl" :state="permissions.state.value" :disabled="!permissions.ready.value || permissions.busy.value" :saving="permissions.saving.value" :loading="permissionLoading" @select="permissions.setMode" />
        </template>
      </ChatComposer>
    </div>
  </section>

  <ChatDocumentWorkspace v-else ref="previewWorkspace" :context-id="chatStore.context?.contextId ?? null" :scope-key="previewScope" :enabled="previewEnabled" @expanded="previewExpanded = $event" @restore-trigger="restorePreviewTrigger">
  <section class="chat-workspace" aria-labelledby="active-chat-title">
    <header class="chat-workspace__header" data-tauri-drag-region>
      <div class="chat-workspace__heading-copy">
        <h1 id="active-chat-title" class="chat-workspace__title">
          {{ selectedSession?.title ?? (isHistoryLoading ? "正在读取任务" : "任务对话") }}
        </h1>
        <p v-if="isDraftMode" class="chat-workspace__meta">定时任务草案 · 仅输入文本</p>
      </div>
      <div
        v-if="readiness.tone !== 'success' || readiness.actionLabel !== null"
        class="chat-workspace__header-status"
        :class="`chat-workspace__header-status--${readiness.tone}`"
      >
        {{ readiness.title }}
      </div>
      <YjTooltip v-if="previewEnabled && !previewExpanded" text="展开右侧面板"><button  ref="previewTrigger" type="button" class="yj-control yj-control--icon chat-workspace__preview-toggle" aria-label="展开右侧面板"  :aria-expanded="false" @click="previewWorkspace?.toggle()"><YjIcon name="previewSidebar" size="sm" tone="muted" :stroke-width="1.5" /></button></YjTooltip>
    </header>

    <div class="chat-workspace__conversation-wrap">
      <div
        ref="conversationScroller"
        class="chat-workspace__conversation"
        tabindex="-1"
        aria-label="任务对话记录"
        :aria-busy="isHistoryLoading || chatStore.phase === 'binding-pending' || chatStore.phase === 'resyncing'"
        @scroll="updateScrollPosition"
      >
        <div ref="conversationColumn" class="chat-workspace__column">
          <button
            v-if="chatStore.history?.nextCursor"
            class="chat-workspace__load-history"
            type="button"
            @click="loadOlderHistory"
          >读取更早的对话</button>

          <div
            v-if="permissionDenied"
            class="chat-notice chat-notice--error chat-workspace__permission-denied"
            role="alert"
          >
            <YjIcon name="warning" size="lg" tone="error" />
            <div class="chat-notice__copy">
              <strong>当前工作区权限不足</strong>
              <span>此页面暂不可用；已经确认的对话内容仍会保留显示。</span>
            </div>
          </div>

          <p v-if="requestedTurn" class="chat-entry__unsupported" role="status">{{ turnLocationNotice || '等待对应对话与轮次加载…' }} <button type="button" class="chat-notice__action yj-control" :disabled="locatingTurn" @click="locateRequestedTurn">{{ locatingTurn ? '定位中' : '定位本次轮次' }}</button></p>
          <ChatTimeline
            v-if="conversationTimeline"
            :timeline="conversationTimeline"
            :skill-catalog="skills.skills"
            :skill-tool-notices="routeSessionId ? skillToolNotices.get(routeSessionId) : undefined"
            :turn-timing-labels="turnTimingLabels"
            :delivered-artifact-turn-ids="deliveredArtifactTurnIds"
            :connector-names-by-turn="connectorNamesByTurn"
            :can-decide-approvals="chatStore.canDecideApprovals"
            :approval-authority-revision="chatStore.approvalAuthorityRevision"
            :approval-transients="chatStore.approvalTransients"
            @approval-decision="decideApproval"
          >
            <template v-if="isDraftMode" #structured-answer="{ turnId }">
              <p>本轮用于生成定时任务草案。计划是否保存以确认回执为准。</p>
              <button class="chat-notice__action yj-control" type="button" @click="draft.selectTurn(turnId)">查看本轮草案摘要</button>
            </template>
            <template #legacy-records="{ turnId }">
              <template v-for="turn in displayTurns.filter(t => t.turnId === turnId && (!('projectionAuthority' in t) || t.projectionAuthority === 'legacy'))" :key="turn.turnId">
                <ChatReasoningDisclosure v-if="turn.reasoning.length > 0" :disclosure-id="`legacy-reasoning-${turn.turnId}`" :metadata="turn.reasoning" :items="reasoningItems[turn.turnId] ?? []" :loading="reasoningLoading.has(turn.turnId)" @load="loadReasoning(turn)" />
                <p v-if="reasoningFailed.has(turn.turnId)" role="alert">旧版推理记录读取失败，请重新展开后再试。</p>
              </template>
            </template>
            <template #item-actions="{ item }">
              <time v-if="item.presentation === 'user_message' && userMessageTimes[item.turnId]"

                :datetime="userMessageTimes[item.turnId]!.datetime"

              >{{ userMessageTimes[item.turnId]!.label }}</time>
              <ChatAnswerActions v-if="item.kind === 'assistant_message'"
                :identity="`${chatStore.context?.contextId}:${item.identity}`" :adapter="browserChatClipboardAdapter" :text="itemCopyText(item)"
                :model-profile-id="turnModels[item.turnId]" :completed-at="nativeCompletedAt(turnTimingFacts[item.turnId])">
                <template v-if="dailyProductEnabled && creditAnswerIds.has(item.identity)" #credits>
                  <ChatTurnCredits :turn-id="item.turnId" />
                </template>
              </ChatAnswerActions>
              <ChatCopyAction
                v-else-if="itemCopyText(item)"
                :adapter="browserChatClipboardAdapter"
                :text="itemCopyText(item)"
                :kind="item.presentation === 'user_message' ? 'user-message' : 'text'"
              />
            </template>
            <template #code-actions="{ text }">
              <ChatCopyAction
                :adapter="browserChatClipboardAdapter"
                :text="text"
                kind="code"
              />
            </template>
            <template #attachment-reference="{ block }">
              <ChatAttachmentImage v-if="block.mediaType.startsWith('image/')" :key="`${sentImageScope}:${block.attachmentId}`" :attachment-id="block.attachmentId" :name="block.name" :status="block.status" :scope-key="sentImageScope" :disabled="!previewEnabled" :read-presentation="readSentImagePresentation" />
              <ChatAttachmentChip v-else :attachment-id="block.attachmentId" :name="block.name" :media-type="block.mediaType" :status="block.status" :open-preview="attachmentPreview(block)" />
            </template>
            <template #artifact-reference="{ item, block }">
              <template
                v-for="artifacts in [artifactsForTimelineReference(item, block)]"
                :key="artifacts[0]?.artifactId ?? block.identity"
              >
                <ChatArtifactList
                  v-if="chatStore.context && artifacts.length > 0"
                  :artifacts="artifacts"
                  :generation-unconfirmed="!item.busy"
                  :user-request="mediaPresentation.requests[item.turnId]"
                  :context-id="chatStore.context.contextId"
                  :native-client="chatArtifactNativeClient"
                  :video-native-client="chatArtifactVideoNativeClient"
                  :file-native-client="chatArtifactFileNativeClient"
                  :open-file="previewEnabled ? openArtifactFile : undefined"
                  :report-native-client="chatArtifactReportNativeClient"
                />
                <span v-else class="chat-timeline__artifact-fallback">
                  <YjIcon name="file" size="sm" tone="muted" />
                  {{ block.label ?? "生成内容" }}
                </span>
              </template>
            </template>
          </ChatTimeline>

          <template v-else>
            <div v-if="isHistoryLoading" class="chat-empty" role="status">
              <span class="chat-empty__loader" aria-hidden="true" />
              <strong>正在读取本地对话</strong>
              <span>只会加载当前任务的对话记录。</span>
            </div>

            <div v-else-if="stableError && !permissionDenied" class="chat-notice chat-notice--error" role="alert">
              <YjIcon name="warning" size="lg" tone="error" />
              <div class="chat-notice__copy">
                <strong>{{ stableError.title }}</strong>
                <span>{{ stableError.detail }}</span>
              </div>
              <button v-if="stableError.actionLabel" class="chat-notice__action yj-control" type="button" @click="handleStableErrorAction">
                {{ stableError.actionLabel }}
              </button>
            </div>

            <div v-else class="chat-empty" role="status">
              <YjIcon name="assistant" size="xl" tone="muted" />
              <strong>{{ chatStore.selectedSessionId ? "正在同步对话状态" : "对话正在准备" }}</strong>
              <span>{{ chatStore.selectedSessionId ? "已确认内容会在领域状态就绪后显示。" : "选择工作空间并输入任务，内容会按轮次显示在这里。" }}</span>
            </div>
          </template>

          <div v-if="cleanup" class="chat-notice" :class="`chat-notice--${cleanup.tone}`" role="status">
            <YjIcon :name="cleanup.tone === 'error' ? 'warning' : 'pending'" size="lg" :tone="cleanup.tone === 'error' ? 'error' : 'warning'" />
            <div class="chat-notice__copy">
              <strong>{{ cleanup.title }}</strong>
              <span>{{ cleanup.detail }}</span>
            </div>
            <button v-if="cleanup.actionLabel" class="chat-notice__action yj-control" type="button" @click="refreshCleanup">{{ cleanup.actionLabel }}</button>
          </div>
          <MarketChatActivity
            v-if="!isDraftMode && marketConnectorsEnabled"
            :observation="marketChat.observation.value"
            :connected="marketChat.connected.value"
            :refreshing="marketChat.refreshing.value"
            :deciding="marketChat.deciding.value"
            :error="marketChat.error.value"
            :actionable="marketChat.actionable"
            :live-native-turn-id="liveNativeTurnId"
            @refresh="marketChat.refresh"
            @decision="marketChat.decide"
          />
          <ChatSkillNotice v-if="skillNotice" :message="skillNotice" @manage="manageSkills" />
        </div>
      </div>

      <ChatScrollToBottomButton
        v-if="showBottomButton"
        class="chat-workspace__bottom-button"
        @click="scrollToBottom(true)"
      />
    </div>

    <footer class="chat-workspace__composer">
      <ChatUserInput v-if="activeUserInput" :key="userInput.formKey.value" :request="activeUserInput" :disabled="userInput.blocked.value" :submitting="userInput.submitting.value" :revalidating="userInput.revalidating.value" @interact="userInput.touch" @answer="userInput.answer" />
      <p v-if="userInput.error.value" class="chat-workspace__composer-error" role="alert">{{ userInput.error.value }} <button type="button" :disabled="userInput.loading.value" @click="userInput.refresh">重新读取</button></p>
      <p v-else-if="userInput.notice.value" class="chat-workspace__composer-note" role="status">{{ userInput.notice.value }} <button type="button" @click="userInput.dismissNotice">知道了</button></p>
      <p
        v-if="chatStore.selectedAccessMode === 'history-only'"
        class="chat-workspace__composer-note"
        role="status"
      >此任务仅保留本地历史记录，当前无法继续发送。</p>
      <p v-if="stableError && !permissionDenied" class="chat-workspace__composer-error" role="alert">
        <strong>{{ stableError.title }}</strong> {{ stableError.detail }}
        <button v-if="stableError.actionLabel" type="button" @click="handleStableErrorAction">{{ stableError.actionLabel }}</button>
      </p>
      <p v-if="transientNotice" class="chat-workspace__composer-error" role="alert">{{ transientNotice }}</p>
      <p v-if="!isDraftMode && runtimePermissionsEnabled && permissions.error.value" class="chat-workspace__composer-error" role="alert">{{ permissions.error.value }} <button type="button" @click="permissions.refresh">重试</button></p>
      <ScheduledDraftPanel v-if="isDraftMode" ref="draftPanel" :model="draft" @accepted="openDraftConversation" @view-plan="viewDraftPlan" @recover="recoverDraft" />
      <p v-if="chatModelsEnabled && (models.error.value || models.notice.value)" class="chat-workspace__composer-note chat-workspace__model-notice" role="status">
        {{ models.error.value || models.notice.value }}
        <button v-if="models.error.value" type="button" class="yj-control" :disabled="modelBlocked || models.saving.value || models.loading.value" @click="models.retry">{{ models.retryLabel.value }}</button>
      </p>
      <ChatSubmissionNotice v-if="submissionNotice" :notice="submissionNotice" :disabled="submitRequested"
        :recoverable="!!expertRecoveryOperation" :recovery-disabled="expertRecoveryBlocked" @recover="recoverExpertBinding" />
      <RuntimeApprovalList v-if="showRuntimeApproval" :requests="permissions.approvals.value" :deciding="permissions.deciding.value" :connected="permissions.approvalsConnected.value && chatStore.hasAction('submit_turn')" @decision="permissions.decide" />
      <ChatComposer
        v-else
        :read-attachment-presentation="readAttachmentPresentation"
        :presentation-scope="attachmentPresentationScope"
        ref="composer"
        v-model="prompt"
        mode="reply"
        :compact="!!activeUserInput"
        :text-locked="!!expertSubmission"
        :experts-available="expertsUiEnabled && !isDraftMode && permissionScope.hasCapability('plugin.read')"
        :projects="chatStore.projects"
        :selected-project-id="selectedSession?.projectId ?? null"
        :active-project-name="activeProject?.safeName"
        :readiness="readiness"
        :text-only="isDraftMode"
        :connectors="connectorChips"
        :connector-selection-disabled="connectorSelectionLocked"
        @remove-connector="connectorSelectionChange($event, false)"
        :skills="skillChips"
        :skill-suggestions="skillSuggestions"
        @read-skill-suggestions="readSkillSuggestions"
        @insert-skill="addSkill"
        @edit-skill-draft="editSkillDraft"
        @remove-skill="removeSkill"
        :can-send="composerSendReadiness === 'ready'"
        :waiting-for-model="composerSendReadiness === 'pending'"
        :can-attach="attachmentInteractionAllowed"
        :submission-state="composerSubmissionState"
        :preparing-submit="submitRequested"
        :streaming="isStreaming"
        :recovery-available="canRecoverReadiness"
          :attachments="isDraftMode ? [] : chatStore.draftAttachments"
          :attachment-import-attempt="isDraftMode ? null : chatStore.attachmentImportAttempt"
          :attachment-importing="!isDraftMode && chatStore.attachmentImporting"
        :attachment-error-code="isDraftMode ? null : chatStore.attachmentErrorCode"
        :drag-active="dragActive"
        @pick-project="pickProject"
        @pick-attachments="pickAttachments"
        @remove-attachment="removeAttachment"
        @dismiss-attachment-import="dismissAttachmentImport"
        @show-permission="permissionDialogOpen = true"
        @submit="submit"
        @interrupt="interrupt"
        @recover="recoverReadiness"
        @unsupported-input="showUnsupportedInput"
      >
        <template v-if="selectedExpert" #expert-control><ChatExpertChip :expert="selectedExpert" :disabled="expertRemovalBlocked || expertPicker.pending.value" :pending="expertBinding?.state === 'applying'" @details="showExpertDetails" @remove="removeExpert" /></template>
        <template v-if="expertsUiEnabled && !isDraftMode && permissionScope.hasCapability('plugin.read')" #expert-picker="{ close }">
          <ChatExpertControl :entries="expertResources.entries" :selected="selectedExpert" :disabled="expertRemovalBlocked || expertContextBlocked || expertPicker.pending.value" :loading="!expertResources.snapshot && expertResources.refreshing" :refreshing="!!expertResources.snapshot && expertResources.refreshing" :error="expertPicker.error.value ?? expertResources.error" :execution-available="expertResources.snapshot?.executionAvailable === true" :can-manage="expertResources.canManage" :busy-keys="expertResources.busy" :operation-errors="expertResources.operationErrors" :pending-keys="expertPendingKeys" @refresh="refreshExpertPicker" @select="selectExpert($event, close)" @close="close" @manage="browseExperts" />
        </template>
        <template v-if="!isDraftMode" #shop-control>
          <ChatShopControl :model="shopPreview" :disabled="composerSubmissionState !== 'idle' || isStreaming || chatStore.selectedAccessMode === 'history-only'" />
        </template>
        <template v-if="!isDraftMode && marketConnectorsEnabled" #connector-control="{ close }">
          <ChatConnectorControl
            :entries="connectors.entries"
            :selected-ids="connectorSelection.map(item => item.serviceId)"
            :disabled="connectorSelectionLocked"
            :selection-available="connectors.selectionAvailable"
            :loading="connectors.refreshing"
            :error="connectors.error"
            :operation-errors="connectors.operationErrors"
            @selection-change="connectorSelectionChange"
            @close="close"
            @refresh="connectors.refresh"
            @retry="retryConnectorOperation"
            @manage="manageConnectors"
          />
        </template>
        <template v-if="!isDraftMode && skillMarketplaceUiEnabled" #skill-control="{ close, select }">
          <ChatSkillControl :entries="skills.skills" :selected-ids="skillSelection.map(skill => skill.id)" :disabled="skillPickerDisabled" :loading="skills.phase === 'loading'" :refreshing="skills.refreshing" :error="skillError" :operations="skills.operations" :operation-errors="skills.operationErrors" @refresh="refreshSkills" @select="select" @manage="manageSkills" @close="close" />
        </template>
        <template v-if="chatModelsEnabled" #model-control>
          <ChatContextWindow :sample="contextWindow.sample.value" :last-model="contextWindow.lastModel.value" />
          <ChatModelControl :catalog="models.catalog.value" :profile="models.profile.value" :disabled="modelBlocked || models.selectionLocked.value" :disabled-reason="models.selectionLocked.value ? models.error.value : modelDisabledReason" :loading="models.loading.value" :saving="models.saving.value" @select="models.select" />
        </template>
        <template v-if="!isDraftMode && runtimePermissionsEnabled" #permission-control>
          <ChatPermissionControl :key="routeSessionId ?? undefined" :state="permissions.state.value" :disabled="!permissions.ready.value || permissions.busy.value" :saving="permissions.saving.value" :loading="permissionLoading"
            :review-actions="canReviewActions ? permissions.reviewActions.value : []" :review-notice="canReviewActions ? permissions.overrideNotice.value : null"
            :review-busy="!!permissions.deciding.value" @select="permissions.setMode" @approve-reviewed="id => permissions.decide(id, 'approve_once')" />
        </template>
      </ChatComposer>
      <p v-if="!showRuntimeApproval" class="chat-generation-notice">内容由 AI 生成，请注意核实</p>
    </footer>
    <div class="sr-only" aria-live="polite">{{ statusAnnouncement }}</div>
  </section>

  </ChatDocumentWorkspace>

  <n-modal :show="insufficientCredits !== null" :mask-closable="false"
    :return-focus-on-close="false" @update:show="shown => { if (!shown) dismissInsufficientCredits() }" @after-leave="restoreCreditDialogFocus">
    <n-card class="permission-dialog" role="alertdialog" aria-modal="true" aria-label="积分不足" title="积分不足" :bordered="false">
      <p v-if="insufficientCredits">当前余额为 {{ formatCredits(insufficientCredits.balance) }} 积分，暂时无法发送新的对话任务。</p>
      <div class="permission-dialog__actions">
        <button type="button" autofocus class="yj-control yj-control--regular" @click="dismissInsufficientCredits">我知道了</button>
      </div>
    </n-card>
  </n-modal>
  <n-modal v-model:show="permissionDialogOpen" :mask-closable="true">
    <n-card class="permission-dialog" title="权限审批" role="dialog" aria-modal="true" :bordered="false">
      <div class="permission-dialog__status">
        <YjIcon name="shield" size="xl" tone="primary" />
        <div>
          <strong>只读访问 · 禁止写入</strong>
          <p>当前任务只能读取所选项目中的内容，不允许修改项目文件。</p>
        </div>
      </div>
      <dl class="permission-dialog__list">
        <div><dt>文件访问</dt><dd>只读</dd></div>
        <div><dt>写入与执行</dt><dd>拒绝</dd></div>
        <div><dt>审批策略</dt><dd>固定禁止提升权限</dd></div>
      </dl>
      <p class="permission-dialog__note">本入口只展示已生效策略，不能在页面中提升权限。</p>
      <div class="permission-dialog__actions">
        <button type="button" class="yj-control yj-control--regular" @click="permissionDialogOpen = false">知道了</button>
      </div>
    </n-card>
  </n-modal>
  <n-modal :show="leaveScheduledOpen" :mask-closable="false" @update:show="finishScheduledLeave(false)">
    <n-card class="permission-dialog" title="离开当前对话？" role="dialog" aria-modal="true" aria-label="离开当前对话确认">
      <p>{{ changingDraftMode ? "切换创建方式将替换新任务输入。仅带入你当前输入的文本，附件和聊天历史不会发送；其它会话草稿保持。默认保留并留在当前对话。" : "有尚未发送的内容。离开后页面中的文字草稿会丢弃，已选择的附件保留在原草稿中。" }}</p>
      <div class="permission-dialog__actions">
        <button type="button" class="yj-control yj-control--regular" autofocus @click="finishScheduledLeave(false)">留在对话</button>
        <button type="button" class="yj-control yj-control--regular" @click="finishScheduledLeave(true)">{{ changingDraftMode ? "确认切换" : "放弃文字并离开" }}</button>
      </div>
    </n-card>
  </n-modal>
</template>

<style scoped>
.chat-entry {
  display: grid;
  width: 100%;
  min-height: 100%;
  padding: var(--yj-space-8);
  background: var(--yj-color-bg-page);
}

.chat-entry__content {
  display: flex;
  width: min(100%, var(--yj-layout-chat-entry-max));
  flex-direction: column;
  align-items: center;
  align-self: start;
  margin: var(--yj-layout-chat-entry-top-offset) auto 0;
}

.chat-workspace__title {
  margin: 0;
  color: var(--yj-color-text-primary);
  font-weight: var(--yj-font-weight-semibold);
}

.chat-entry__unsupported { width: min(100%, var(--yj-layout-chat-composer-max)); margin: 0 0 var(--yj-space-3); color: var(--yj-color-semantic-error-ink); font-size: var(--yj-font-size-caption); }
.chat-entry--conversation .chat-entry__content { align-self: stretch; margin-top: 0; }
.chat-entry__skill-conversation { flex: 1; width: 100%; }

.chat-workspace {
  --yj-layout-chat-column-max: var(--yj-layout-chat-entry-max);
  --yj-layout-chat-composer-max: var(--yj-layout-chat-column-max);

  position: relative;
  display: grid;
  width: 100%;
  height: 100%;
  /* The header includes the window strip; keep scrolling inside the workspace. */
  min-height: 0;
  grid-template-columns: minmax(0, 1fr);
  grid-template-rows: auto minmax(0, 1fr) auto;
  overflow: clip;
  background: var(--yj-color-bg-page);
}

.chat-workspace__header {
  display: flex;
  min-height: var(--yj-layout-chat-toolbar-height);
  align-items: center;
  justify-content: space-between;
  gap: var(--yj-space-4);
  padding: var(--yj-space-1) var(--yj-space-8);
  background: color-mix(in srgb, var(--yj-color-bg-page) 92%, transparent);
}

.chat-workspace__heading-copy { min-width: 0; flex:1; padding-inline-start: var(--yj-chat-title-leading-inset, 0px); }
.chat-workspace__preview-toggle { flex:none; appearance:none; border:var(--yj-border-width) solid transparent; background:transparent; box-shadow:none; color:var(--yj-color-text-primary); cursor:pointer; }
.chat-workspace__preview-toggle:hover { background:var(--yj-color-control-hover); }
.chat-workspace__preview-toggle:active { background:var(--yj-color-control-pressed); }
.chat-workspace__preview-toggle:focus-visible { outline:var(--yj-focus-ring-width) solid var(--yj-color-focus-ring); outline-offset:var(--yj-space-1); }
.chat-workspace__title { font-size: var(--yj-font-size-card-title); line-height: var(--yj-line-height-section-title); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.chat-workspace__meta { margin: var(--yj-space-1) 0 0; color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-caption); }

.chat-workspace__header-status {
  flex: none;
  padding: var(--yj-space-1) var(--yj-space-3);
  border-radius: var(--yj-radius-full);
  color: var(--yj-color-text-secondary);
  background: var(--yj-color-bg-subtle);
  font-size: var(--yj-font-size-caption);
}
.chat-workspace__header-status--warning { color: var(--yj-color-text-primary); background: var(--yj-color-warning-soft); }
.chat-workspace__header-status--error { color: var(--yj-color-text-primary); background: var(--yj-color-error-soft); }

.chat-workspace__conversation-wrap { position: relative; min-height: 0; }
.chat-workspace__conversation-wrap::after {
  content: "";
  position: absolute;
  z-index: var(--yj-z-chat-fade);
  inset-inline: 0;
  bottom: 0;
  height: var(--yj-layout-chat-composer-fade);
  background: linear-gradient(to bottom, transparent, var(--yj-color-bg-page));
  pointer-events: none;
}
.chat-workspace__conversation { isolation: isolate; width: 100%; height: 100%; padding-inline: var(--yj-space-8); overflow-y: auto; overflow-anchor: none; overscroll-behavior: contain; scroll-padding-block: var(--yj-space-8); scroll-padding-block-end: calc(var(--yj-layout-chat-composer-fade) + var(--yj-space-4)); }
.chat-workspace__conversation:focus { outline: none; }
.chat-workspace__column { display: flex; width: min(100%, var(--yj-layout-chat-composer-max)); min-height: 100%; flex-direction: column; gap: var(--yj-space-5); padding-block: var(--yj-space-8); padding-block-end: calc(var(--yj-layout-chat-composer-fade) + var(--yj-space-4)); margin-inline: auto; }

.chat-workspace__load-history {
  align-self: center;
  padding: var(--yj-space-2) var(--yj-space-4);
  border: var(--yj-border-width) solid var(--yj-color-border-default);
  border-radius: var(--yj-radius-full);
  color: var(--yj-color-text-secondary);
  background: var(--yj-color-bg-card);
  font-size: var(--yj-font-size-caption);
}

.chat-turn { display: flex; flex-direction: column; gap: var(--yj-space-4); }

.chat-message { display: grid; max-width: 88%; gap: var(--yj-space-2); }
.chat-message--user { align-self: flex-end; justify-items: end; }
.chat-message--assistant { align-self: stretch; max-width: 100%; }
.chat-message__label { display: inline-flex; align-items: center; gap: var(--yj-space-1); color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-caption); font-weight: var(--yj-font-weight-semibold); }
.chat-message__blocks { display: grid; max-width: 100%; gap: var(--yj-space-2); justify-items: end; }
.chat-message__body { color: var(--yj-color-text-primary); font-size: var(--yj-font-size-body); line-height: 1.72; overflow-wrap: anywhere; white-space: pre-wrap; }
.chat-message--user .chat-message__body { padding: var(--yj-space-3) var(--yj-space-4); border: var(--yj-border-width) solid var(--yj-color-border-default); border-radius: var(--yj-radius-lg) var(--yj-radius-lg) var(--yj-radius-xs) var(--yj-radius-lg); background: var(--yj-color-bg-card); }
.chat-message--assistant .chat-message__body { padding: 0 var(--yj-space-1); }
.chat-message__attachment {
  display: grid;
  width: min(360px, 100%);
  min-width: 0;
  grid-template-columns: var(--yj-space-10) minmax(0, 1fr);
  align-items: center;
  gap: var(--yj-space-2);
  padding: var(--yj-space-2) var(--yj-space-3);
  border: var(--yj-border-width) solid var(--yj-color-border-default);
  border-radius: var(--yj-radius-md);
  color: var(--yj-color-text-primary);
  background: var(--yj-color-bg-card);
}
.chat-message__attachment--expired { border-color: var(--yj-color-border-default); color: var(--yj-color-text-secondary); background: var(--yj-color-bg-subtle); }
.chat-message__attachment-icon { display: inline-flex; width: var(--yj-space-10); height: var(--yj-space-10); align-items: center; justify-content: center; border-radius: var(--yj-radius-sm); background: var(--yj-color-bg-card); }
.chat-message__attachment-copy { display: flex; min-width: 0; flex-direction: column; }
.chat-message__attachment-copy strong { overflow: hidden; font-size: var(--yj-font-size-caption); text-overflow: ellipsis; white-space: nowrap; }
.chat-message__attachment-copy span { overflow: hidden; color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-caption); text-overflow: ellipsis; white-space: nowrap; }
.chat-timeline__artifact-fallback { display: inline-flex; min-width: 0; align-items: center; gap: var(--yj-space-2); color: var(--yj-color-text-secondary); }
.chat-message__time { color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-caption); }
.chat-message__streaming { width: var(--yj-space-2); height: var(--yj-space-4); margin-left: var(--yj-space-1); border-radius: var(--yj-radius-xs); background: var(--yj-color-agent-running); animation: chat-caret 1s step-end infinite; }

.chat-turn__terminal,
.chat-turn__reasoning-error { margin: 0; color: var(--yj-color-text-tertiary); font-size: var(--yj-font-size-caption); }
.chat-turn__terminal--error,
.chat-turn__reasoning-error { color: var(--yj-color-semantic-error-ink); }

.chat-streaming { display: flex; align-items: center; gap: var(--yj-space-2); color: var(--yj-color-text-tertiary); font-size: var(--yj-font-size-caption); }
.chat-empty { display: flex; min-height: 240px; flex: 1; flex-direction: column; align-items: center; justify-content: center; gap: var(--yj-space-2); color: var(--yj-color-text-tertiary); text-align: center; }
.chat-empty strong { color: var(--yj-color-text-primary); font-size: var(--yj-font-size-card-title); }
.chat-empty__loader { width: var(--yj-space-5); height: var(--yj-space-5); border: var(--yj-space-1) solid var(--yj-color-border-default); border-top-color: var(--yj-color-icon-default); border-radius: var(--yj-radius-full); animation: chat-spin var(--yj-motion-slow) linear infinite; }

.chat-workspace__bottom-button {
  position: absolute;
  z-index: var(--yj-z-chat-scroll-control);
  right: 50%;
  bottom: var(--yj-space-4);
  transform: translateX(50%);
}
.chat-workspace__load-history:focus-visible,
.chat-notice__action:focus-visible,
.permission-dialog button:focus-visible { outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring); outline-offset: var(--yj-space-1); }

.chat-workspace__composer { z-index: 1; display: flex; flex-direction: column; align-items: center; padding: var(--yj-space-3) var(--yj-space-8) var(--yj-space-2); background: var(--yj-color-bg-page); }
.chat-generation-notice { flex: none; margin: var(--yj-space-2) 0 0; color: var(--yj-color-chat-generation-notice); font-size: var(--yj-font-size-chat-generation-notice); line-height: var(--yj-line-height-chat-generation-notice); text-align: center; }
.chat-workspace__composer-note { width: min(100%, var(--yj-layout-chat-composer-max)); margin: 0 0 var(--yj-space-2); color: var(--yj-color-text-secondary); font-size: var(--yj-font-size-caption); }
.chat-workspace__composer-error { width: min(100%, var(--yj-layout-chat-composer-max)); margin: 0 0 var(--yj-space-2); color: var(--yj-color-semantic-error-ink); font-size: var(--yj-font-size-caption); }
.chat-workspace__composer-error button,
.chat-workspace__model-notice button { padding: 0; border: 0; color: inherit; background: transparent; font-weight: var(--yj-font-weight-semibold); text-decoration: underline; }

.chat-notice { display: flex; width: min(100%, var(--yj-layout-chat-column-max)); align-items: center; gap: var(--yj-space-3); padding: var(--yj-space-3) var(--yj-space-4); border: var(--yj-border-width) solid var(--yj-color-border-default); border-radius: var(--yj-radius-lg); margin: 0 auto var(--yj-space-4); color: var(--yj-color-text-secondary); background: var(--yj-color-bg-card); }
.chat-notice--warning { border-color: color-mix(in srgb, var(--yj-color-warning) 32%, transparent); background: var(--yj-color-warning-soft); }
.chat-notice--error { border-color: color-mix(in srgb, var(--yj-color-error) 32%, transparent); background: var(--yj-color-error-soft); }
.chat-notice--success { border-color: color-mix(in srgb, var(--yj-color-success) 32%, transparent); background: var(--yj-color-success-soft); }
.chat-notice__copy { display: flex; min-width: 0; flex: 1; flex-direction: column; }
.chat-notice__copy strong { color: var(--yj-color-text-primary); }
.chat-notice__copy span { font-size: var(--yj-font-size-caption); }
.chat-notice__action { flex: none; border: var(--yj-border-width) solid var(--yj-color-border-default); color: var(--yj-color-text-primary); background: var(--yj-color-bg-card); }

.permission-dialog { width: min(480px, calc(var(--yj-ui-viewport-width, 100vw) - var(--yj-space-12))); }
.permission-dialog__status { display: flex; gap: var(--yj-space-3); color: var(--yj-color-text-primary); }
.permission-dialog__status p { margin: var(--yj-space-1) 0 0; color: var(--yj-color-text-body); }
.permission-dialog__list { display: grid; gap: var(--yj-space-2); margin: var(--yj-space-5) 0; }
.permission-dialog__list div { display: flex; justify-content: space-between; gap: var(--yj-space-4); padding: var(--yj-space-2) 0; border-bottom: var(--yj-border-width) solid var(--yj-color-border-subtle); }
.permission-dialog__list dt { color: var(--yj-color-text-secondary); }
.permission-dialog__list dd { margin: 0; color: var(--yj-color-text-primary); font-weight: var(--yj-font-weight-semibold); }
.permission-dialog__note { color: var(--yj-color-text-body); font-size: var(--yj-font-size-caption); }
.permission-dialog__actions { display: flex; justify-content: flex-end; margin-top: var(--yj-space-5); }
.permission-dialog__actions button { border: 0; color: var(--yj-color-text-on-accent); background: var(--yj-color-brand-primary); }
.permission-dialog__actions button:hover { background: var(--yj-color-brand-hover); }
.permission-dialog__actions button:active { background: var(--yj-color-brand-active); }

.sr-only { position: absolute; width: 1px; height: 1px; padding: 0; border: 0; margin: -1px; clip: rect(0 0 0 0); overflow: hidden; white-space: nowrap; }

@keyframes chat-spin { to { transform: rotate(360deg); } }
@keyframes chat-caret { 50% { opacity: 0; } }

@media (max-width: 1280px) {
  .chat-workspace__header,
  .chat-workspace__conversation,
  .chat-workspace__composer { padding-inline: var(--yj-space-6); }
}

@media (prefers-reduced-motion: reduce) {
  .chat-empty__loader,
  .chat-message__streaming { animation: none; }
}
</style>
