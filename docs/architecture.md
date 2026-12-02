# Architecture

`yijie-desktop` 是卖家的 Mac 客户端。日常账号版通过系统浏览器完成短信认证，Rust 处理 OIDC 回调并向账号 API 核对个人租户和权限。桌面端按账号启动专属 Host，后者驱动 Codex Runtime 执行任务。UI 使用 Naive UI 展示任务结果与审批。

## 目录

- `src/router/`：桌面端路由；
- `src/stores/`：Pinia 状态；
- `src/pages/`：Chat、任务、设置等页面；
- `src/api/`：API client 占位；
- `src-tauri/`：Tauri v2 shell 和本地命令；
- `sidecars/`：未来放置 Codex 与 Agent Host sidecar。

Tauri 只启用主窗口所需的最小 capability。WebView CSP 仅允许本地 IPC、API 和 Agent Host 端口；新增远端域名或系统权限必须先完成安全评审并更新 capability。

FEAT-125 S5A 将 OIDC code flow、系统浏览器打开、loopback callback、token 刷新和
`GET /v1/me/tenants` / `GET /v1/me/capabilities` 固定传输保留在 Rust 边界内。WebView
不接收 access/refresh token，也不能传入 URL、HTTP method、任意 header 或 body。本机账号启动器配置专属 IdP 和 API。生产 IdP 与 API origin 仍受独立发布门禁约束。

## 本机日常身份

桌面快捷方式和 `pnpm client:dev` 使用签名账号客户端。账号服务确定数据归属，原生端按用户和租户打开个人存储并校验权限。旧固定 Demo 身份已退出活动服务，获准资产由指定个人账号承接，旧聊天与定时计划保留在封存来源。[日常启动](development-client.md) · [数据交接](../../yijie/docs/features/FEAT-179-account-first-daily-demo-migration/10-delivery-summary.md)

## FEAT-128 Structured Artifact native boundary

FEAT-128 S4 在 Rust/Tauri 边界内提供默认关闭的 structured Artifact authority。权威公共 wire 固定到
`yijie-contracts@ea48fe190e18afba728712d1e2cc79cda57f581b`；Desktop 只接受 v3 closed event/report schema，
校验 owner/session identity、canonical Host href、MIME、大小、SHA-256 与内容 magic，然后直接写入 SQLCipher
schema v8 BLOB。安全提交与 pending ACK intent 在同一事务完成；ACK 丢失可幂等重放，内容从本地 commit 起
保留 168 小时，过期清除写入 content-free receipt，session 删除通过外键级联并显式复核。

私有 `chat_load_history_v3` 只返回 opaque Artifact ID、类型、provenance、状态、单调进度和安全展示 metadata；
不返回正文、digest、Host href、绝对路径、token 或临时预览句柄。该只读 command 是 S4 唯一新增 WebView
边界；本切片没有资源正文读取面、capability、CSP、外部 origin、renderer/store、保存对话框或真实 provider
集成。native transfer 只有 `YIJIE_CHAT_ARTIFACTS_V3_ENABLED=true` 时可创建，未设置或任何其他值均关闭；
flag 关闭后已持久化 metadata 仍可只读恢复。这些后续能力分别留给 S5-S9，并继续受独立安全门禁约束。
