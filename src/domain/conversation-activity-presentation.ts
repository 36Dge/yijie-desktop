import { observedProgressMessages, tailCommentaryCandidate } from "./conversation-process";
import { traceDiagnosticBlocksLive } from "./conversation-trace-liveness";
import { reasoningSummaryIsCurrent } from "./conversation-reasoning-summary";
import { showConversationActivity } from "./conversation-tool-visibility";
import { deepSearchEvidence, deepSearchReceipt, activityEntriesForItem, activityNativeItem, activityToolTitle, mcpCallStart, type ConversationActivityEntry } from "./conversation-activity-entry";
import type { ConversationTimelineItemViewModel as Item, ConversationTimelineTurnViewModel as Turn } from "./conversation-timeline";

export type ConversationActivityHeaderState =
  | Readonly<{kind: "summary"}>
  | Readonly<{kind: "thinking"; label?: string; entry?: ConversationActivityEntry}>
  | Readonly<{kind: "active"; entry: ConversationActivityEntry}>;
export type ConversationActivityGroup = Readonly<{ identity: string; items: readonly Item[]; entries: readonly ConversationActivityEntry[]; state: ConversationActivityHeaderState }>;
export type ConversationReadingNode =
  | Readonly<{ kind: "activity"; identity: string; group: ConversationActivityGroup }>
  | Readonly<{ kind: "message" | "attention"; identity: string; item: Item; searchCalls?: readonly Item[]; commentaryOccurrences?: readonly Item[]; process: boolean; answerCandidate: boolean }>;

function unsupportedDisplayOnly(item: Item): boolean {
  return item.presentation === "unknown" && item.domainStatus === "completed" &&
    !item.busy && item.execution === null && item.reasoning === null &&
    item.contentBlocks.length > 0 && item.contentBlocks.every(block => block.type === "unknown" && block.code === "unsupported_content");
}

/** Pure reading index. Ordinary reasoning is context, not a tool row or boundary.
 * Original phases and identities are never rewritten; there is no event reduction or persistence. */
export function conversationActivityPresentation(turn: Turn, attentionIds: ReadonlySet<string> = new Set(), preserveUnclassified = false, commentaryMode: "all" | "latest" = "all"): readonly ConversationReadingNode[] {
  const nodes: ConversationReadingNode[] = [];
  // Current providers may omit phase. Reuse the existing Codex-compatible
  // reading rule: only an observed continuation can fold an intermediate
  // message, and the last readable answer is never hidden by trailing work.
  const observed = preserveUnclassified ? new Set<string>() : observedProgressMessages(turn.items);
  const candidate = tailCommentaryCandidate(turn.items);
  const visibleItems = turn.items.filter(item => item.approval?.status === "pending" || showConversationActivity(item));
  // Filter each call before choosing the representative of a shared operation.
  const searches = new Map<string, Map<string, Item>>();
  const imageViewNumbers = new Map<string, number>();
  for (const item of visibleItems) {
    if (activityNativeItem(item)?.type === "imageView") imageViewNumbers.set(item.identity, imageViewNumbers.size + 1);
    const id = deepSearchReceipt(item)?.operation_id;
    if (!id) continue;
    const calls = searches.get(id) ?? new Map<string, Item>();
    const existing = calls.get(item.identity);
    calls.set(item.identity, existing ? deepSearchEvidence(existing, [item]) : item);
    searches.set(id, calls);
  }
  const ordered = new Map(Array.from(searches, ([id, calls]) => [id, Array.from(calls.values())] as const));
  const rendered = new Set<string>();
  const repeatedTitles = new Set<string>();
  const seenTitles = new Set<string>();
  for (const item of visibleItems) {
    const receipt = deepSearchReceipt(item);
    if (receipt?.operation_id && ordered.get(receipt.operation_id)?.[0]?.identity !== item.identity) continue;
    const execution = item.execution;
    if (execution?.kind !== "tool" || ("native" in execution && execution.native.item.type !== "mcpToolCall")) continue;
    const title = activityToolTitle(item);
    if (seenTitles.has(title)) repeatedTitles.add(title);
    seenTitles.add(title);
  }
  const searchCalls = (item: Item) => {
    const id = deepSearchReceipt(item)?.operation_id;
    return id ? ordered.get(id) : undefined;
  };
  const commentaryByText = new Map<string, Item[]>();
  let pending: Item[] = [];
  const flush = () => {
    if (!pending.length) return;
    const identity = `${turn.identity}:activity:${pending[0]!.identity}`;
    const entries = pending.flatMap(item => {
      const related = searchCalls(item);
      const itemEntries = activityEntriesForItem(item).map(entry => {
        const start = repeatedTitles.has(entry.title) ? mcpCallStart(item) : undefined;
        return start == null ? entry : {...entry, repeatCallTimeMs: start};
      });
      if (related) return itemEntries.map(entry => ({...entry, searchCalls: related}));
      const imageViewNumber = imageViewNumbers.size > 1 ? imageViewNumbers.get(item.identity) : undefined;
      return imageViewNumber ? itemEntries.map(entry => ({...entry, imageViewNumber})) : itemEntries;
    });
    nodes.push({kind: "activity", identity, group: {identity, items: pending, entries, state: {kind: "summary"}}});
    pending = [];
  };
  for (const item of visibleItems) {
    const related = searchCalls(item);
    if (related) {
      if (related[0]!.identity !== item.identity || rendered.has(item.identity)) continue;
      rendered.add(item.identity);
    }
    // Every fact stays in turn.items. Only explicit reasoning diagnostics are
    // attention rows; ordinary reasoning never anchors a tool group.
    if (item.presentation === "reasoning" && !["stream_gap", "runtime_error", "protocol_error", "host_shutdown", "limit_exceeded"].includes(item.reasoning?.reasonCode ?? "")) continue;
    const attention = attentionIds.has(item.identity) || item.approval?.status === "pending" ||
      Boolean(item.activityLabel) || (item.availability === "partial" && ["commentary", "assistant_unclassified", "final_answer"].includes(item.presentation)) || (item.reasoning != null && (item.reasoning.reasonCode != null || item.reasoning.status === "incomplete")) ||
      (item.presentation === "unknown" && !unsupportedDisplayOnly(item)) ||
      (item.availability === "unavailable" && !unsupportedDisplayOnly(item));
    if (item.presentation === "user_message") commentaryByText.clear();
    let commentaryOccurrences: Item[] | undefined;
    if (!attention && (item.presentation === "commentary" || item.presentation === "assistant_unclassified") &&
        item.contentBlocks.every(block => block.type === "text")) {
      const body = item.contentBlocks.map(block => block.type === "text" ? block.text : "").join("").replace(/\r\n?/g, "\n").trim();
      if (body && item.phase === "active" && [...commentaryByText.keys()].some(previous => previous.startsWith(body))) continue;
      if (body && item.presentation === "commentary" && item.domainStatus === "completed") {
        const earlier = commentaryByText.get(body);
        if (earlier) {
          earlier.push(item);
          continue;
        }
        commentaryOccurrences = [item];
        commentaryByText.set(body, commentaryOccurrences);
      }
    }
    if (attention || !["reasoning", "command", "tool", "web_search", "unknown"].includes(item.presentation)) {
      flush();
      const answerCandidate = item.identity === candidate;
      const process = !answerCandidate && (
        item.presentation === "commentary" || item.presentation === "context_update" || observed.has(item.identity)
      );
      nodes.push({kind: attention ? "attention" : "message", identity: item.identity, item, answerCandidate, process,
        ...(commentaryOccurrences ? {commentaryOccurrences} : {}), ...(related ? {searchCalls:related} : {})});
    } else pending.push(item);
  }
  flush();
  const latest = nodes[nodes.length - 1];
  if (latest?.kind === "activity" && traceIsLive(turn)) {
    const active = [...latest.group.entries].reverse().find(entry => entry.item.busy);
    const retry = turn.traceNotices?.[turn.traceNotices.length - 1];
    const retrying = retry?.scope === "turn" && retry.method === "error" && retry.willRetry === true && retry.sequence === turn.traceSequence;
    let state: ConversationActivityHeaderState;
    if (retrying) {
      state = {kind: "thinking", label: "正在重试…", entry: active};
    } else if (active) {
      state = {kind: "active", entry: active};
    } else {
      state = reasoningSummaryIsCurrent(turn) ? {kind: "summary"} : {kind: "thinking"};
    }
    nodes[nodes.length - 1] = {...latest, group: {...latest.group, state}};
  }
  if (commentaryMode === "latest") {
    const latestCommentary = [...nodes].reverse().find(node => node.kind === "message" && node.item.presentation === "commentary" && (node.item.busy || node.item.contentBlocks.some(block => (block.type === "text" || block.type === "code") && block.text.trim())));
    // Build boundaries before hiding older commentary. Adjacent groups remain
    // separate even when the public separator is omitted in latest mode.
    return nodes.filter(node => node.kind !== "message" || node.item.presentation !== "commentary" || node === latestCommentary);
  }
  return nodes;
}

export function traceIsLive(turn: Turn): boolean {
  return turn.liveObserved === true && turn.source === "native_observed" &&
    turn.statusSource === "runtime_notification" && turn.domainStatus === "in_progress" && turn.availability !== "unavailable" && !traceDiagnosticBlocksLive(turn.diagnostic);
}

export function traceCurrentStatus(turn: Turn, hasDeliveredArtifact = false): string | null {
  if ((turn.liveObserved === true && turn.source === "native_observed" && turn.statusSource === "runtime_notification" && turn.domainStatus === "waiting_approval") || turn.items.some(item => item.approval?.status === "pending")) return "等待你的确认";
  if (!traceIsLive(turn)) return null;
  if (reasoningSummaryIsCurrent(turn)) return null;
  // Current tool/thinking feedback belongs to the latest group's header.
  const nodes = conversationActivityPresentation(turn);
  const lastNode = nodes[nodes.length - 1];
  if (lastNode?.kind === "activity") return null;
  const retry = turn.traceNotices?.[turn.traceNotices.length - 1];
  if (retry?.scope === "turn" && retry.method === "error" && retry.willRetry === true && retry.sequence === turn.traceSequence) return "正在重试…";
  const latest = turn.items[turn.items.length - 1];
  if (latest?.presentation === "context_update" && latest.contextUpdateState === "in_progress") return null;
  if (latest?.presentation === "commentary" && latest.busy && latest.contentBlocks.some(block => (block.type === "text" || block.type === "code") && block.text.trim())) return null;
  if (latest && ["final_answer", "assistant_unclassified"].includes(latest.presentation) && latest.contentBlocks.some(block => (block.type === "text" || block.type === "code") && block.text.trim())) return null;
  if (latest?.presentation === "reasoning" && latest.busy) return "正在思考";
  return hasDeliveredArtifact || turn.mediaGeneration?.size ? null : "等待模型继续输出";
}
