import type { ArtifactProjection } from "./chat-artifact";
import { artifactGenerationWait } from "./chat-media-generation";

export function artifactImageStatus(artifact: ArtifactProjection): string {
  const wait = artifactGenerationWait(artifact);
  if (wait) return wait.label;
  switch (artifact.status) {
    case "cancelled": return "图片生成已取消";
    case "expired": return "图片已过期，无法预览或下载。";
    case "failed":
      switch (artifact.errorCode) {
        case "limit_exceeded": return "图片生成额度受限，请检查用量上限后重新提交。";
        case "unsupported_provider": return "图片服务暂不可用，请检查服务授权与配置。";
        case "integrity_failed": return "图片未通过校验，请重新提交生成需求。";
        case "resource_unavailable": return "暂时无法取得图片；原请求可能已受理，重新生成将发起新请求。";
        default: return artifact.retryable ? "图片生成失败，可在输入框重新提交需求。" : "图片生成失败，请调整需求后重新提交。";
      }
    default: return "图片暂时无法显示。";
  }
}
