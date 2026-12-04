import { describe, expect, it } from "vitest";
import type { RuntimeApproval } from "../api/runtime-permission-client";
import { isPendingUserApproval, reviewableAction } from "./runtime-approval-presentation";

const receipt: RuntimeApproval = {
  id: "019c1a00-0000-7000-8000-000000000001", kind: "auto_review", status: "rejected",
  summary: "command", reason: "Internal assessment of this sample.", scope: "",
};

describe("chat approval presentation", () => {
  it.each([
    [{ type: "command", command: "wc -c sample", cwd: "/work" }, "终端命令", ["wc -c sample", "工作目录 /work"]],
    [{ type: "execve", program: "wc", argv: ["wc", "sample note"], cwd: "/work" }, "运行程序", ["wc", "参数 0 · wc", "参数 1 · sample note", "工作目录 /work"]],
    [{ type: "applyPatch", files: ["one.txt", "two.txt"], cwd: "/work" }, "更改文件", ["one.txt", "two.txt", "工作目录 /work"]],
    [{ type: "networkAccess", target: "example.test", host: "example.test", port: 443, protocol: "https" }, "访问网络", ["example.test", "https · example.test · 443"]],
    [{ type: "mcpToolCall", server: "notes", toolName: "lookup" }, "调用工具", ["notes", "lookup"]],
    [{ type: "requestPermissions", permissions: { network: { enabled: true }, fileSystem: { read: ["/work/sample"], write: null } } },
      "申请权限", ["允许访问网络", "读取 /work/sample"]],
    [{ type: "requestPermissions", permissions: { fileSystem: { read: null, write: null, entries: [
      { access: "read", path: { type: "special", value: { kind: "project_roots", subpath: "notes" } } },
      { access: "deny", path: { type: "glob_pattern", pattern: "*.tmp" } },
    ] } } }, "申请权限", ["读取 :project_roots/notes", "禁止 *.tmp"]],
  ] as const)("only exposes the operation and visible scope on explicit review (%j)", (action, title, details) => {
    const input = { ...receipt, scope: JSON.stringify(action) };
    expect(isPendingUserApproval(input)).toBe(false);
    expect(reviewableAction(input)).toEqual({ id: input.id, title, details });
  });

  it("accepts only an identifiable current action for voluntary review", () => {
    const valid = JSON.stringify({ type: "command", command: "pwd", cwd: "/ordinary" });
    expect(reviewableAction({ ...receipt, scope: valid, summary: "子任务：command" })?.title).toBe("子任务 · 终端命令");
    for (const status of ["pending", "approved", "cancelled", "unavailable"] as const) {
      expect(reviewableAction({ ...receipt, scope: valid, status })).toBeNull();
    }
    for (const scope of ["已脱敏", "{}", '{"type":"command"}', '{"type":"requestPermissions","permissions":{"futureScope":"sample"}}']) {
      expect(reviewableAction({ ...receipt, scope })).toBeNull();
    }
  });
});
