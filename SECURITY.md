# Security Policy

### 预览导航栏原文件另存为（2026-11-10）

用户明确要求在文件预览导航栏显示路径并提供另存为。Desktop 私有预览 schema 增加 `save` 动作及可选 `saveSupported` 能力，属于 additive；不增加 Tauri command、capability、公共协议或持久化格式。

`save` 仅接收原有 scoped source 与预览 revision。主 WebView、既有 profile、ReadSessions、owner／tenant／会话／消息绑定及来源限制继续执行。原文件名由 Native 已授权记录或引用路径提供；系统保存窗口独占目标路径选择，renderer 不接收 bytes 或传入 destination。Native 在窗口前后重新读取同一来源并核对 revision／格式，复用已有格式校验、扩展名、系统选择器、文件临时写入／原子落盘及 process epoch；操作期间用有界读取预算和单个保存对话框租约。取消不写入，授权失效或内容变化拒绝写入。

路径浮层的 messageFile 请求保持原规则。用户进一步明确要查看已生成文档的实际磁盘位置后，私有 schema 为 artifact／attachment 增加带 revision 的 locate 变体和 `locationSupported`。Native 先读取已授权来源，确认 revision，再由同 scope/session 的项目书签解析工作区；有界查找最多 4096 条目、8 层、64MiB 候选读取，仅返回格式／大小／完整 SHA-256 与预览一致的普通文件。macOS 内容读取使用 `O_NOFOLLOW_ANY` 等现有文件边界，返回前复核上下文和持久来源版本；不创建副本、不全盘扫描、不返回库文件路径或未校验的同名文件。未找到时返回明确错误。路径只保留在当前 toolbar 内存，身份、版本或标签变化即清除，迟到结果不复用。旧 Native 没有相应能力字段时，新 renderer 不发送扩展动作；产物／报告仍复用既有保存入口。

### FEAT-164 原主目录部署记录（Demo 退役前）

Owner要求从原主checkout构建运行。新[primary部署v3](docs/feat164-primary-deployment.md)仅将已审源码和受控新输出generation绑定到原日常Home；legacy1/2的分离来源约束保持。实际主checkout、源码commit/完整输入、制品、显式环境与D4/D5批准均重验；不复制旧授权、不自动刷新摘要、不执行D3、不改变Native身份/权限或计划grant。原源码WIP先独立可恢复保全，Runtime r5不改。没有新的模型/工具授权或隐式workflow恢复。

系统Quit AppleEvent仅通过Foundation标准`aevt/quit` handler接入既有ExitOwner，等待正常coordinator/sidecar/数据库收尾后才退出。该handler不接收业务payload或任意命令，不改delegate、不替换Runtime，不授予执行权限；源码/新制品与失败退出候选分别保留。退出码不能替代停止回执与WAL/句柄后态证据。

### FEAT-158 日常接入（2026-10-13）

Owner已授权canonical本地日常入口启用专家。保持原App身份、SQLCipher密钥与数据根、Host/Runtime Home及日常单实例锁；专家开关不同的日常实例不能同时打开同一库。复用SQL34/35和Host10增量迁移，旧会话、消息、outbox及审批/原生历史不回填专家、不重发；普通Skills仍使用原受管安装根，专家不投影到全局Skills。

显式关闭专家仅关闭新执行入口，保留SQL35/Host10兼容reader及原数据，不降级数据库。已绑定专家的会话不能在关闭后绕过绑定按普通请求执行；新普通会话沿原权限链工作。来源、精确资源、当前Native scope、原生审批与逐次连接器授权保持；启用部署不是模型发送、计划执行或工具批准。外观与内容质量验收范围遵守本需求最新用户决定。

## 桌面端安全要求

- 不持久化平台 access token；
- 高风险操作必须展示审批卡片；
- 本地 sidecar 状态和日志必须脱敏；
- 公开或生产模式不绕过 `yijie-api` 权限和审批策略；
- 不在 fixtures 中保存真实商家数据。

本机日常客户端通过短信账号认证，服务端核定用户与个人租户，Native 按账号隔离工作空间并校验会话、能力和资源范围。旧 Demo 的凭据、调度与数据根已退出活动服务。历史阶段的本机部署批准只适用于对应制品及有效期。[账号切换与恢复边界](../yijie/docs/features/FEAT-179-account-first-daily-demo-migration/09-release-and-rollback.md)

日常签名调试窗口在原 `tauri://localhost` 来源加载账号前端。原生端只向本次启动在项目私有目录创建的 Unix 套接字请求前端资源，使用账号构建的 CSP。Vite 只收到工具链环境和公开的前端开关。本机回环 WebSocket 使用每次启动的路径与 Vite 令牌传递更新通知。打包及专用验收使用内嵌前端。[开发启动与更新范围](docs/development-client.md)

FEAT-125 S5A 的原生 OIDC、Keychain 生命周期、loopback 回调和固定权限投影传输边界见
[`docs/security/FEAT-125-S5A-security-matrix.md`](docs/security/FEAT-125-S5A-security-matrix.md)。

FEAT-125 G3-NP-LOCAL 的本地 CA 信任、`localhost` 限制、Keychain envelope 迁移和本地签名门禁见
[`docs/security/FEAT-125-G3-NP-LOCAL.md`](docs/security/FEAT-125-G3-NP-LOCAL.md)。


### FEAT-155 3C-3B3B 本地候选

B3B独立候选数据根不接触日常库；默认SQL15，候选22。草案发送必须持有本代显式submit/continue的限时原生许可，并在最后POST前重验当前UI/native授权、Host和生命周期；观察许可不能授予发送，重开pending行默认不可claim。 真实Provider与产品D4没有因本批装配而获得资格。

### FEAT-155 4B 对话创建

4A后的显式候选为SQL23，普通入口仍SQL15。会话用途查询只需原task.read及本地资源授权，不给普通聊天新增schedule.read依赖；renderer不能用路由声明已有会话用途。草案提交不确定按原request_id只读查证，确认仅沿原source/digest唯一保存paused。文本之外的附件、目录选择和权限模式不进入草案发送；普通聊天保护仍由native执行。该页面接线不授定时运行grant，不装配manual/automatic authority，也不迁移日常库。

Provider未给出phase时不伪造final_answer。草案识别仅接纳同一受限用途/binding及原生成功终态下唯一完整、严格schema合法的agentMessage；commentary、多个不一致答复、partial、失败或错误JSON不形成可保存候选。确认提交时再次验证原source/digest，不截取正文或自动修补模型输出。


### FEAT-155 4C-2 有限自动执行

显式隔离候选升至SQL24/Host6，普通入口仍SQL15/Host5。SQL24仅在原enable回执追加automatic_consent_version：旧NULL不回填，未知版本拒绝发送。新自动确认复用有限grant、当前UI/native运行授权，并在同事务比对所审阅的expected_next_at；查询及旧请求重放不补标、不续额、不复活计划。

当前候选按manual/automatic/rerun分别准入。手动保持当前进程一次/短期许可；自动由持久有限确认、每次fresh native权威及process/epoch连续性共同限定，不复用renderer TTL；重跑继续禁发。claim与最终POST均验证，最后一次已占额度不重复扣除。旧运行仅只读恢复，完整never可安全取消退款；尝试过的操作不重发，unknown占用只凭可信原生/正常停止证据释放。

native启动区分有效未来自动意图与仅待收尾记录，耗尽/过期/unknown仍可恢复。时间恢复独立有界，管理查询不启动Host；仍用唯一Coordinator。启动默认只允许已授权scheduled出站，不顺带恢复普通未发送消息、草案或删除操作；只有原显式前台授权路径解除这个额外限制。退出/睡眠先失效资格，正常停止失败保留owner与STOP_PENDING，无强杀。仅隔离候选验证，不迁移日常库，不新增唤醒、通知或常驻服务。


### FEAT-155 4C-3 单次授权与独立重跑

显式隔离候选SQL25仅增加按grant关联的单次用途证明（格式版本、manual/rerun、原run引用），次数/期限/占额仍在原grant。旧记录不回填，普通15/Host5及候选Host6保持。单次确认须当前native运行权限与UI/Host/epoch许可，最多1次、最长10分钟；不改计划自动授权、未来槽或自动额度。未知用途版本拒绝执行，旧历史不要求新证明。

manual/rerun使用明确绑定用途的当前进程许可，automatic继续以SQL24持久确认、当前计划指针及连续性核权；不得通过取消指针检查为所有grant放行。重跑只读preview不依赖旧grant，新的运行使用当前配置且绑定原run/快照及当前版本。claim和实际POST再次检查，最后一份已占额度仅完成本run。未知先按原请求查证，原grant/run回执不重建许可；正常重开仅恢复/清理，attempted不重发、unknown释放仍凭可信事实。


### FEAT-155 4D-1 执行时间

普通SQL15/Host5保持，显式隔离候选SQL26/Host6。新缓存仅保存经同一run与native绑定核对的原生时间；查询不获得发送资格，不改变终态、预约、额度或outbox。原native持久format1/2保持，旧记录不伪造时间。

采集由原Coordinator拥有，独立于投递观察，前后台共享单一查询通道；每次最多3次、1/5秒退避、每次3秒。恢复只选择最新50条，更早记录随管理分页/详情有界补读；没有无限追赶或全库历史扫描。写回重验当前native读权限、UI上下文（前台时）、生命周期epoch和全部身份。退出取消时间读取，不阻塞原预约释放。

SQL26兼容reader先行，仅TimingFoundation允许写时间缓存。回退保留26可读构建；不降低版本、不改旧迁移、不接触日常库。


### FEAT-155 剩余交互与应用内重要更新

用户明确排除防自动空闲睡眠和“睡眠后停止发送”的新增实现与专项验收，系统通知仍延期；既有公共生命周期不在本批重构。普通15/5、隔离候选26/6保持。应用内观察使用新的私有同源只读查询，从已有scope内run/needs_attention投影最多50条，既有read权限与异步结果核对适用，不启动Host、不写执行账本、不授执行资格。

全局观察器同一时刻一个请求，3秒查询、失败退避；只在当前授权scope内保留有界内存去重，撤权或切scope清理提示。首读仅提示未处理事项，旧结束结果保留于历史；新状态可通知并定位run详情，聊天跳转仍经原native关联校验。提示关闭不是审批、预约释放或状态确认。没有通知中心、新数据库版本或用户数据副本。

### FEAT-155 经授权的日常接入（2026-09-25）

本次Owner明确授权普通客户端接通日常库，替代以上阶段记录中的“尚未迁移日常库”现状。当时的 canonical local/demo_fast 沿原路径使用 SQL26/Store6；无新增schema或共享wire。启动selection只选兼容存储及固定Runtime，不授予计划执行、自动确认或草案工具权限。原单次/自动有限授权、前后台共享预约、未知不重投和正常退出保持；不顺带恢复未授权普通outbox。普通图片协商可共存，草案每轮仍验证真实native空工具/无继承回执。安全回退保留兼容reader、旧库与历史，不降级数据。

Owner已明确移除防自动空闲睡眠与“睡眠后停止发送”；本修复不重新启用上述需求，也不增加系统通知、云调度或常驻服务。

日常旧历史适配不删除未知运行：预约和发送前共用同源占用条件，仅排除明确failed且无native绑定的旧排队记录与已无lease的耗尽清理。专属聊天占位重建仅接受同一scope/计划下never_sent_cancel+退款、create/turn均never、create计数0且无Host/Runtime绑定的证据；在组合事务中重验，旧操作保持禁止重发。

### FEAT-164 isolated storage maintenance

The explicit canonical `--migrate-isolated-k3` mode is limited to the compiled FEAT-164 candidate identity and fixed isolated data root. It holds the existing App lock, verifies closed/compatible state and retains encrypted DB/WAL/SHM plus existing keys in private snapshots before using the existing migration authority. Pending/unknown work and occupied grants are refused, never cleared or refunded. It returns before auth, worker, sidecar or UI initialization, carries no model credentials, and grants no execution authority. Daily data and implicit startup are unchanged; failures retain evidence without automatic restore or manual WAL operations. See [the migration entrance](docs/feat164-isolated-model-migration.md).

The fixed `com.yijie.ai.feat164-qualification-v1` identity uses the same isolated suffix and global App lock for legacy/candidate qualification. Normal startup requires the existing exact loopback model endpoint and isolated local profile; maintenance accepts only the two compiled FEAT-164 identities. No arbitrary path, daily migration or real-call authorization is added. See [qualification profile](docs/feat164-qualification-profile.md).

FEAT-164 daily deployment is an explicit compiled/local profile, separate from the two isolated identities. Native validates `com.yijie.ai`, K31 model enablement and mutually exclusive daily/isolated storage before startup. The dedicated daily maintenance argument carries no provider or workflow credentials, uses the existing global instance lock and fixed daily suffix, retains backups, and returns before services/UI. Existing daily parent permissions are preserved; no arbitrary path, automatic migration, grant refund, unknown-operation clearing or WAL manipulation is introduced. A prepare-only build does not grant permission to open real daily data. See `docs/feat164-daily-deployment.md` and meta report50 for the approved implementation-only scope.

FEAT-164 D1 daily execution now requires an exact, owner-approved local deployment binding and a previously prepared artifact. Build output location no longer selects data Homes: Native retains its fixed identity; Host/Runtime retain the original reviewed daily Homes. Preparation never opens the binding or creates those Homes. Missing/changed/expired/stage-mismatched bindings fail before credentials or services; no automatic directory repair, data cloning or schema change is added. The binding is an audit record, not a cryptographic authorization or substitute for later backup, quiescence and no-dispatch preflight.

Daily workflow startup is existing-ready-only after the bundle receipt check. The exact reviewed Infra module is verified by SHA before evaluating its real source; only its read-state, container inspection/ownership and authenticated readiness chain is used. Its lifecycle/status recording, migration, credential rotation and editor registration functions are not called. No secrets or inner exceptions are printed. Non-daily entry behavior is unchanged. D1 authorization permits only implementation, synthetic offline checks and a separate prepare-only build; actual daily data and D2—D5 remain unapproved.

The subsequent FEAT-164 report61 D2 authorization permits a complete cold backup,
a separate inspection copy and existing-workflow read-only readiness checks. The
D2 scripts do not call product database open, migration, service startup or model
APIs. The normal daily instance lock and closed-handle checks protect copying;
original and sealed files are compared afterwards. SQLCipher/SQLite and bbolt
readers open only inspection copies. Missing observations remain unknown and
block admission; historical consumed grant counts and managed-file drift are
reported, never cleared or overwritten. D3—D5 remain separately unapproved.

The report63 pre-D3 fix replaces the blanket positive-quota rejection with exact
settled-history accounting, using one SQL authority in Rust and the D2 reader.
Only retained versioned terminal/refund proofs with matching scope/revision,
target lifecycle and quota totals qualify. Unknown, unproved, active or reserved
work remains blocking. This check is read-only and never refunds quota or grants
execution; the actual daily maintenance and App activation remain separate steps.


### FEAT-164 D4 archived display compatibility

The Owner-authorized D4 repair adds a read-only format-5 display decoder and a typed, bounded private history companion. Current Host/SSE, Native event v4 and format-4 writer stay unchanged; old bytes are never rewritten or downgraded. Only a matching whole saved view can supply file-change, command or app display details; these are escaped text with no executable actions. Submitted unreadable records remain history, never queued work. Actual decoder and generated schema checks precede admission. No new permission, command, external target, credential access or Runtime patch is introduced. See [the compatibility and rollback boundary](docs/feat164-native-archive-v5.md).


### FEAT-164 D5 durable local activation

Owner-authorized D5 adds a distinct schema2 activation policy bound to the exact local artifact receipt, D4 evidence and original Homes. It permits normal user-authorized K3.1 Pro use without daily expiry; it is not a model test allowance, plan grant, remote credential or security token. Existing Native scope, user intent, plan approval, old-model retirement and uncertain-operation protections remain mandatory. Schema1 D3/D4 expiry/zero-dispatch checks remain intact; schema2 cannot authorize migration or first-start qualification.

The canonical installer creates only a new owner-executable Desktop command entry, never overwriting an App or existing entry. It contains only fixed paths, approved environment values and record digests; no credentials. Every launch still verifies the complete source/artifact receipt, original Homes and authenticated workflow readiness. It does not start or migrate workflow, create data Homes, restore data, grant plan execution or call a model. An exact compatible paused entry is the Kimi rollback; normal exit precedes it. See [D5 interface and scope](docs/feat164-daily-activation.md).

### FEAT-173 内置视频接线

视频仍由 Host 访问固定 Seedance API，Renderer 只消费原 Artifact 引用。Native command、CSP、capability、SQL schema、视频 scheme、Range 和保存授权不变。唯一 sidecar 接线为精确 boolean 的开发回退选择 `YIJIE_FEAT173_VIDEO_MCP`；Host 继续检查完整本地媒体 profile 与当前专家/root authority。provider/video 交付失败不再建议重建生成任务；本地 ready 可播放保存，Host ACK 确认另行保持既有语义。
