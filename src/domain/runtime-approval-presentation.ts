import type { RuntimeApproval } from "../api/runtime-permission-client";

export type PendingUserApproval = RuntimeApproval & {
  kind: "command" | "file_change" | "permissions";
  status: "pending";
};

export function isPendingUserApproval(request: RuntimeApproval): request is PendingUserApproval {
  return request.status === "pending" && !request.mcp &&
    (request.kind === "command" || request.kind === "file_change" || request.kind === "permissions");
}

export interface ReviewableAction {
  id: string;
  title: string;
  details: string[];
}

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function texts(value: unknown): value is string[] {
  return Array.isArray(value) && value.every(item => typeof item === "string");
}

function onlyKeys(value: Record<string, unknown>, keys: readonly string[]): boolean {
  return Object.keys(value).every(key => keys.includes(key));
}

// Render the scope offered by native requestPermissions. An unrecognised or
// incomplete scope must not become a one-click authorisation.
function permissionDetails(value: unknown): string[] | null {
  if (!record(value) || !onlyKeys(value, ["network", "fileSystem"])) return null;
  const details: string[] = [];
  if (value.network != null) {
    if (!record(value.network) || !onlyKeys(value.network, ["enabled"])) return null;
    if (value.network.enabled === true) details.push("允许访问网络");
    else if (value.network.enabled != null && value.network.enabled !== false) return null;
  }
  const fs = value.fileSystem;
  if (fs != null) {
    if (!record(fs) || !onlyKeys(fs, ["read", "write", "entries", "globScanMaxDepth"])) return null;
    if (fs.entries != null) {
      if (!Array.isArray(fs.entries)) return null;
      for (const entry of fs.entries) {
        if (!record(entry) || !record(entry.path)) return null;
        const access = entry.access === "read" ? "读取" : entry.access === "write" ? "写入" : entry.access === "deny" ? "禁止" : null;
        const path = entry.path;
        let target = path.type === "path" ? path.path : path.type === "glob_pattern" ? path.pattern : null;
        if (path.type === "special" && record(path.value) && typeof path.value.kind === "string") {
          const special = path.value.kind === "unknown" ? path.value.path : `:${path.value.kind}`;
          const subpath = path.value.subpath;
          if (typeof special !== "string" || (subpath != null && typeof subpath !== "string")) return null;
          target = subpath ? `${special}/${subpath}` : special;
        }
        if (!access || typeof target !== "string" || !target) return null;
        details.push(`${access} ${target}`);
      }
    } else {
      for (const [key, label] of [["read", "读取"], ["write", "写入"]] as const) {
        const paths = fs[key];
        if (paths == null) continue;
        if (!texts(paths)) return null;
        details.push(...paths.map(path => `${label} ${path}`));
      }
    }
    if (typeof fs.globScanMaxDepth === "number") details.push(`目录匹配深度 ${fs.globScanMaxDepth}`);
  }
  return details.length ? details : null;
}

// The opt-in review command needs the original handle and an identifiable
// operation. Never forward the Guardian rationale or the serialized action.
export function reviewableAction(request: RuntimeApproval): ReviewableAction | null {
  if (request.kind !== "auto_review" || request.status !== "rejected") return null;
  let action: unknown;
  try { action = JSON.parse(request.scope); } catch { return null; }
  if (!record(action)) return null;
  const make = (title: string, details: string[]): ReviewableAction => ({
    id: request.id, title: request.summary.startsWith("子任务：") ? `子任务 · ${title}` : title, details,
  });
  switch (action.type) {
    case "command":
      return typeof action.command === "string" && typeof action.cwd === "string"
        ? make("终端命令", [action.command, `工作目录 ${action.cwd}`]) : null;
    case "execve":
      return typeof action.program === "string" && texts(action.argv) && typeof action.cwd === "string"
        ? make("运行程序", [action.program, ...action.argv.map((arg, i) => `参数 ${i} · ${arg}`), `工作目录 ${action.cwd}`]) : null;
    case "applyPatch":
      return texts(action.files) && action.files.length > 0 && typeof action.cwd === "string"
        ? make("更改文件", [...action.files, `工作目录 ${action.cwd}`]) : null;
    case "networkAccess":
      return typeof action.target === "string" && typeof action.protocol === "string" && typeof action.host === "string" && typeof action.port === "number"
        ? make("访问网络", [action.target, `${action.protocol} · ${action.host} · ${action.port}`]) : null;
    case "mcpToolCall":
      return typeof action.server === "string" && typeof action.toolName === "string"
        ? make("调用工具", [action.server, action.toolName, ...[action.connectorName, action.connectorId].filter((v): v is string => typeof v === "string")]) : null;
    case "requestPermissions": {
      const details = permissionDetails(action.permissions);
      return details ? make("申请权限", details) : null;
    }
    default: return null;
  }
}
