<script setup lang="ts">
import YjTooltip from "../yijie/YjTooltip.vue";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useId, watch } from "vue";
import { NButton } from "naive-ui";
import { useChatComposerCaret } from "../../composables/useChatComposerCaret";
import type {
  ChatComposerFocusSnapshot,
  ChatComposerSubmissionState,
} from "../../domain/chat-composer";
import type {
  ChatAttachment,
  ChatAttachmentImportEvent,
  ChatProject,
} from "../../domain/chat-ipc";
import {
  inputValidationMessage,
  type ChatUiNotice,
} from "../../domain/chat-ui";
import YjIcon from "../yijie/YjIcon.vue";
import ChatConnectorChips from "./ChatConnectorChips.vue";
import ChatSkillChips from "./ChatSkillChips.vue";
import ChatInlineSkillEditor from "./ChatInlineSkillEditor.vue";
import { positionsAfterTextEdit, skillOffset, type SkillPosition, type SkillSelectionRange } from "../../domain/chat-skill-placement";
import ChatSkillSlashMenu from "./ChatSkillSlashMenu.vue";
import { chatSkillSlashQuery, type ChatSkillChip, type ChatSkillSuggestionCatalog } from "../../domain/chat-skills";
import ChatReadinessNotice from "./ChatReadinessNotice.vue";
import ChatAddControl from "./ChatAddControl.vue";
import ChatAttachmentChip from "./ChatAttachmentChip.vue";
import ChatAttachmentImage from "./ChatAttachmentImage.vue";
import type { AttachmentPresentationReader } from "../../domain/chat-file-presentation";
import type { ConnectorChipView } from "../../domain/connector-ui";

const props = withDefaults(defineProps<{
  modelValue: string;
  readAttachmentPresentation?: AttachmentPresentationReader;
  presentationScope?: string;
  mode: "new" | "reply";
  compact?: boolean;
  textOnly?: boolean;
  projects: readonly ChatProject[];
  selectedProjectId: string | null;
  activeProjectName?: string | null;
  readiness: ChatUiNotice;
  canSend: boolean;
  waitingForModel?: boolean;
  canAttach: boolean;
  submissionState: ChatComposerSubmissionState;
  preparingSubmit?: boolean;
  streaming: boolean;
  recoveryAvailable: boolean;
  attachments?: readonly ChatAttachment[];
  attachmentImportAttempt?: ChatAttachmentImportEvent | null;
  attachmentImporting?: boolean;
  attachmentErrorCode?: string | null;
  dragActive?: boolean;
  connectors?: readonly ConnectorChipView[];
  connectorSelectionDisabled?: boolean;
  skills?: readonly ChatSkillChip[];
  skillSuggestions?: ChatSkillSuggestionCatalog;
  expertsAvailable?: boolean;
  textLocked?: boolean;
}>(), {
  activeProjectName: null,
  attachments: () => Object.freeze([]),
  attachmentImportAttempt: null,
  attachmentImporting: false,
  attachmentErrorCode: null,
  dragActive: false,
  textOnly: false,
  compact: false,
  connectors: () => Object.freeze([]),
  skills: () => Object.freeze([]),
});

const emit = defineEmits<{
  "update:modelValue": [value: string];
  "pick-project": [];
  "show-permission": [];
  submit: [];
  interrupt: [];
  recover: [];
  "pick-attachments": [];
  "remove-attachment": [attachmentId: string];
  "dismiss-attachment-import": [operationId: string];
  "unsupported-input": [message: string];
  "remove-connector": [id: string];
  "remove-skill": [id: string];
  "insert-skill": [id: string, range: SkillSelectionRange, fromSlash: boolean];
  "edit-skill-draft": [text: string, positions: readonly SkillPosition[]];
  "read-skill-suggestions": [];
}>();

defineSlots<{
  "home-decoration"(): unknown;
  "shop-control"(): unknown;
  "expert-control"(): unknown;
  "expert-picker"(props: { close: () => void }): unknown;
  "connector-control"(props: { close: (reason?: "selection") => Promise<void> }): unknown;
  "skill-control"(props: { close: (reason?: "selection") => Promise<void>; select: (id: string) => void }): unknown;
  "workspace-control"(): unknown;
  "permission-control"(): unknown;
  "model-control"(): unknown;
  "active-turn-action"(props: {
    disabled: boolean;
    interrupt: () => void;
  }): unknown;
}>();

const activeAttachment = ref<string | null>(null);
watch(() => [props.presentationScope, props.submissionState, props.canSend], () => { activeAttachment.value = null; });
const composing = ref(false);
const composerElement = ref<HTMLElement | null>(null);
const addControl = ref<InstanceType<typeof ChatAddControl> | null>(null);
const textareaElement = ref<HTMLTextAreaElement | null>(null);
const inlineEditor = ref<InstanceType<typeof ChatInlineSkillEditor> | null>(null);
const connectorPrefixElement = ref<HTMLElement | null>(null);
const connectorPrefixWidth = ref(0);
const inputScrollTop = ref(0);
const inputViewportWidth = ref(0);
const compactLayout = computed(() => props.compact && props.mode === "reply" && !props.textOnly);
const inlineSkills = computed(() => !compactLayout.value && !props.textOnly && props.skills.some(skill => skill.offset !== undefined));
const hasSkillPrefix = computed(() => !inlineSkills.value && !compactLayout.value && !props.textOnly && props.skills.length > 0);
const placeholder = computed(() => {
  if (hasSkillPrefix.value) return "";
  if (props.textOnly) return "描述计划内容、时间、时区和运行方式…";
  if (props.skillSuggestions && !compactLayout.value) return "描述你想完成的事，输入 / 调用技能";
  return props.mode === "new" ? "描述你想完成的事，或添加相关文件…" : "继续输入任务需求…";
});
const slashMenu = ref<InstanceType<typeof ChatSkillSlashMenu> | null>(null);
const slashListId = useId();
const slashQuery = ref<ReturnType<typeof chatSkillSlashQuery>>(null);
const slashHintPrefix = computed(() => {
  const token = slashQuery.value;
  if (!token || token.query || composing.value) return null;
  // Only draw into empty space after the slash on this line.
  if (inlineSkills.value) return null;
  const nextCharacter = props.modelValue[token.end];
  if (nextCharacter !== undefined && nextCharacter !== "\n") return null;
  return props.modelValue.slice(0, token.end);
});
const inlineHint = computed(() => {
  const token = slashQuery.value;
  if (!inlineSkills.value || !token || token.query || composing.value) return false;
  const next = inputState()?.value[token.end];
  return next === undefined || next === "\n";
});
const canSuggestSkills = computed(() => Boolean(props.skillSuggestions && !props.skillSuggestions.disabled) &&
  !props.textOnly && !compactLayout.value && !props.textLocked && !props.streaming && props.submissionState === "idle");
let resizeObserver: ResizeObserver | null = null;
let observedComposerWidth: number | null = null;
const selectedProject = computed(() => props.projects.find((project) =>
  project.projectId === props.selectedProjectId && project.available,
) ?? null);
const projectName = computed(() => props.mode === "new"
  ? selectedProject.value?.safeName ?? "选择工作空间"
  : props.activeProjectName ?? "工作空间");
const validationMessage = computed(() => {
  const message = inputValidationMessage(props.modelValue);
  const hasInput = props.attachments.length > 0 || (!props.textOnly && !compactLayout.value && props.skills.length > 0);
  return message === "请输入任务需求" && hasInput ? null : message;
});
const visibleValidationMessage = computed(() => props.modelValue.length > 0 ? validationMessage.value : null);
const attachmentConstraintMessage = computed(() => {
  if (props.attachments.length > 10) return "每条消息最多添加 10 个附件。";
  const imageBytes = props.attachments
    .filter((attachment) => attachment.type === "image")
    .reduce((total, attachment) => total + attachment.sizeBytes, 0);
  return imageBytes > 10 * 1024 * 1024 ? "每条消息中的图片总大小不能超过 10 MB。" : null;
});
const submissionBusy = computed(() => props.submissionState !== "idle");
const sendBusy = computed(() => submissionBusy.value || !!props.preparingSubmit);
const showSendSpinner = ref(false);
watch([sendBusy, () => props.presentationScope], ([busy], _, onCleanup) => {
  showSendSpinner.value = false;
  if (busy) {
    const timer = window.setTimeout(() => { showSendSpinner.value = true; }, 800);
    onCleanup(() => window.clearTimeout(timer));
  }
}, { immediate: true });
const inputContainer = ref<HTMLElement | null>(null);
const caretMirror = ref<HTMLElement | null>(null);
const { position: caretPosition, refresh: refreshCaret, hide: hideCaret } =
  useChatComposerCaret(inputContainer, caretMirror, () => !composing.value && !submissionBusy.value && !props.textLocked);
const selectionRemovalDisabled = computed(() =>
  submissionBusy.value || props.streaming || props.textLocked || !props.canSend,
);
const connectorSelectionLocked = computed(() =>
  props.connectorSelectionDisabled || submissionBusy.value || props.streaming || props.textLocked,
);
const unavailableConnectors = computed(() => props.textOnly ? [] : props.connectors.filter(entry => entry.unavailableReason));
const draftBlocksSend = computed(() =>
  sendBusy.value || props.streaming || validationMessage.value !== null ||
  props.attachmentImporting || props.attachmentImportAttempt !== null ||
  props.attachments.some((attachment) => attachment.status !== "ready") ||
  unavailableConnectors.value.length > 0 ||
  (!props.textOnly && props.skills.some((skill) => Boolean(skill.unavailableReason))) ||
  attachmentConstraintMessage.value !== null,
);
const sendDisabled = computed(() => !props.canSend || props.waitingForModel || draftBlocksSend.value);
const sendLabel = computed(() => {
  if (props.submissionState === "submitting") return "正在提交任务";
  if (sendBusy.value) return "正在验证任务";
  return "发送任务";
});
const submissionAnnouncement = computed(() => sendBusy.value ? sendLabel.value : "");
const attachmentButtonDisabled = computed(() =>
  !props.canSend || !props.canAttach || submissionBusy.value || props.streaming ||
  props.attachmentImporting || props.attachments.length >= 10,
);
const dropHint = computed(() =>
  props.dragActive && !attachmentButtonDisabled.value ? "松开以添加图片或文件" : "",
);

const failedAttachmentImport = computed(() => props.attachmentImportAttempt?.stage === "error_terminal" ? props.attachmentImportAttempt : null);

function attachmentErrorMessage(code: string | null): string | null {
  switch (code) {
    case "too_many": return "每条消息最多添加 10 个附件。";
    case "too_large": return "文件不能超过 10 MB。";
    case "archive_unsupported": return "暂不支持压缩包，请先解压后选择文件。";
    case "unsupported": return "不支持此文件格式，请选择常用文档或图片。";
    case "invalid_content":
    case "parse_failed": return "无法读取此文件，可移除后重新选择。";
    case "chat_limit_exceeded": return "每条消息最多添加 10 个附件，每个附件不能超过 10 MB。";
    case "chat_request_invalid": return "不支持此文件格式，请选择常用文档或图片。";
    case "chat_storage_unavailable": return "本机存储暂不可用，请释放空间后重新选择文件。";
    case null: return null;
    default: return "附件处理失败，请移除后重新选择。";
  }
}

function updateInput(event: Event): void {
  const textarea = event.target as HTMLTextAreaElement;
  syncTextareaHeight(textarea);
  if (compactLayout.value && props.skills.some(skill => skill.offset !== undefined)) {
    emit("edit-skill-draft", textarea.value, positionsAfterTextEdit(props.modelValue, textarea.value, props.skills));
  } else emit("update:modelValue", textarea.value);
  updateSlashQuery(textarea);
}

function inputState() {
  const doc = inlineEditor.value?.inputState();
  if (doc) return { value: doc.value, selectionStart: doc.range?.selectionStart, selectionEnd: doc.range?.selectionEnd };
  return textareaElement.value;
}
function updateSlashQuery(input = inputState()): void {
  const caret = input?.selectionStart;
  const opening = !slashQuery.value;
  slashQuery.value = canSuggestSkills.value && props.skillSuggestions && input && caret !== undefined && caret === input.selectionEnd
    ? chatSkillSlashQuery(input.value.slice(0, caret), props.skillSuggestions.entries)
    : null;
  if (opening && slashQuery.value) emit("read-skill-suggestions");
}

function syncOpenSlashQuery(): void {
  const token = slashQuery.value, input = inputState();
  if (token && input && (input.selectionStart !== token.end || input.selectionEnd !== token.end ||
    input.value.slice(token.start, token.end) !== "/" + token.query)) slashQuery.value = null;
}

let pickerCaret: ChatComposerFocusSnapshot | null = null;
function collapsed(position: number): ChatComposerFocusSnapshot {
  return { selectionStart: position, selectionEnd: position, selectionDirection: "none" };
}
function insertSkill(id: string, range: SkillSelectionRange, fromSlash: boolean) {
  const prefixLength = hasSkillPrefix.value ? props.skills.length : 0;
  const selectionStart = range.selectionStart + prefixLength;
  emit("insert-skill", id, { selectionStart, selectionEnd: range.selectionEnd + prefixLength }, fromSlash);
  return collapsed(selectionStart + 1);
}
async function selectSuggestedSkill(id: string): Promise<void> {
  syncOpenSlashQuery();
  const token = slashQuery.value;
  if (!canSuggestSkills.value || !token || composing.value) return;
  slashQuery.value = null;
  const caret = insertSkill(id, { selectionStart: token.start, selectionEnd: token.end }, true);
  await nextTick();
  if (props.skills.some(skill => skill.id === id)) restoreInputFocus(caret);
}
function selectPickerSkill(id: string) {
  const range = captureInputFocus() ?? collapsed(props.modelValue.length + props.skills.length);
  if (props.skills.some(skill => skill.id === id)) {
    pickerCaret = rangeAfterRemoval(id, range);
    emit("remove-skill", id);
  } else pickerCaret = insertSkill(id, range, false);
}
async function editSkillDraft(text: string, positions: readonly SkillPosition[]) {
  const range = inlineEditor.value?.capture();
  emit("edit-skill-draft", text, positions);
  if (!positions.length && range) {
    await nextTick();
    restoreInputFocus(range);
  }
}

watch([canSuggestSkills, () => props.mode, () => props.presentationScope], () => { slashQuery.value = null; });
watch(() => props.modelValue, syncOpenSlashQuery, { flush: "post" });

function syncTextareaHeight(textarea = textareaElement.value): void {
  if (textarea === null) return;
  if (compactLayout.value) {
    textarea.style.removeProperty("height");
    textarea.style.overflowY = "auto";
    return;
  }
  // Size from the user's text, not the selection prefix. Selecting skills must
  // not grow the composer; any extra wrapped text scrolls inside its viewport.
  const indent = textarea.style.textIndent;
  if (hasSkillPrefix.value) textarea.style.textIndent = "0px";
  textarea.style.height = "auto";
  const contentHeight = textarea.scrollHeight;
  textarea.style.textIndent = indent;
  if (contentHeight > 0) textarea.style.height = `${contentHeight}px`;
  else textarea.style.removeProperty("height");
  textarea.style.overflowY = textarea.scrollHeight > textarea.clientHeight + 1 ? "auto" : "hidden";
  inputScrollTop.value = textarea.scrollTop;
  inputViewportWidth.value = textarea.clientWidth;
}

function syncInputLayout(): void {
  refreshCaret();
  if (inlineEditor.value) { inlineEditor.value.positionHint(); return; }
  const textarea = textareaElement.value, prefix = connectorPrefixElement.value;
  let width = 0;
  if (textarea && prefix) {
    const style = getComputedStyle(textarea);
    const line = Number.parseFloat(style.lineHeight) || 20;
    const gap = Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--yj-space-2")) || 8;
    const available = textarea.clientWidth - Number.parseFloat(style.paddingLeft) - Number.parseFloat(style.paddingRight);
    // Preserve native IME/undo/selection. A compact skill row stays inside the
    // existing input area, with room reserved for the caret and input text.
    if (hasSkillPrefix.value) {
      width = prefix.offsetWidth + gap;
    } else if (prefix.offsetHeight <= line + 1 && prefix.offsetWidth + gap + line * 4 <= available) {
      width = prefix.offsetWidth + gap;
    }
  }
  const changed = connectorPrefixWidth.value !== width;
  connectorPrefixWidth.value = width;
  if (changed) void nextTick(() => syncTextareaHeight());
  else syncTextareaHeight();
}

function captureInputFocus(): ChatComposerFocusSnapshot | null {
  if (inlineEditor.value) return inlineEditor.value.capture();
  const textarea = textareaElement.value;
  if (textarea === null) return null;
  return Object.freeze({
    selectionStart: textarea.selectionStart,
    selectionEnd: textarea.selectionEnd,
    selectionDirection: textarea.selectionDirection,
  });
}

function restoreInputFocus(snapshot: ChatComposerFocusSnapshot): boolean {
  const textarea = textareaElement.value;
  const composer = composerElement.value;
  if (composer === null || submissionBusy.value) return false;
  const activeElement = document.activeElement;
  if (
    activeElement !== null &&
    activeElement !== document.body &&
    activeElement !== document.documentElement &&
    activeElement !== textarea &&
    !composer.contains(activeElement)
  ) return false;
  if (inlineEditor.value) return inlineEditor.value.restore(snapshot);
  if (!textarea) return false;
  const valueLength = textarea.value.length;
  const selectionStart = Math.min(snapshot.selectionStart, valueLength);
  const selectionEnd = Math.min(Math.max(snapshot.selectionEnd, selectionStart), valueLength);
  textarea.focus({ preventScroll: true });
  textarea.setSelectionRange(selectionStart, selectionEnd, snapshot.selectionDirection);
  return true;
}

// Explicit navigation from a user selection may move focus from the route heading.
function focusInput(): boolean {
  if (inlineEditor.value && !submissionBusy.value) return inlineEditor.value.restore(collapsed(props.modelValue.length + props.skills.length));
  const textarea = textareaElement.value;
  if (!textarea || submissionBusy.value) return false;
  textarea.focus({ preventScroll: true });
  textarea.setSelectionRange(textarea.value.length, textarea.value.length);
  return true;
}
function openExpertPicker(): void { void addControl.value?.openExpertPicker(); }
defineExpose({ captureInputFocus, restoreInputFocus, focusInput, openExpertPicker });

async function closeResourcePicker(close: () => Promise<void>, reason?: "selection", caret = pickerCaret): Promise<void> {
  // The menu restores its trigger first. A selection then returns to the draft caret.
  await close();
  if (reason === "selection") {
    syncInputLayout();
    if (caret) restoreInputFocus(caret);
    else focusInput();
  }
  pickerCaret = null;
}

async function removeUnavailableConnector(id: string): Promise<void> {
  if (connectorSelectionLocked.value) return;
  const caret = captureInputFocus();
  emit("remove-connector", id);
  await nextTick();
  if (caret) restoreInputFocus(caret);
}

watch(
  [
    () => props.modelValue,
    () => props.mode,
    () => props.attachments.length,
    () => props.attachmentImportAttempt?.operationId ?? null,
    () => props.skills,
    () => props.textOnly,
    compactLayout,
  ],
  syncInputLayout,
  { flush: "post" },
);

onMounted(() => {
  syncInputLayout();
  if (typeof ResizeObserver === "undefined" || composerElement.value === null) return;
  resizeObserver = new ResizeObserver((entries) => {
    const width = entries.find(entry => entry.target === composerElement.value)?.contentRect.width;
    if (width === undefined && !entries.some(entry => entry.target === connectorPrefixElement.value)) return;
    if (width === observedComposerWidth && !entries.some(entry => entry.target === connectorPrefixElement.value)) return;
    if (width !== undefined) observedComposerWidth = width;
    syncInputLayout();
  });
  resizeObserver.observe(composerElement.value);
  if (connectorPrefixElement.value) resizeObserver.observe(connectorPrefixElement.value);
});
watch(connectorPrefixElement, (value, previous) => {
  if (previous) resizeObserver?.unobserve(previous);
  if (value) resizeObserver?.observe(value);
  syncInputLayout();
}, { flush: "post" });

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  resizeObserver = null;
});

function submit(): void {
  if (!sendDisabled.value && !composing.value) emit("submit");
}

function rangeAfterRemoval(id: string, range: ChatComposerFocusSnapshot) {
  const index = props.skills.findIndex(skill => skill.id === id);
  if (!inlineEditor.value || index < 0) return range;
  const position = skillOffset(props.skills[index]!, props.modelValue) + index;
  return { ...range, selectionStart: range.selectionStart - Number(range.selectionStart > position),
    selectionEnd: range.selectionEnd - Number(range.selectionEnd > position) };
}
async function removeSkill(id: string): Promise<void> {
  if (selectionRemovalDisabled.value) return;
  const snapshot = captureInputFocus();
  const nextRange = snapshot && rangeAfterRemoval(id, snapshot);
  emit("remove-skill", id);
  await nextTick();
  if (nextRange) restoreInputFocus(nextRange);
}

function requestActiveTurnInterrupt(): void {
  if (!submissionBusy.value) emit("interrupt");
}

function handleKeydown(event: KeyboardEvent): void {
  if (event.isComposing || composing.value || event.keyCode === 229) return;
  const textarea = textareaElement.value;
  syncOpenSlashQuery();
  if (slashQuery.value && slashMenu.value?.handleKeydown(event)) return;
  if (inlineEditor.value && (event.key === "Backspace" || event.key === "Delete")) {
    const range = inlineEditor.value.capture();
    if (range && range.selectionStart === range.selectionEnd) {
      const at = range.selectionStart - Number(event.key === "Backspace");
      const skill = props.skills.find((entry, index) => skillOffset(entry, props.modelValue) + index === at);
      if (skill) { event.preventDefault(); void removeSkill(skill.id); return; }
    }
  }
  if (event.key === "Backspace" && !props.textOnly && !compactLayout.value &&
    !selectionRemovalDisabled.value && textarea?.selectionStart === 0 && textarea.selectionEnd === 0) {
    const skill = props.skills[props.skills.length - 1];
    if (skill) {
      event.preventDefault();
      void removeSkill(skill.id);
      return;
    }
  }
  if (event.key !== "Enter" || event.shiftKey) return;
  event.preventDefault();
  submit();
}

function handlePaste(event: ClipboardEvent): void {
  const containsFile = event.clipboardData?.files.length ||
    [...(event.clipboardData?.items ?? [])].some((item) => item.kind === "file");
  if (containsFile) {
    event.preventDefault();
    emit("unsupported-input", "请使用加号或拖拽添加图片与文件");
  }
}
</script>

<template>
  <section
    ref="composerElement"
    class="chat-composer"
    :class="[`chat-composer--${mode}`, { 'chat-composer--expert': !!$slots['expert-control'], 'chat-composer--compact': compactLayout }]"
    aria-label="任务输入区"
    :aria-busy="submissionBusy ? 'true' : undefined"
  >
    <ChatReadinessNotice
      v-if="mode === 'reply'"
      :notice="readiness"
      :recovery-available="recoveryAvailable"
      :busy="submissionBusy"
      @recover="emit('recover')"
    />

    <div class="chat-composer__surface" :class="{ 'chat-composer__surface--with-settings': !textOnly && mode === 'new', 'chat-composer__surface--decorated': !textOnly && mode === 'new' && !!$slots['home-decoration'] }">
      <slot v-if="!textOnly && mode === 'new'" name="home-decoration" />
      <div
        class="chat-composer__field"
        :class="{ 'chat-composer__field--drag-active': dropHint }"
      >
        <label class="chat-composer__label" for="chat-task-input">输入你的任务需求</label>
        <ul
          v-if="attachments.length > 0 || failedAttachmentImport"
          v-show="!compactLayout"
          class="chat-composer__attachments"
          aria-label="待发送附件"
        >
          <li
            v-if="failedAttachmentImport"
            :key="`import-${failedAttachmentImport.operationId}`"
            class="chat-composer__attachment chat-composer__attachment--error_terminal"
          >
            <span class="chat-composer__attachment-icon" aria-hidden="true">
              <YjIcon name="file" size="sm" />
            </span>
            <span class="chat-composer__attachment-copy">
              <strong>附件添加失败</strong>
              <span>请移除后重新选择</span>
            </span>
            <span class="chat-composer__attachment-actions">
              <YjTooltip text="移除失败的附件选择"><button

                type="button"
                class="chat-composer__attachment-action"
                aria-label="移除失败的附件选择"

                :disabled="submissionBusy || attachmentImporting"
                @click="emit('dismiss-attachment-import', failedAttachmentImport.operationId)"
              >
                <YjIcon name="dismiss" size="sm" />
              </button></YjTooltip>
            </span>
          </li>
          <li v-for="attachment in attachments" :key="attachment.attachmentId" class="chat-composer__capsule">
            <ChatAttachmentImage
              v-if="attachment.mediaType.startsWith('image/')"
              :key="presentationScope"
              :attachment-id="attachment.attachmentId" :name="attachment.name" :status="attachment.status"
              :scope-key="presentationScope" removable :disabled="submissionBusy || !canSend"
              :read-presentation="readAttachmentPresentation"
              @remove="emit('remove-attachment', $event)"
            />
            <ChatAttachmentChip v-else
              :key="presentationScope"
              :attachment-id="attachment.attachmentId" :name="attachment.name" :media-type="attachment.mediaType" :status="attachment.status"
              :active="activeAttachment === attachment.attachmentId" removable :disabled="submissionBusy || !canSend"
              :read-presentation="readAttachmentPresentation"
              @activate="activeAttachment = $event" @remove="emit('remove-attachment', $event)"
            />
          </li>
        </ul>
        <div ref="inputContainer" class="chat-composer__input"
          :class="{ 'chat-composer__input--inline-prefix': connectorPrefixWidth > 0, 'chat-composer__input--skills': hasSkillPrefix, 'chat-composer__input--thin-caret': caretPosition }"
          :style="{ '--connector-prefix-width': `${connectorPrefixWidth}px` }"
          @focusin="refreshCaret" @focusout="hideCaret" @input="refreshCaret" @scroll.capture="refreshCaret" @select.capture="refreshCaret">
          <div v-if="hasSkillPrefix" ref="connectorPrefixElement" class="chat-composer__connector-prefix" :style="connectorPrefixWidth && inputScrollTop > 0 ? { visibility: 'hidden' } : undefined">
            <ChatSkillChips :entries="skills" :disabled="selectionRemovalDisabled" @remove="removeSkill" />
          </div>
          <ChatInlineSkillEditor v-if="inlineSkills" :key="presentationScope" ref="inlineEditor" id="chat-task-input"
            class="chat-composer__textarea" :text="modelValue" :skills="skills"
            :readonly="submissionBusy || textLocked === true" :removal-disabled="selectionRemovalDisabled"
            :hint-id="inlineHint ? `${slashListId}-hint` : undefined"
            :aria-autocomplete="canSuggestSkills ? 'list' : undefined" :aria-controls="slashQuery ? slashListId : undefined"
            :aria-activedescendant="slashQuery ? slashMenu?.activeOptionId : undefined"
            :aria-describedby="visibleValidationMessage ? 'chat-composer-validation' : inlineHint ? `${slashListId}-hint` : undefined"
            :aria-invalid="visibleValidationMessage ? 'true' : undefined"
            @edit="editSkillDraft" @query="updateSlashQuery()" @remove="removeSkill"
            @click="syncOpenSlashQuery" @keyup="syncOpenSlashQuery" @blur="slashQuery = null"
            @keydown="handleKeydown" @paste.capture="handlePaste"
            @compositionstart="composing = true" @compositionend="composing = false" />
          <textarea v-else
          ref="textareaElement"
          id="chat-task-input"
          class="chat-composer__textarea"
          rows="1"
          :value="modelValue"
          :readonly="submissionBusy || textLocked"
          :placeholder="placeholder"
          :aria-autocomplete="canSuggestSkills ? 'list' : undefined"
          :aria-controls="slashQuery ? slashListId : undefined"
          :aria-activedescendant="slashQuery ? slashMenu?.activeOptionId : undefined"
          :aria-describedby="visibleValidationMessage ? 'chat-composer-validation' : slashHintPrefix ? `${slashListId}-hint` : undefined"
          :aria-invalid="visibleValidationMessage ? 'true' : undefined"
          autocomplete="off"
          spellcheck="true"
          @input="updateInput"
          @blur="slashQuery = null"
          @click="syncOpenSlashQuery"
          @select="syncOpenSlashQuery"
          @keyup="syncOpenSlashQuery"
          @scroll="inputScrollTop = ($event.target as HTMLTextAreaElement).scrollTop"
          @keydown="handleKeydown"
          @paste="handlePaste"
          @compositionstart="composing = true"
          @compositionend="composing = false"
        />
          <div class="chat-composer__caret-layer" aria-hidden="true" inert>
            <div v-if="!inlineSkills" ref="caretMirror" class="chat-composer__caret-mirror" />
            <span v-if="caretPosition" :key="caretPosition.left + ',' + caretPosition.top"
              class="chat-composer__caret" :style="caretPosition" />
          </div>
          <div v-if="slashHintPrefix" class="chat-composer__slash-hint" aria-hidden="true">
            <div class="chat-composer__slash-hint-line" :style="{ width: inputViewportWidth ? `${inputViewportWidth}px` : undefined, transform: `translateY(${-inputScrollTop}px)` }">
              <span>{{ slashHintPrefix }}</span><span :id="`${slashListId}-hint`" class="chat-composer__slash-hint-label">输入以筛选</span>
            </div>
          </div>
          <ChatSkillSlashMenu v-if="slashQuery && skillSuggestions" ref="slashMenu"
            :list-id="slashListId" :catalog="skillSuggestions" :query="slashQuery.query"
            @select="selectSuggestedSkill" @retry="emit('read-skill-suggestions')" @close="slashQuery = null" />
        </div>
        <div class="chat-composer__actions">
          <div class="chat-composer__leading-actions">
            <ChatAddControl ref="addControl"
              v-if="!textOnly"
              :disabled="submissionBusy || streaming || (attachmentButtonDisabled && !$slots['skill-control'] && !$slots['connector-control'] && !expertsAvailable)"
              :attachment-disabled="attachmentButtonDisabled"
              :skills-available="Boolean($slots['skill-control'])"
              :connectors-available="Boolean($slots['connector-control'])"
              :experts-available="expertsAvailable"
              @pick-attachments="emit('pick-attachments')"
            >
              <template #skills="{ close }"><slot name="skill-control" :select="selectPickerSkill" :close="(reason?: 'selection') => closeResourcePicker(close, reason)" /></template>
              <template #connectors="{ close }"><slot name="connector-control" :close="(reason?: 'selection') => closeResourcePicker(close, reason, captureInputFocus())" /></template>
              <template #experts="{ close }"><slot name="expert-picker" :close="close" /></template>
            </ChatAddControl>
            <slot v-if="!textOnly && mode === 'reply' && !compactLayout" name="permission-control">
              <button
                class="chat-composer__permission yj-control yj-control--pill"
                type="button"
                aria-label="查看权限审批：只读访问，禁止写入"

                aria-haspopup="dialog"
                @click="emit('show-permission')"
              >
                <YjIcon name="shield" size="sm" :stroke-width="1.5" />
                <span class="chat-composer__permission-label">权限审批</span>
                <span class="chat-composer__permission-value">只读 · 禁止写入</span>
                <YjIcon class="yj-control__chevron" name="chevronDown" size="xs" tone="muted" />
              </button>
            </slot>
            <ChatConnectorChips v-if="!textOnly && !compactLayout && connectors.length" :entries="connectors" :disabled="selectionRemovalDisabled || connectorSelectionDisabled || !$slots['connector-control']">
              <template #default="{ close }"><slot name="connector-control" :close="(reason?: 'selection') => closeResourcePicker(close, reason, captureInputFocus())" /></template>
            </ChatConnectorChips>
            <slot v-if="!textOnly && !compactLayout" name="shop-control" />
            <slot v-if="!textOnly && !compactLayout" name="expert-control" />
          </div>
          <div class="chat-composer__trailing-actions">
          <slot name="model-control" />
          <slot v-if="compactLayout" name="permission-control">
            <YjTooltip text="查看权限审批"><button
              class="chat-composer__permission yj-control yj-control--pill"
              type="button"
              aria-label="查看权限审批：只读访问，禁止写入"
              aria-haspopup="dialog"
              @click="emit('show-permission')"
            ><YjIcon name="shield" size="sm" :stroke-width="1.5" /></button></YjTooltip>
          </slot>
          <template v-if="streaming">
            <slot
              name="active-turn-action"
              :disabled="submissionBusy"
              :interrupt="requestActiveTurnInterrupt"
            >
              <YjTooltip text="停止生成"><button
                class="chat-composer__send chat-composer__send--stop"
                type="button"
                :disabled="submissionBusy"
                aria-label="停止生成"

                @click="requestActiveTurnInterrupt"
              >
                <YjIcon class="chat-composer__stop-icon" name="stopFilled" size="xs" :stroke-width="0" />
              </button></YjTooltip>
            </slot>
          </template>
          <YjTooltip v-else :text="sendBusy ? null : sendLabel"><button

            class="chat-composer__send"
            type="button"
            :disabled="sendDisabled"
            :aria-busy="sendBusy || (waitingForModel && !draftBlocksSend) || undefined"
            :aria-label="sendLabel"

            @click="submit"
          >
            <YjIcon :name="showSendSpinner ? 'loading' : 'send'" size="md" :class="{ 'chat-composer__send-spinner': showSendSpinner }" />
          </button></YjTooltip>
          </div>
          <div v-if="dropHint" class="chat-composer__drop-overlay" aria-hidden="true">
            <span class="chat-composer__drop-icon"><YjIcon name="attachment" size="md" :stroke-width="1.5" /></span>
            <span>{{ dropHint }}</span>
          </div>
        </div>
      </div>
      <div v-if="!textOnly && mode === 'new'" class="chat-composer__settings" role="group" aria-label="工作空间与权限">
        <slot name="workspace-control">
          <button
            class="chat-composer__project chat-composer__project--button yj-control yj-control--pill"
            type="button"
            :disabled="submissionBusy || streaming"
            :aria-label="selectedProject ? `更换工作空间，当前工作空间 ${projectName}` : '选择工作空间'"

            aria-haspopup="dialog"
            @click="emit('pick-project')"
          >
            <YjIcon name="folder" size="sm" :stroke-width="1.5" />
            <span class="chat-composer__project-name">{{ projectName }}</span>
            <YjIcon class="yj-control__chevron" name="chevronDown" size="xs" tone="muted" />
          </button>
        </slot>
        <slot name="permission-control">
          <button
            class="chat-composer__permission yj-control yj-control--pill"
            type="button"
            aria-label="查看权限审批：只读访问，禁止写入"

            aria-haspopup="dialog"
            @click="emit('show-permission')"
          >
            <YjIcon name="shield" size="sm" :stroke-width="1.5" />
            <span class="chat-composer__permission-label">权限审批</span>
            <span class="chat-composer__permission-value">只读 · 禁止写入</span>
            <YjIcon class="yj-control__chevron" name="chevronDown" size="xs" tone="muted" />
          </button>
        </slot>
      </div>
    </div>
    <ChatReadinessNotice
      v-if="mode === 'new'"
      :notice="readiness"
      :recovery-available="recoveryAvailable"
      :busy="submissionBusy"
      @recover="emit('recover')"
    />
    <p
      class="chat-composer__submission-status"
      role="status"
      aria-live="polite"
      aria-atomic="true"
    >
      {{ submissionAnnouncement || dropHint }}
    </p>
    <p
      v-if="visibleValidationMessage"
      id="chat-composer-validation"
      class="chat-composer__validation"
      role="alert"
    >
      {{ visibleValidationMessage }}
    </p>
    <p v-if="attachmentErrorMessage(attachmentErrorCode)" class="chat-composer__validation" role="alert">
      {{ attachmentErrorMessage(attachmentErrorCode) }}
    </p>
    <p v-if="attachmentConstraintMessage" class="chat-composer__validation" role="alert">
      {{ attachmentConstraintMessage }}
    </p>
    <div v-if="unavailableConnectors.length" role="alert">
      <p v-for="connector in unavailableConnectors" :key="connector.id" class="chat-composer__validation">
        {{ connector.name }} 暂不可用（{{ connector.unavailableReason }}）
        <NButton text size="small" :disabled="connectorSelectionLocked" :aria-label="`取消选用 ${connector.name}`" @click="removeUnavailableConnector(connector.id)">取消选用</NButton>
      </p>
    </div>
  </section>
</template>

<style scoped>
.chat-composer {
  --chat-composer-action-row-height: calc(var(--yj-space-10) + var(--yj-space-3));

  width: min(100%, var(--yj-layout-chat-composer-max));
}

.chat-composer--reply {
  --chat-composer-field-shadow: var(--yj-shadow-chat-composer);
}

.chat-composer__surface--with-settings {
  --chat-composer-field-shadow: var(--yj-shadow-chat-composer);

  border-radius: var(--yj-radius-chat-composer);
  background: var(--yj-color-bg-composer-tray);
}

.chat-composer__submission-status {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  border: 0;
  margin: -1px;
  clip: rect(0 0 0 0);
  overflow: hidden;
  white-space: nowrap;
}

.chat-composer__settings {
  display: flex;
  flex-wrap: wrap;
  min-width: 0;
  align-items: center;
  gap: var(--yj-space-1) var(--yj-space-2);
  padding: var(--yj-space-1) var(--yj-space-2);
}

.chat-composer__project {
  min-width: 0;
  max-width: min(100%, var(--yj-layout-chat-workspace-control-max));
  flex: 0 1 auto;
  border: 0;
  color: var(--yj-color-text-primary);
  background: transparent;
  text-align: left;
}

.chat-composer__project > .yj-icon { color: inherit; }

.chat-composer__project--button {
  cursor: pointer;
  transition: background var(--yj-motion-fast) var(--yj-ease-standard);
}

.chat-composer__project--button:hover:not(:disabled) {
  background: var(--yj-color-control-hover);
}
.chat-composer__project--button:active:not(:disabled) { background: var(--yj-color-control-pressed); }
.chat-composer__project--button:disabled { color: var(--yj-color-text-disabled); opacity: 1; }

.chat-composer__project-name {
  min-width: 0;
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.chat-composer__label {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  border: 0;
  margin: -1px;
  clip: rect(0 0 0 0);
  overflow: hidden;
  white-space: nowrap;
}

.chat-composer__permission {
  flex: none;
  border: var(--yj-border-width) solid transparent;
  color: var(--yj-color-text-primary);
  background: transparent;
}

.chat-composer__attachment-action {
  display: inline-flex;
  flex: none;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: var(--yj-border-width) solid transparent;
  color: var(--yj-color-text-secondary);
  background: transparent;
}

.chat-composer__attachment-action:hover:not(:disabled) {
  border-color: var(--yj-color-border-default);
  color: var(--yj-color-text-primary);
  background: var(--yj-color-bg-subtle);
}

.chat-composer__permission:hover { background: var(--yj-color-control-hover); }
.chat-composer__permission:active { background: var(--yj-color-control-pressed); }

.chat-composer__project--button:focus-visible,
.chat-composer__attachment-action:focus-visible,
.chat-composer__permission:focus-visible,
.chat-composer__send:focus-visible {
  outline: var(--yj-focus-ring-width) solid var(--yj-color-focus-ring);
  outline-offset: var(--yj-space-1);
}

.chat-composer__project--button:focus-visible { z-index: 2; }

.chat-composer__permission-value {
  min-width: 0;
  overflow: hidden;
  color: var(--yj-color-text-primary);
  font-weight: var(--yj-font-weight-semibold);
  text-overflow: ellipsis;
}

.chat-composer__field {
  container: chat-composer / inline-size;
  position: relative;
  z-index: 1;
  min-width: 0;
  overflow: hidden;
  border: var(--yj-border-width) solid var(--yj-color-border-subtle);
  border-radius: var(--yj-radius-chat-composer);
  background: var(--yj-color-bg-card);
  box-shadow: var(--chat-composer-field-shadow, none);
  transition: border-color var(--yj-motion-fast) var(--yj-ease-standard), box-shadow var(--yj-motion-fast) var(--yj-ease-standard);
}

.chat-composer__readiness + .chat-composer__surface { margin-top: var(--yj-space-2); }

.chat-composer .chat-composer__surface--decorated {
  position: relative;
  container: home-composer / inline-size;
  margin-top: var(--yj-home-mascot-clearance);
}

.chat-composer__field--drag-active {
  border-style: dashed;
  border-color: var(--yj-color-border-control);
}

.chat-composer__attachments {
  position: relative;
  z-index: 1;
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  gap: var(--yj-space-2);
  padding: var(--yj-space-3) var(--yj-space-3) 0;
  margin: 0;
  list-style: none;
}

.chat-composer__capsule { min-width: 0; max-width: 100%; display: flex; }

.chat-composer__attachment {
  display: grid;
  min-width: 0;
  min-height: var(--yj-space-12);
  grid-template-columns: var(--yj-space-8) minmax(0, 1fr) auto;
  align-items: center;
  gap: var(--yj-space-2);
  padding: var(--yj-space-2);
  border: var(--yj-border-width) solid var(--yj-color-border-subtle);
  border-radius: var(--yj-radius-md);
  background: var(--yj-color-bg-subtle);
}

.chat-composer__attachment--error_terminal,
.chat-composer__attachment--expired {
  border-color: color-mix(in srgb, var(--yj-color-error) 32%, transparent);
  background: var(--yj-color-error-soft);
}

.chat-composer__attachment-icon {
  display: inline-flex;
  width: var(--yj-space-8);
  height: var(--yj-space-8);
  align-items: center;
  justify-content: center;
  border-radius: var(--yj-radius-sm);
  color: var(--yj-color-text-primary);
  background: var(--yj-color-bg-card);
}

.chat-composer__attachment-copy {
  display: flex;
  min-width: 0;
  flex-direction: column;
}

.chat-composer__attachment-copy strong {
  overflow: hidden;
  color: var(--yj-color-text-primary);
  font-size: var(--yj-font-size-caption);
  font-weight: var(--yj-font-weight-semibold);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.chat-composer__attachment-copy span {
  overflow: hidden;
  color: var(--yj-color-text-secondary);
  font-size: var(--yj-font-size-caption);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.chat-composer__attachment-actions {
  display: inline-flex;
  gap: var(--yj-space-1);
}

.chat-composer__attachment-action {
  width: var(--yj-space-8);
  height: var(--yj-space-8);
  border-radius: var(--yj-radius-sm);
}

.chat-composer__slash-hint-line,
.chat-composer__input :deep(.chat-composer__textarea) {
  padding: var(--yj-space-4);
  font: inherit;
  line-height: var(--yj-line-height-body);
}
.chat-composer__input :deep(.chat-composer__textarea) {
  display: block;
  width: 100%;
  min-height: calc(130px - var(--chat-composer-action-row-height));
  max-height: calc(min(calc(var(--yj-ui-viewport-height, 100vh) * 0.36), 280px) - var(--chat-composer-action-row-height));
  overflow-y: hidden;
  overscroll-behavior: contain;
  resize: none;
  box-sizing: border-box;
  border: 0;
  border-radius: inherit;
  outline: none;
  color: var(--yj-color-text-primary);
  background: transparent;
  caret-color: var(--yj-color-text-primary);
}

.chat-composer--reply :deep(.chat-composer__textarea) {
  min-height: calc(116px - var(--chat-composer-action-row-height));
}
.chat-composer--new .chat-composer__attachments + .chat-composer__input :deep(.chat-composer__textarea) {
  min-height: calc(122px - var(--chat-composer-action-row-height));
}
.chat-composer__input { position: relative; min-width: 0; border-radius: inherit; }
.chat-composer__input--thin-caret :deep(.chat-composer__textarea) { caret-color: transparent; }
.chat-composer__caret-layer { position: absolute; inset: 0; overflow: hidden; pointer-events: none; user-select: none; }
.chat-composer__caret-mirror { position: absolute; box-sizing: border-box; visibility: hidden; }
.chat-composer__caret { position: absolute; width: var(--yj-border-width); height: 1em; transform: translateY(-50%); background: var(--yj-color-text-primary); animation: composer-caret-blink 1s step-end infinite; }
@keyframes composer-caret-blink { 50% { opacity: 0; } }
@media (prefers-reduced-motion: reduce) {
  .chat-composer__caret { animation: none; }
}
@media (forced-colors: active) {
  .chat-composer__caret { display: none; }
  .chat-composer__input--thin-caret :deep(.chat-composer__textarea) { caret-color: auto; }
}
.chat-composer__connector-prefix { width: max-content; max-width: calc(100% - var(--yj-space-8)); margin: var(--yj-space-4) var(--yj-space-4) 0; }
.chat-composer__connector-prefix + .chat-composer__textarea { padding-top: var(--yj-space-2); }
.chat-composer__input--inline-prefix .chat-composer__connector-prefix { position: absolute; top: var(--yj-space-4); left: var(--yj-space-4); margin: 0; }
.chat-composer__input--inline-prefix .chat-composer__textarea { padding-top: var(--yj-space-4); text-indent: var(--connector-prefix-width); }
/* Skill selections share the existing first line; never create a layout row. */
.chat-composer__input--skills .chat-composer__connector-prefix {
  position: absolute;
  top: var(--yj-space-3);
  left: var(--yj-space-3);
  display: flex;
  align-items: center;
  gap: var(--yj-space-3);
  max-width: calc(100% - var(--yj-space-8) - var(--yj-line-height-body) * 4);
  padding: var(--yj-space-1);
  margin: 0;
  overflow-x: auto;
  scrollbar-width: none;
  overscroll-behavior-x: contain;
  scroll-padding-inline: var(--yj-space-1);
}
.chat-composer__input--skills .chat-composer__connector-prefix::-webkit-scrollbar { display: none; }
.chat-composer__textarea::placeholder { color: var(--yj-color-text-tertiary); opacity: 1; }
.chat-composer__input :deep(.chat-composer__textarea[contenteditable]) { overflow-y: auto; }
.chat-composer__slash-hint {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
  user-select: none;
}
.chat-composer__slash-hint-line {
  position: relative;
  visibility: hidden;
  text-indent: var(--connector-prefix-width);
  white-space: pre-wrap;
  overflow-wrap: break-word;
}
.chat-composer__slash-hint-label {
  position: absolute;
  visibility: visible;
  margin-inline-start: var(--yj-space-1);
  color: var(--yj-color-text-tertiary);
  text-indent: 0;
  white-space: nowrap;
}

.chat-composer__actions {
  position: relative;
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  align-items: center;
  gap: var(--yj-space-3);
  min-width: 0;
  padding: 0 var(--yj-space-3) var(--yj-space-3);
}

.chat-composer__trailing-actions { display: flex; align-items: center; gap: var(--yj-space-2); flex-shrink: 0; }

.chat-composer__leading-actions {
  display: flex;
  width: 100%;
  min-width: 0;
  align-items: center;
  gap: var(--yj-space-1);
  flex-wrap: wrap;
}

.chat-composer--reply .chat-composer__leading-actions,
.chat-composer--expert .chat-composer__leading-actions {
  flex-wrap: wrap;
  overflow: visible;
}

@container chat-composer (max-width: 680px) {
  .chat-composer__actions {
    --chat-composer-control-label-display: none;
    --chat-composer-control-width: var(--yj-control-height-sm);
    --chat-composer-control-padding: 0;
  }
}

.chat-composer__permission {
  width: var(--chat-composer-control-width, auto);
  min-width: 0;
  max-width: 100%;
  flex: 0 1 auto;
  border: 0;
  padding-inline: var(--chat-composer-control-padding, var(--yj-space-3));
  overflow: hidden;
}

.chat-composer__permission :deep(.yj-icon) { color: inherit; }
.chat-composer__permission-label,
.chat-composer__permission-value,
.chat-composer__permission > .yj-control__chevron { display: var(--chat-composer-control-label-display, inline-flex); }

.chat-composer--compact {
  --chat-composer-control-label-display: none;
  --chat-composer-control-width: var(--yj-control-height-sm);
  --chat-composer-control-padding: 0;
}

.chat-composer--compact .chat-composer__field {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  align-items: center;
  gap: var(--yj-space-1);
  padding: var(--yj-space-2);
}

.chat-composer--compact .chat-composer__input { grid-area: 1 / 2; }
.chat-composer--compact .chat-composer__actions { display: contents; }
.chat-composer--compact .chat-composer__leading-actions { grid-area: 1 / 1; flex-wrap: nowrap; }
.chat-composer--compact .chat-composer__trailing-actions { grid-area: 1 / 3; gap: var(--yj-space-1); }
.chat-composer--compact .chat-composer__textarea {
  height: var(--yj-line-height-body);
  min-height: var(--yj-line-height-body);
  max-height: var(--yj-line-height-body);
  padding: 0 var(--yj-space-1);
  border-radius: 0;
}

.chat-composer__drop-overlay {
  /* Share the add button's grid cell so the controls still size the toolbar. */
  position: absolute;
  z-index: 4;
  grid-area: 1 / 1 / 2 / 2;
  inset: 0;
  display: flex;
  align-items: center;
  gap: var(--yj-space-2);
  color: var(--yj-color-text-primary);
  background: var(--yj-color-bg-card);
  font-size: var(--yj-font-size-body);
  font-weight: var(--yj-font-weight-medium);
  line-height: var(--yj-control-line-height);
  pointer-events: none;
  user-select: none;
}

.chat-composer__drop-icon {
  display: grid;
  flex: none;
  width: var(--yj-layout-chat-action-size);
  height: var(--yj-layout-chat-action-size);
  place-items: center;
  border-radius: var(--yj-radius-lg);
  color: var(--yj-color-on-brand);
  background: var(--yj-color-brand-primary);
}

.chat-composer__drop-icon .yj-icon { color: inherit; }

.chat-composer--compact .chat-composer__drop-overlay { grid-column: 1 / -1; }
@container chat-composer (max-width: 400px) {
  .chat-composer__drop-overlay { grid-column: 1 / -1; }
}

@media (prefers-reduced-motion: no-preference) {
  .chat-composer__drop-overlay > * {
    animation: chat-drop-hint-in var(--yj-motion-fast) var(--yj-ease-standard);
  }
}
@keyframes chat-drop-hint-in {
  from { opacity: 0; transform: translateY(var(--yj-space-1)); }
}

.chat-composer__validation {
  margin: var(--yj-space-2) var(--yj-space-4) 0;
  color: var(--yj-color-semantic-error-ink);
  font-size: var(--yj-font-size-caption);
  line-height: var(--yj-line-height-caption);
}

.chat-composer__send {
  display: inline-flex;
  flex: 0 0 var(--yj-layout-chat-action-size);
  width: var(--yj-layout-chat-action-size);
  height: var(--yj-layout-chat-action-size);
  align-items: center;
  justify-content: center;
  justify-self: end;
  padding: 0;
  border: 0;
  border-radius: var(--yj-radius-full);
  color: var(--yj-color-text-on-accent);
  background: var(--yj-color-brand-primary);
  box-shadow: none;
}

.chat-composer__send :deep(.yj-icon) { color: inherit; }
@media (prefers-reduced-motion: no-preference) {
  .chat-composer__send-spinner { animation: chat-send-spin var(--yj-motion-chat-task-spin) linear infinite; }
}
@keyframes chat-send-spin { to { transform: rotate(360deg); } }
.chat-composer__send:hover:is(:enabled, [aria-busy="true"]) { background: var(--yj-color-brand-hover); }
.chat-composer__send:active:not(:disabled):not(.chat-composer__send--stop) { background: var(--yj-color-brand-active); }
.chat-composer__send:disabled:not([aria-busy="true"]) { color: var(--yj-color-text-disabled); background: var(--yj-color-control-disabled-bg); cursor: not-allowed; }
.chat-composer__send[aria-busy="true"] { opacity: 1; cursor: progress; }
.chat-composer__send--stop { color: var(--yj-color-bg-card); background: var(--yj-color-text-primary); }
.chat-composer__send--stop:hover:not(:disabled) { background: var(--yj-color-text-secondary); }
.chat-composer__send--stop:active:not(:disabled) { background: var(--yj-color-text-tertiary); }
/* Lucide Square occupies 18 of its 24 viewBox units. */
.chat-composer__stop-icon { width: calc(var(--yj-layout-chat-stop-square-size) * 4 / 3); height: calc(var(--yj-layout-chat-stop-square-size) * 4 / 3); fill: currentColor; }
.chat-composer__stop-icon :deep(rect) { rx: calc(var(--yj-radius-xs) / 2); }

button:disabled { cursor: not-allowed; opacity: 0.64; }

@media (max-width: 560px) {
  .chat-composer__permission-value { display: none; }
  .chat-composer__attachments { grid-template-columns: minmax(0, 1fr); }
}

@media (prefers-reduced-motion: reduce) {
  .chat-composer__project--button,
  .chat-composer__field { transition: none; }
}
</style>
