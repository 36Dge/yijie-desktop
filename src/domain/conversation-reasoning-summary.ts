import { createChatMarkdownParser } from "./chat-markdown";
import type { ConversationTimelineItemViewModel as Item, ConversationTimelineTurnViewModel as Turn } from "./conversation-timeline";

/** Only read text explicitly projected by the Host for the current conversation. */
export function projectedReasoningItems(turn: Turn, source: "summary" | "content"): readonly Item[] {
  return turn.items.flatMap(item => {
    if (item.presentation !== "reasoning" || item.availability === "unavailable" || item.reasoning?.reasonCode) return [];
    const contentBlocks = item.contentBlocks.filter(block => block.type === "text" && block.reasoningSource === source && block.text.trim());
    return contentBlocks.length ? [{...item, contentBlocks}] : [];
  });
}

/** Summary and content can belong to the same Item. Report its condition once,
 * even when its text is folded or it has no readable block. */
export function reasoningRecordNotice(turn: Turn): string {
  const records = turn.items.filter(item => item.presentation === "reasoning" && !item.reasoning?.reasonCode);
  const ended = ["completed", "interrupted", "failed"].includes(turn.domainStatus);
  const messages: string[] = [];
  if (ended && records.some(item => item.domainStatus === "started" || item.domainStatus === "streaming")) {
    messages.push("本轮已结束，有思考记录缺少结束标记。");
  }
  if (records.some(item => item.availability === "partial")) messages.push("思考记录不完整。");
  return messages.join("");
}

export function reasoningSummaryHeading(item: Item): string {
  const document = createChatMarkdownParser()(item.contentBlocks, "rich", true);
  const heading = [...document.nodes].reverse().find(node => node.kind === "heading" ||
    node.kind === "paragraph" && node.inlines.length === 1 && node.inlines[0]?.kind === "strong");
  const blocks = item.contentBlocks.filter(block => block.type === "text");
  const source = blocks[blocks.length - 1];
  const line = source?.text.trimEnd().split(/\r?\n/).reverse().find(value => value.trim()) ?? "";
  const text = heading && "inlines" in heading
    ? heading.inlines.map(inline => inline.text).join("")
    : source ? createChatMarkdownParser()([{...source, text: line}], "rich", true).text : "";
  const characters = Array.from(text.replace(/\s+/gu, " ").trim());
  return characters.length > 80 ? `${characters.slice(0, 80).join("")}…` : characters.join("");
}

/** A readable current summary owns one status location. Concurrent tools and
 * native retry notices keep their existing status precedence. */
export function reasoningSummaryIsCurrent(turn: Turn): boolean {
  const latest = turn.items[turn.items.length - 1];
  if (!latest?.busy || latest.presentation !== "reasoning" || latest.reasoning?.reasonCode || latest.availability === "unavailable" ||
    !latest.contentBlocks.some(block => block.type === "text" && block.reasoningSource === "summary" && block.text.trim())) return false;
  const notice = turn.traceNotices?.[turn.traceNotices.length - 1];
  if (notice?.scope === "turn" && notice.method === "error" && notice.willRetry === true && notice.sequence === turn.traceSequence) return false;
  for (const item of [...turn.items].reverse()) {
    if (["user_message", "commentary", "assistant_unclassified", "final_answer"].includes(item.presentation)) break;
    if (item.busy && ["command", "tool", "web_search"].includes(item.presentation)) return false;
  }
  return true;
}

export function conversationReasoningSummary(turn: Turn, live: boolean) {
  const items = projectedReasoningItems(turn, "summary");
  const latest = items[items.length - 1];
  if (!latest) return null;
  const active = live && reasoningSummaryIsCurrent(turn);
  const heading = reasoningSummaryHeading(latest);
  return {
    identity: `${turn.identity}:reasoning-summary`,
    items,
    heading,
    key: latest.identity,
    state: active ? "thinking" as const : "summary" as const,
  };
}
