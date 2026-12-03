# AGENTS.md

## 适用范围

本文件适用于 `yijie-desktop` 整个仓库。目录中若出现更具体的 `AGENTS.md`，修改对应目录时以更具体的规则为准。

## 仓库职责

`yijie-desktop` 是易界 AI 面向卖家的 Mac 桌面端，负责登录与店铺授权引导、Chat、Agent 任务进度、工具调用审批、结果展示、本地 sidecar 生命周期和 Mac App 发布。

技术栈为 Tauri v2、Vue 3、Vite、TypeScript、Pinia、Vue Router、Naive UI、pnpm 和 Rust。

## 仓库边界

- 不实现 Admin 管理后台、平台连接器或 Codex Runtime 源码；
- 不直接访问 PostgreSQL、Redis 或第三方电商平台 API；
- 不在前端持有或持久化平台 access token、refresh token、cookie 和生产凭据；
- 不绕过 public/production 服务端权限、审批或审计策略执行高风险操作；
- 本机日常业务使用短信账号，Native 和账号服务校验当前用户、租户与权限。旧 Demo 的固定身份已退役；
- 原生能力只放在 Tauri/Rust 边界，不为了普通前端逻辑新增 command 或 capability。

## 当前实现状态

- 活跃应用代码位于 `src/`，当前页面、API client 和样式仍是早期骨架；
- `src/api/client.ts` 当前返回本地占位数据，不代表真实 Runtime 或后端已经接通；
- `pnpm generate` 当前只输出 `No generated assets yet`，没有 contract lock 或 generate-drift CI，不能满足不可变消费和发布门禁；
- `docs/design/docs/design/` 是设计系统的规范来源；
- `docs/design/exports/` 是待逐步迁移的参考实现，不是应用运行时代码，禁止从 `src/` 直接导入；
- `YjIcon`、图标 registry、设计 token 和部分 `Yj*` 组件尚未完整迁移到活跃的 `src/`，不得假定这些模块已经存在；
- sidecar 尚未形成完整发布闭环，不能把开发期占位行为描述为已打包能力。

## 代码组织

- `src/pages/`：页面组合、路由级状态和用户工作流；
- `src/components/`：可复用 UI，不承载网络或原生副作用；
- `src/stores/`：跨页面共享状态，不把所有请求状态集中成全局状态；
- `src/api/`：后端和 Agent Host I/O、错误映射及契约适配；
- `src/domain/`：与 Vue、Tauri 和传输协议解耦的领域类型与纯逻辑；
- `src/router/`：路由定义和导航边界；
- `src-tauri/`：Tauri 配置、Rust command、sidecar 和 Mac 原生能力；
- `docs/design/`：设计规范、文档站和迁移参考，不参与应用打包。

页面负责组合，API 层负责 I/O，领域层负责纯规则，store 只管理确实需要共享的状态。不要让 Vue 组件直接拼接协议、调用数据库或管理 sidecar 进程细节。

## Design System 与 UX

- 修改复杂页面或交互前，先阅读 `docs/design/docs/design/` 中对应的 pattern、component、token 和 AI/Codex 规则；
- 设计系统迁移期间，以活跃 `src/` 的真实能力为准。需要尚未迁移的 `Yj*` 组件时，应从 exports 参考实现中有边界地迁入或重新实现，并补充验证；
- 新增重要界面时优先建立所需 token、Naive UI 主题覆盖、图标 registry 和基础组件，不继续扩散硬编码颜色、字号、间距、圆角、阴影或 z-index；
- Naive UI 是默认组件库，不引入第二套通用 UI 库；图标统一走批准后的 Lucide registry，图表统一使用 ECharts 和易界主题；
- 页面必须覆盖 loading、empty、error、permission denied 和 ready 状态，并为可重试错误提供明确恢复路径；
- 默认中文文案，亮色和暗色主题都可用；至少验证 `1180x760` 最小窗口，不允许文本、工具栏和关键操作重叠；
- 交互需要可键盘操作、可见焦点和合理的语义标签；仅有图标的按钮必须有可访问名称；
- 2026-11-11 用户确认：对话流中的所有产物文档预览（视频、图片除外）统一向下滚动、逐页连续渲染；对话内、右侧栏及其全屏预览均不得出现易界提供的页码下拉、上一页／下一页、上一段／下一段或工作表分页选择器。多页、多工作表和长文内容必须自动接续，不能仅隐藏控件而丢失后续内容；Office 版式与内容模式都遵守此规则。分页只可作为内部有界读取机制，保持现有授权、资源预算和关闭释放流程。
- 2026-11-07 用户确认 tooltip 仅保留在图标按钮、正文网址、图表数据与产物文件路径上。普通标题、摘要、命令、名称、状态、卡片文案及店铺／模型／工作空间等文字选择入口默认不加 tooltip；不得把 `title`、`aria-label` 或截断文本批量转换为提示气泡。其他位置须有用户明确需求，统一提示样式不代表授权新增提示。
- 涉及店铺、广告、Listing、库存、价格、买家消息等高影响操作时，必须提供确认或审批承接点，并展示服务端返回的审计结果；
- 不提交真实卖家数据、平台 token、cookie、凭据或未授权品牌资产。

## 契约与数据

- 每个任务先标记 `contract-impact = none | additive | semantic | breaking`；分类覆盖跨进程、跨仓、跨版本及持久化/重放边界，`none` 必须说明 Desktop、API/Agent Host 与本地持久状态均无可观察变化；
- 按 `breaking > semantic > additive > none` 的最高风险唯一选择；任一受支持交互可能失效即 breaking，不确定时不能假定 additive/none；
- 对接真实接口前先在 `yijie-contracts` 更新、评审并形成不可变 tag 或完整 commit；本仓固定精确引用后，相关实现才可合并或启用；
- 不为真实接口手写一份与契约重复的 DTO；当前占位 client 应在接入时被明确替换或隔离；
- 请求字段只能在 provider 已支持后发送；响应字段、enum 和事件必须覆盖 unknown/版本不兼容，不能把穷举类型假设成永远封闭；
- 把请求失败、超时、取消、权限拒绝和版本不兼容映射成可测试的 UI 状态；
- 不根据假设决定认证会话、token 存储、租户上下文或离线缓存策略。

dirty/floating sibling 只能用于本地候选验证，不能作为发布来源。兄弟元仓存在时同时
遵循 `../yijie/docs/dev/contract-first.md`。

## Tauri 安全规则

修改以下内容前必须向用户确认设计和权限范围：Tauri capabilities、CSP、外部 URL、Rust command、plugin、sidecar、shell、文件系统、Keychain、安全存储、自动更新、签名和公证。

- capability 遵循最小权限原则，command 必须校验输入并限制可访问资源；
- 禁止把 shell 参数、路径或外部 URL 未经校验地传给原生层；
- 当前未实现的 Keychain 或安全存储能力不得用 localStorage 临时代替；
- 日志和错误信息不得包含凭据、平台 token、PII 或完整商家数据。

## 必须先确认的决策

- 真实认证、会话、租户上下文和敏感信息存储方案；
- 新增依赖、Tauri plugin、capability、command、sidecar 或外部网络目标；
- API 或 Agent Host 协议变化及任何跨仓库改动；
- 高风险操作的审批交互、失败恢复和审计要求；
- 发布渠道、签名、公证、自动更新和生产配置。

## 纯页面 UI 改动的验证范围（2026-11-07 用户确认）

本规则适用于仅调整页面布局、样式、文案、图标或前端展示交互，且不涉及契约、接口或原生逻辑改动的任务。

- 只执行本次改动相关的检查：受影响文件的 lint、相关组件／页面用例及必要的 UI 验证；类型检查或前端构建按实际需要补充，不作为每次必跑清单。
- 不运行原生测试（Rust／Tauri／Go／Codex Runtime／Agent Host）、全量前端回归、后端／数据库集成测试或跨仓全套验证；不因页面消费既有接口而运行未改动服务的测试或契约生成／兼容性检查。
- 执行前先核对命令的真实范围，优先使用文件、模块或用例筛选；不得机械调用会连带原生测试或全量回归的聚合命令，如部分仓库的 `make lint`、`make test` 或无筛选的 `pnpm test`。
- 若同时改变契约、接口、后端／原生逻辑、权限或持久化语义，则不属于纯页面 UI 调整，应按真实影响范围补充原有验证；不得仅凭修改的是前端文件就跳过必要检查。
- 定向验证仍遵守用户长期安全条款，并应用已有安全排除清单；未执行的相关检查如实记录，不把局部通过描述为全量回归通过。

本规则优先于下文及历史文档中对纯 UI 改动更宽泛的命令清单和完成标准；其他类型改动的验证要求保持。用户未明确要求扩大验证范围时，不为纯页面 UI 调整追加原生测试或全量回归。

## 开发与验证

本机日常开发使用桌面或个人「应用程序」中的「易界 AI.app」，终端入口为 `pnpm client:dev`。`pnpm tauri:dev`、`pnpm tauri:demo-fast` 和 `pnpm tauri:login-local` 也启动同一签名账号客户端。业务验证使用账号自己的工作空间。旧 Demo 的聊天与定时记录已封存。

日常账号窗口复用 Vite 的 Vue、CSS 与前端模块热更新。需要整页刷新的改动只在空闲登录页自动刷新，保留进行中的认证与工作空间。Native、Host、账号服务和启动配置改动通过菜单或 ⌘Q 正常退出重开。Runtime 等预构建依赖按登记的制品核验。打包和专用验收走静态前端。[日常账号客户端](docs/development-client.md)

图标由 `scripts/development-entry.swift` 和 `pnpm client:install-entry` 维护。图标会等待 Docker，账号启动器通过 Infra 的 `scripts/account-workflows.py` 管理账号工作流服务。按应用自身流程正常退出，保留服务的错误和业务数据。

统一使用 pnpm，不混用 npm 或 yarn。提交 `pnpm-lock.yaml` 和 `src-tauri/Cargo.lock`，不提交 `node_modules/`、`dist/`、Rust `target/`、本地环境文件或生产凭据。

以下命令是按需入口，不是每次改动的必跑清单：

```bash
pnpm install
make lint
make test
make build
pnpm tauri:dev
pnpm docs:build
```

`pnpm tauri:dev:raw` 供底层 Tauri 调试。账号登录、数据归属及实际业务验收使用上面的日常入口。

默认 `pnpm test` / `make test` 使用 `demo_fast` 测试面；历史 S10D-H checker 只由显式
`pnpm test:production-hardened` / `make test-production-hardened` 执行。不得通过刷新 digest
把未完成的 S10D-H WAL/axe RCA 伪装成 PASS。

2026-11-07 用户要求：只执行与本次改动相关的验证，不默认运行全量回归；只有用户明确要求时才执行全量测试。此条覆盖历史文档中的全量验证要求。

- 文档改动检查受影响文档；仅涉及文档站构建行为时执行对应构建验证；
- Vue、TypeScript、store、API 或领域逻辑改动只对受影响文件做 lint、相关组件或领域测试，按需要补充类型检查或构建；不默认运行 `make lint`、`make test` 或无筛选的 `pnpm test`；
- 仅 Rust 或 Tauri 改动执行受影响模块的格式、静态检查及筛选后的原生测试；纯前端改动不运行原生测试；
- 定向测试同样必须应用 `scripts/test-safety-exclusions.json` 的文件和用例名排除规则；直接调用 Vitest/Cargo 前也须先核对，不因缩小测试范围而漏掉安全筛选。
- UI 改动应实际检查亮色、暗色和最小窗口，记录无法执行的视觉或原生验证。

## 完成标准

- 代码位于正确边界，未把业务、协议或原生副作用塞进页面组件；
- 设计规范与当前实现状态一致，新增 UI 没有继续制造设计系统债务；
- loading、empty、error、permission denied 和 ready 状态完整；
- 高风险操作、安全权限和敏感数据处理符合约束；
- 当 `contract-impact != none` 时按权威源路由：公共 wire 提供契约不可变引用、consumer pin 与未知值/失败 conformance；本地持久状态、sidecar/native 或 deployment interface 提供相应 schema/config/version 引用、升级/回滚兼容和受影响平台验证；不适用的 contracts 字段写 `N/A + 理由`；`none` 只需分类理由；
- 与改动对应的 lint、测试、构建和视觉检查通过；
- 未完成的 sidecar、签名、公证或真实接口验证被明确说明。
