// @vitest-environment happy-dom
import { enableAutoUnmount, mount } from "@vue/test-utils";
import { afterEach, describe, expect, it } from "vitest";
import type { NativeConversationView, NativeItem } from "../../api/generated/native-conversation-private.gen";
import type { ArtifactProjection } from "../../domain/chat-artifact";
import { presentMediaTimeline } from "../../domain/chat-media-presentation";
import { traceItem } from "../../domain/conversation-activity-fixtures";
import { selectConversationTimeline } from "../../domain/conversation-timeline";
import { composeConversationView, type ConversationItemSnapshot } from "../../domain/conversation-view";
import ChatArtifactList from "./ChatArtifactList.vue";
import ChatTimeline from "./ChatTimeline.vue";

enableAutoUnmount(afterEach);

function videoCall(id: string, tool: string, status: NativeItem["status"], resultSummary?: string) {
  return traceItem(id, "mcpToolCall", { status, resultSummary, mcp: {
    server: "yijie_media", tool, resultKind: resultSummary ? "text" : "absent",
    texts: resultSummary ? [{ index: 0, text: resultSummary }] : [], diagnostics: [],
  } });
}

const submitted = videoCall("create", "generate_video", "completed", "视频任务正在处理中");
const query = videoCall("query", "get_video_result", "inProgress");
const artifact: ArtifactProjection = {
  sessionId: "trace-session", turnId: "trace-turn", artifactId: "video", kind: "video", provenance: "provider",
  status: "announced", ordinal: 0, progressPercent: null, progressStage: null, displayName: null,
  mediaType: null, sizeBytes: null, localCommittedAt: null, expiresAt: null, hasPoster: false, errorCode: null, retryable: null,
};
function present(items: NativeItem[], options: Partial<Pick<NativeConversationView, "source" | "status" | "diagnostic" | "turnId">> & {
  media?: ArtifactProjection[]; observed?: boolean;
} = {}) {
  const { media = [], observed = true, source = "native_observed", status = "inProgress", turnId = artifact.turnId, diagnostic } = options;
  const sessionId = artifact.sessionId;
  const view: NativeConversationView = {
    sessionId, turnId, runtimeThreadId: "thread", runtimeTurnId: turnId, revision: "1", availability: "available",
    source, status, diagnostic, statusSource: "runtime_notification", terminalObserved: status !== "inProgress",
    items: items.map((item, ordinal) => ({ item, ordinal, lastMethod: item.status === "inProgress" ? "item/started" : "item/completed" })),
  };
  const references: ConversationItemSnapshot[] = media.map((record, index) => ({
    threadId: record.sessionId, turnId: record.turnId, kind: "artifact", itemId: record.artifactId, ordinal: 1000 + index,
    status: record.status === "ready" ? "completed" : "streaming",
    contentBlocks: [{ blockIndex: 0, type: "artifact_reference", artifactId: record.artifactId, label: null }],
  }));
  const state = composeConversationView({ threads: [{ threadId: sessionId, status: "ready" }], turns: [], items: [] }, [view], [], [], references);
  const timeline = selectConversationTimeline(state, sessionId, undefined, { protectApprovalProcessContent: false, liveTurnId: observed ? turnId : null });
  return presentMediaTimeline(timeline, (item, block) => media.filter(record =>
    record.sessionId === item.threadId && record.turnId === item.turnId && record.artifactId === block.artifactId)).timeline!;
}

describe("live chat media generation", () => {
  it("keeps one visible card from submission through successive observations, even with process details folded", async () => {
    const live = (...items: NativeItem[]) => present(items);
    const view = mount(ChatTimeline, { props: { timeline: live(videoCall("create", "generate_video", "inProgress")) } });
    const card = view.get(".media-wait").element;
    expect(view.get(".media-wait [role=status]").text()).toBe("正在提交视频任务");
    await view.get(".chat-turn-group__process-toggle").trigger("click");
    const results = [
      [live(submitted), "等待视频生成"],
      [live(submitted, query), "正在查询视频结果"],
      [live(submitted, videoCall("query", "get_video_result", "completed", "视频任务正在处理中")), "等待视频生成"],
      [live(submitted, videoCall("query", "get_video_result", "completed", "视频已生成，等待取回交付")), "正在接收视频"],
    ] as const;
    for (const [timeline, label] of results) {
      await view.setProps({ timeline });
      expect(view.findAll(".media-wait")).toHaveLength(1);
      expect(view.get(".media-wait").element).toBe(card);
      expect(view.get(".media-wait").isVisible()).toBe(true);
      expect(view.get(".media-wait [role=status]").text()).toBe(label);
      expect(view.find("[role=progressbar], video, .artifact-video__preview").exists()).toBe(false);
    }
    await view.setProps({ timeline: live(submitted, videoCall("query", "get_video_result", "completed", "视频已交付")) });
    expect(view.find(".media-wait").exists()).toBe(false);
  });

  it("uses only reported artifact percentages and hands the reference to the final output once", async () => {
    const image = { ...artifact, artifactId: "image", kind: "image" as const, status: "ready" as const };
    const view = mount(ChatTimeline, { props: { timeline: present([query], { media: [image] }) },
      slots: { "artifact-reference": ({ block }) => block.artifactId } });
    expect(view.get(".media-wait").text()).toBe("正在查询视频结果");
    for (const percent of [0, 42.5, 99.99]) {
      await view.setProps({ timeline: present([query], { media: [image, { ...artifact, status: "processing", progressStage: "processing", progressPercent: percent }] }) });
      expect(view.findAll(".media-wait")).toHaveLength(1);
      const progress = view.get('[role=progressbar][aria-label="视频生成进度"]');
      expect(progress.attributes("aria-valuenow")).toBe(String(percent));
      expect(progress.text()).toBe(`${Math.trunc(percent * 10) / 10}%`);
    }
    await view.setProps({ timeline: present([query], { media: [{ ...artifact, status: "transferring", progressPercent: 99.99 }] }) });
    expect(view.get(".media-loading").text()).toBe("加载中…");
    expect(view.find("[role=progressbar]").exists()).toBe(false);
    const ready = { ...artifact, status: "ready" as const };
    await view.setProps({ timeline: present([query], { media: [ready] }) });
    expect(view.find(".media-wait, .chat-turn-output__artifacts").exists()).toBe(false);
    await view.setProps({ timeline: present([submitted], { media: [ready], status: "completed", observed: false }) });
    expect(view.find(".media-wait").exists()).toBe(false);
    expect(view.get(".chat-turn-output__artifacts").text()).toContain(ready.artifactId);
  });

  it("ends the wait on failure, stop, loss of live observation, or a switch to another turn", async () => {
    const items = [submitted, query];
    const view = mount(ChatTimeline, { props: { timeline: present(items) } });
    const other = { ...query, id: "other", mcp: { ...query.mcp!, server: "another_service" } };
    const snapshots = [
      present([submitted, videoCall("query", "get_video_result", "completed", "视频生成未完成，未重新提交")]),
      present([submitted, videoCall("query", "get_video_result", "failed")]),
      present([submitted, videoCall("query", "get_video_result", "completed", "视频状态暂未确认")]),
      present(items, { diagnostic: "stream_gap" }),
      present(items, { status: "interrupted" }),
      present(items, { source: "native_rebuilt" }),
      present(items, { observed: false }),
      present(items, { status: "completed" }),
      present([other, traceItem("comment", "agentMessage", { text: "正在生成视频", phase: "commentary" })], { turnId: "later-turn" }),
    ];
    for (const timeline of snapshots) {
      await view.setProps({ timeline });
      expect(view.find(".media-wait, [role=progressbar]").exists()).toBe(false);
    }
  });

  it("shows an unfinished historical media reference without restarting its animation or showing a stale percentage", async () => {
    const view = mount(ChatArtifactList, { props: { contextId: "context", generationUnconfirmed: true,
      artifacts: [{ ...artifact, status: "generating", progressPercent: 32 }] } });
    expect(view.get("[role=status]").text()).toBe("视频生成进度待确认");
    await view.setProps({ artifacts: [{ ...artifact, status: "transferring", progressPercent: 32 }] });
    expect(view.get("[role=status]").text()).toBe("视频交付状态待确认");
    expect(view.find(".media-wait, [role=progressbar], button, video").exists()).toBe(false);
  });
});
