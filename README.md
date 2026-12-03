# yijie-desktop

易界 AI Mac 桌面端使用 Tauri v2、Vue 3、Vite、TypeScript、Pinia、Vue Router、Naive UI 和 pnpm。

**本机日常使用短信登录的账号版。** 打开桌面或个人「应用程序」里的「易界 AI.app」，或在本仓运行 `pnpm client:dev`。运行中的账号窗口支持 Vue、CSS 和可热更新的 TypeScript 修改。原生端或服务端改动在正常退出重开后生效。[日常启动与更新范围](docs/development-client.md)

## FEAT-173 内置视频

日常账号客户端自动装配视频创建与查询 MCP，使用与内置生图相同的运营凭据；用户无需安装或输入 Key。普通聊天支持文生视频和当前图片生视频，选定专家后不会使用内置视频兜底。结果复用对话流的视频预览、播放和保存。停止只结束本地等待，后续可查询原任务。真实模型与播放保存的验收状态见元仓 FEAT-173 实施记录。

## 内置生图（FEAT-172）

日常客户端通过「易界 AI.app」或 `pnpm client:dev` 使用应用自带的 `yijie_media.generate_image`。方舟凭据由运营方预置，图片与视频共用同一受管条目；普通用户无需安装 MCP 或输入供应商 Key。显式选择专家后使用其配置的能力，专家不可用或执行失败也保留选择，不调用易界内置能力兜底。结果沿用对话流预览与保存。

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

`pnpm tauri:dev`、旧名 `pnpm tauri:demo-fast` 和 `pnpm tauri:login-local` 都进入账号版。账号服务、签名和运营凭据见[本地账号客户端](docs/personal-login-local.md)。

在浏览器调试前端可使用 Vite 热更新：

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

FEAT-164 的原打包部署及 FEAT-137 的终止结论分别见[历史部署规范](docs/feat164-primary-deployment.md)和[终止记录](../yijie/docs/features/FEAT-137-desktop-approval-interaction/03-termination.md)。
