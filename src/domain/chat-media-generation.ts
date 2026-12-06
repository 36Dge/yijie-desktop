import type { ArtifactProjection } from "./chat-artifact";
import { activityNativeItem } from "./conversation-activity-entry";
import { traceIsLive } from "./conversation-activity-presentation";
import type { ConversationTimelineTurnViewModel } from "./conversation-timeline";

export type MediaGenerationWait = Readonly<{
  kind: "image" | "video";
  label: string;
  percent: number | null;
  loading: boolean;
}>;

export function artifactGenerationWait(artifact: ArtifactProjection): MediaGenerationWait | null {
  const { kind, status, progressStage, progressPercent } = artifact;
  if (kind !== "image" && kind !== "video") return null;
  switch (status) {
    case "announced":
    case "generating":
      return { kind, label: "生成中", percent: progressPercent, loading: false };
    case "processing":
      return { kind, label: progressStage === "finalizing" ? "收尾中" : "处理中", percent: progressPercent, loading: false };
    case "transferring":
      return { kind, label: "加载中…", percent: null, loading: true };
    default:
      return null;
  }
}

// Seedance has no generation percentage. Before artifact handoff the Host
// exposes the native tool identity and a closed, display-only receipt summary.
function builtinVideoWait(turn: ConversationTimelineTurnViewModel): MediaGenerationWait | null {
  for (let i = turn.items.length - 1; i >= 0; i--) {
    const item = turn.items[i]!;
    const call = activityNativeItem(item);
    if (call?.type !== "mcpToolCall" || call.mcp?.server !== "yijie_media") continue;
    const tool = call.mcp.tool;
    if (tool !== "generate_video" && tool !== "get_video_result") continue;
    const wait = { kind: "video", percent: null, loading: false } as const;
    if (item.busy) {
      return { ...wait, label: tool === "generate_video" ? "正在提交视频任务" : "正在查询视频结果" };
    }
    if (call.status !== "completed" || call.mcp.resultKind !== "text" || item.availability === "unavailable") return null;
    switch (call.resultSummary) {
      case "视频请求正在准备，尚未确认受理": return { ...wait, label: "正在准备视频任务" };
      case "视频任务正在处理中": return { ...wait, label: "等待视频生成" };
      case "继续查询已有视频任务，未重复创建": return { ...wait, label: "等待原视频任务结果" };
      case "视频已生成，等待取回交付":
      case "视频已生成，正在确认交付": return { ...wait, label: "正在接收视频", loading: true };
      default: return null;
    }
  }
  return null;
}

export function liveMediaGeneration(turn: ConversationTimelineTurnViewModel, media: readonly ArtifactProjection[]) {
  if (!traceIsLive(turn)) return;
  const waits = new Map<string, MediaGenerationWait>();
  for (const artifact of media) {
    const wait = artifactGenerationWait(artifact);
    if (wait) waits.set(artifact.artifactId, wait);
  }
  // A provider video reference owns its entire handoff, including failure.
  // Other media in this turn can finish while the video is still pending.
  if (!media.some(artifact => artifact.kind === "video" && artifact.provenance === "provider")) {
    const wait = builtinVideoWait(turn);
    if (wait) waits.set("builtin-video", wait);
  }
  return waits.size ? waits : undefined;
}
