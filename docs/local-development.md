# 本地开发

日常业务验证使用本机账号版。可以在桌面或个人「应用程序」打开「易界 AI.app」，也可以从本仓运行以下命令。

```bash
pnpm client:dev
```

`pnpm tauri:dev` 和 `pnpm tauri:demo-fast` 是同义命令。首次通过短信认证后进入个人空间。日常账号窗口可直接看到 Vue、CSS 和受支持的 TypeScript 热更新。修改原生代码、后端或启动配置后，正常退出再打开即可。[启动、重开与固定依赖](development-client.md) · [账号环境](personal-login-local.md)

## 聊天权限

账号客户端提供三档权限。普通新对话默认选中“完全访问”。首次发送前须由当前用户在本租户勾选风险说明并确认，已确认后可直接发送。手动选择“请求批准”或“帮我批准”对当前草稿有效，创建成功后下一份草稿恢复默认。升级前已保存的草稿选择优先，已有对话继续读取各自的权限。定时计划草案和定时执行使用专用策略。

`contract-impact = semantic`。本次调整的是 Desktop 在 SQLCipher v13 权限表上选取下一份草稿策略的规则。确认记录、会话模式及本地 IPC v1 的格式可由旧版本读取。新版本只在用户确认后持久化完全访问，回退时已建会话读取原模式，后续草稿遵循相应版本的默认规则。Host 沿用既有三档权限协议。

## Skills 与 Host 契约工具的来源选择

Skills 来源选择统一由 `scripts/resolve-skills-checkout.mjs` 承接：显式 `YIJIE_DESKTOP_SKILLS_DIR`
或 `--skills-root` 优先，指定来源不合格时直接失败，不自动替换。未指定时，优先使用 HEAD 与锁定
完整提交相同的 sibling；sibling 已前进或不存在时，使用已存在且 HEAD 精确匹配的
`.local/skills-pinned-<固定提交前7位>`。这些契约检查和资源同步命令遵循同一规则，
后续继续严格核对干净状态、canonical origin、provider 锁与文件摘要；不自动 checkout、下载或修改锁。
固定副本缺失时会提示准备该精确版本副本，或显式设置路径，不能用更新 digest 绕过。

2026-10-03 修复原因：本机 Skills sibling 在 `10c45bec29603b002e861e1499d5b4e684251af5`
后增加了空的备份提交 `488714a8d96f40806a257aae097683815b1dd458`，tree 完全相同，
但原总检查只选择 sibling，因严格 HEAD 校验被阻断。现复用已有固定版本副本；不回退 sibling，
不变更已评审的 Skills 版本。`contract-impact = none`：仅统一开发工具的固定依赖来源选择；
Desktop/API/Agent Host 跨进程接口、本地持久状态及实际消费的固定资源字节均无变化。

本次验证：未设置临时 Skills 路径的 `make lint` 全部通过（契约、ESLint、Vue/TS、Rust fmt、
all-targets Clippy）；`pnpm skills:check` 与 `pnpm skills:release-boundary` 通过；
6 项来源选择回归及 2 项真实固定契约/实现校验通过。显式指定已前进的 sibling 时仍按预期拒绝。
未执行包含强杀、权限破坏及攻击 fixture 的未筛选 `make test`，遵守用户长期安全条款；
因此以上结果不代表全库测试通过。此次未重新打包、签名或启动发布 App。

2026-10-16，旧 Host Skills v1/v4及普通Skills双渠道资源来源检查也复用上述固定提交选择机制，公共实现为
`scripts/resolve-pinned-checkout.mjs`。未指定 Host 路径时，历史契约检查使用精确 HEAD 的 sibling，
或 `.local/agent-host-pinned-<固定提交前7位>`；Skills v1 固定
`1b7bfd1ce4323e52035b2ba1e62842c2d332d9ed`，v4 固定
`96b1fa19783694aef583b614c492fd2b6b5c15cc`，各自原锁和内容摘要不变。
显式 `YIJIE_DESKTOP_AGENT_HOST_DIR`、`--agent-host-root` 或函数参数始终优先，脏目录、错误远端或缺少固定对象
仍由原检查器拒绝，不回退。选择器不会自动拉取、建立检出、切换分支、提交或刷新摘要。

历史参考副本只供读取锁定 Git 对象。本机通过两个独立 detached sparse worktree 准备，
工作区只展开 `api/contracts.lock`、`api/skills.lock`，其余固定对象由原 `git show` /
`git cat-file` 校验；不展开或执行历史攻击归档/进程故障 fixture。新建副本须在 sparse 模式下
初始化索引并确认 `git status --porcelain` 为空，不能忽略未完成检出留下的删除状态。
目录前缀不是信任依据，实际 HEAD、canonical origin、干净状态、完整 commit、provider 锁与
每份摘要仍必须通过。缺副本时按错误中的完整提交准备，不改变现有开发工作区。

实际运行候选继续使用当前 Host build checkout，并验证完整 source snapshot、原权限消费锁
及生成物；v4检查与普通Skills资源入口在原 local candidate 条件成立时不选择历史副本。
因此历史契约基线检查通过不授予旧 Host 运行新专家的资格，也不替代当前专家来源门禁。
`contract-impact = none`：仅修正开发工具的来源选择，原固定字节、启动权限、专家资产、
协议、数据库及历史均不变。修复与全量检查证据见元仓 FEAT-158/20。
本次默认 `make lint`、23项相关回归、双渠道 `skills:check`、`skills:release-boundary`、
当前专家Host候选及资源来源检查均通过；显式脏Host来源仍拒绝，历史副本也不能冒充当前执行来源。
此处是本地工程检查结果，不表示远端CI、全量故障测试或发布通过。

## 基础前端开发

```bash
pnpm install
pnpm dev
```

浏览器中的 Vite 开发服务提供前端热更新。底层 Tauri 调试另有独立命令：

```bash
pnpm tauri:dev:raw
```

以下为 FEAT-125 的独立认证实验配置。只在 loopback synthetic 服务配置下，同时设置以下值后，
Settings 才显示空白账号/密码表单，Rust runtime 才接受请求：

```bash
VITE_YIJIE_LOCAL_WHITELIST_LOGIN_ENABLED=true
VITE_YIJIE_ENV=local
YIJIE_DESKTOP_LOCAL_WHITELIST_LOGIN_ENABLED=true
YIJIE_ENV=local
YIJIE_DESKTOP_AUTH_ENVIRONMENT=local-integration
YIJIE_DESKTOP_LOCAL_WHITELIST_IDP_SECRETS_PATH=/absolute/path/to/ignored/feat-125.secrets.env
```

secret 文件必须属于当前用户、权限为 `0400` 或 `0600`、不是 symlink，并包含精确的
FEAT-125 local secret inventory。账号和密码每次手工输入，不写入 `.env`、源码、测试或日志。
`VITE_YIJIE_LOCAL_WHITELIST_LOGIN_ENABLED` 是前端表单的显示门，
`YIJIE_DESKTOP_LOCAL_WHITELIST_LOGIN_ENABLED` 是 native command 的运行时门；前者关闭时表单不进入 UI，
后者关闭或配置不完整时 command fail closed。系统浏览器登录入口始终保留，关闭本地表单不会改变既有登录路径。

构建检查：

```bash
pnpm lint
pnpm test
pnpm build
```

默认 `pnpm test` 等价于 `pnpm test:demo-fast`，覆盖业务用例与历史兼容门禁，但不执行历史
S10D-H production harness checker。需要显式验证生产加固基线时使用：

```bash
pnpm test:production-hardened
# 或同时执行 Rust tests
make test-production-hardened
```

`production_hardened` 入口不会刷新 S10D-H digest 或改变其 `FAIL/PAUSED` 账本；WAL/axe 的 RCA
与一次授权复跑完成前，该入口保持失败是预期行为。

## 定时任务

账号工作空间只显示本人的定时计划。原生端按当前账号核对计划的权限和执行条件。首页及普通聊天页的“通过当前输入创建定时任务”已移除。定时任务管理页右上角的“新建定时任务”打开创建表单。原 Demo 的计划和运行历史已封存。[迁移记录](../../yijie/docs/features/FEAT-179-account-first-daily-demo-migration/08-verification-report.md)

日常历史兼容：旧v1投递明确failed但projection仍queued时，只有turn payload精确匹配、无Runtime turn绑定、没有同轮非failed操作，且submission不是submitted/uncertain，才不占用全局调度通道。已有聊天自身的原索引/删除保护继续有效；不会把旧历史改成成功或重新投递。清理重试耗尽且lease已释放的记录仍留存，但不再冒充当前清理工作；pending或仍持有lease的清理照常阻挡。

专属聊天的首次create若从未尝试、已按原生恢复流程取消退款且仍无Host/Runtime绑定，则它只是已撤销运行的本地占位。后续显式确认可沿同一受管目录创建新会话/新操作，组合事务重验后更新当前专属关联；旧run、旧聊天和旧outbox继续留存且不得出站。已有真实绑定、已尝试、未释放或未知记录不适用此重建规则。

## 第一组专家候选的兼容记录（2026-10-16）

该次验收的 canonical expert producer 为 `dist/skills-experts-first-three-v011`，bundle `0.5.1`。
44 个资产包含原 38 普通 Skill、原 jd 0.1.3、新三位原 0.1.0 以及小红书/跨境的 0.1.1。
新修订使用不同受管 installation id，旧包、receipt 和精确会话引用保留；目录每位只显示最新版本，仍共 4 位真实专家。
历史版本解析继续校验完整 ExpertRef；只有权威目录确认安装目录互异且摘要相符的旧版本可与新版本共存。

数据库目录在连接打开前统一设置备份排除；不要对打开的 db、WAL、SHM 文件调用 Foundation
`getResourceValue` 或绕过 SQLite 另开/关闭同 inode 描述符，后者会释放进程的 POSIX 锁。
验收保留对照仅在正常退出后运行。修复证据与真实模型复验见元仓 FEAT-158/19。
