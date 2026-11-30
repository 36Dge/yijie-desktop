# yijie-desktop

**本机开发默认入口（2026-10-31）：`pnpm client:dev`。** 保留现有完整功能、身份和历史，前端热更新，原生改动正常退出后增量编译重启；固定构建目录，不逐次留新包或做全量备份。`tauri:dev` 和 `tauri:demo-fast` 为同一入口。详见[固定开发客户端](docs/development-client.md)。以下 generation 流程仅用于显式打包交付，保留原校验。

FEAT-164 原主工作目录日常模式：在本仓用 `pnpm daily:prepare --generation YYYYMMDD-NN` 构建新制品；完成该来源的受限验收与明确激活后，用 `pnpm daily:open --generation YYYYMMDD-NN` 运行，追加 `--pause-kimi` 可暂停 Kimi。这些命令编译/运行本仓实际源码，输出存本仓 `.local/builds/primary/`，不转调 `yijie/.local/daily-source`。当前已验收 generation 以元仓 FEAT-164 最新交付报告为准；未批准的 generation 拒绝启动。详见[主目录部署](docs/feat164-primary-deployment.md)。固定开发入口见上文，其开发状态不代表打包发布资格。

> 2026-09-05：FEAT-137 已按“Owner 永久终止、未完成验收”收尾。普通与 stable 入口均使用现存 FEAT-136 两补丁 Runtime；stable 保留 FEAT-134/136，审批 v6、原生 opt-in 和 UI 均停用。Contracts 权威为 `4d3f967938dde1c86ca34003a0a5628717f96262:docs/retirements/FEAT-137.json`。历史 v6 lock/checker、存储读取和源码不作活动入口，也不代表验收 PASS；完整记录见相邻 yijie 仓库 FEAT-137 的 `03-termination.md`。

易界 AI Mac 桌面端，使用 Tauri v2、Vue 3、Vite、TypeScript、Pinia、Vue Router、Naive UI 和 pnpm。

2026-10-13：FEAT-158接入普通canonical本地客户端，保留原应用身份、数据和会话；日常“扩展”入口提供技能与专家。启动、同构建重开及关闭专家后的兼容读取方式见 [本地开发](docs/local-development.md)。

## FEAT-173 内置视频

当前固定开发客户端自动装配视频创建与查询 MCP，使用与内置生图相同的运营凭据；用户无需安装或输入 Key。普通聊天支持文生视频和当前图片生视频，选定专家后不会使用内置视频兜底。结果复用对话流的视频预览、播放和保存。停止只结束本地等待，后续可查询原任务。真实模型与播放保存的验收状态见元仓 FEAT-173 实施记录。开发回退仅关闭视频：正常退出后执行 `YIJIE_FEAT173_VIDEO_MCP=false pnpm client:dev`，同一会话数据保留。

## 内置生图（FEAT-172）

日常客户端通过原「易界.app」或 `pnpm client:dev` 使用应用自带的 `yijie_media.generate_image`。方舟凭据由运营方预置，图片与视频共用同一受管条目；普通用户无需安装 MCP 或输入供应商 Key。显式选择专家后使用其配置的能力，专家不可用或执行失败也保留选择，不调用易界内置能力兜底。结果沿用对话流预览与保存。

## 仓库职责

- 卖家登录和店铺授权引导；
- Chat 对话流；
- Agent 任务进度展示；
- 工具调用审批；
- Listing、广告、合规、物流、经营分析等工作流入口；
- 本地 Codex / Agent Host sidecar 管理；
- Mac App 签名、打包和自动更新。

## 不负责什么

- 不负责 Admin 管理后台；
- 不负责业务后端主状态；
- 不负责平台 API token 管理；
- 不负责连接器实现；
- 不负责 RAG 检索实现；
- 不负责 Codex 源码维护。

## 本地开发

FEAT-178 的受控手机号登录候选使用独立入口 `pnpm tauri:login-local`。签名配置、阿里云凭据弹窗和验收入口见[本地账号客户端](docs/personal-login-local.md)。

标准 Tauri 本地启动默认使用无需用户登录的 Demo 快速闭环入口：

```bash
pnpm tauri:dev
```

`pnpm tauri:demo-fast` 是同一入口的显式别名。两者都会直达 Chat 主页面并自动启动本地
Agent Host / Codex Runtime。只有明确调试底层 Tauri 且不需要完整业务环境时才使用
`pnpm tauri:dev:raw`。详细边界见
[`docs/local-development.md`](docs/local-development.md)。

```bash
pnpm install
pnpm dev
```

底层 Tauri 调试（不装配完整业务环境）：

```bash
pnpm tauri:dev:raw
```

设计系统文档：

```bash
pnpm docs:dev
```

前端 UI 与交互规范位于 `docs/design/docs/design/`。

## 测试与构建

```bash
pnpm lint
pnpm test
pnpm build
cargo check --manifest-path src-tauri/Cargo.toml
```

`pnpm test` 默认执行 `demo_fast` 测试面，不运行历史 S10D-H production harness checker。
只有明确验证 `production_hardened` 时运行 `pnpm test:production-hardened` 或
`make test-production-hardened`；该入口保留 S10D-H checker，在其 WAL/axe RCA 完成前应继续如实失败。

## 安全要求

桌面端不得持久化平台 access token。高风险工具调用必须展示审批卡片，并由 `yijie-api` 与 `yijie-agent-host` 执行策略校验。

FEAT-125 本地类生产认证环境的受限 CA、`localhost` origin、Keychain v2 迁移与签名验证边界见
[`docs/security/FEAT-125-G3-NP-LOCAL.md`](docs/security/FEAT-125-G3-NP-LOCAL.md)。

FEAT-164 now also has an explicit, separate `--packaged --kimi-k31-daily --prepare-only` build path. It retains the daily workflow/media composition without launching the App or workflow services. The daily maintenance action requires its own fixed identity and storage admission; actual daily data activation is not authorized by this candidate implementation. See [daily deployment](docs/feat164-daily-deployment.md).
