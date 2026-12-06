# 本机日常账号客户端

从桌面或个人「应用程序」打开「易界 AI.app」。图标会等待 Docker Desktop 就绪，再启动本机签名的账号客户端。终端里可以在 `yijie-desktop` 目录运行 `pnpm client:dev`。首次使用通过手机短信验证进入个人工作空间，之后按账号身份读取权限、聊天、定时任务与积分。[手机号登录与本机服务](personal-login-local.md)

## 日常入口

| 入口 | 行为 |
| --- | --- |
| 桌面和 `~/Applications` 中的「易界 AI.app」 | 已有账号窗口时将它切到前台，完整退出后再打开才会构建并启动客户端。 |
| `pnpm client:dev`、`pnpm tauri:dev` | 启动同一账号客户端。终端入口要求 Docker 已运行，已有实例占用账号环境时会提示先正常退出。 |
| `pnpm tauri:demo-fast`、`pnpm tauri:login-local`、`pnpm client:account-candidate` | 兼容命令也进入同一账号版。新安装和已迁移安装使用相同的默认入口。 |

在本机复验“首次确认完全访问后发送”时，先正常退出账号客户端，再运行 `python3 -B scripts/login-local.py --first-full-access-acceptance`。每次启动会创建一个空的本机资料目录，使用真实账号登录并按正常模型计费。授权和聊天记录保存在该轮目录中。正常退出后，从日常图标启动即可回到原资料目录。

两个图标指向项目生成的小型启动器，启动提示由本次账号启动流程显示。改动 Swift 启动器本身或移动项目目录后，使用 `pnpm client:install-entry` 更新图标入口。[图标安装脚本](../scripts/install-development-entry.py) · [命令与启动路由](../scripts/development-client.py)

客户端的正式名称是「易界 AI」。安装器会在桌面和个人「应用程序」中建立 `易界 AI.app`，并迁移能通过项目构建记录核对的旧快捷方式。直接使用旧文件路径的脚本需改用新路径，这项本地启动接口变更为 `contract-impact = breaking`。账号客户端沿用原有的应用标识、签名身份和钥匙串访问组。

### 从浏览器返回

连接器授权结果页的“返回易界 AI”打开 `yijie://connectors/return`。账号登录页使用 `yijie-account://login/return`。旧日常开发包也声明了 `yijie`，因此即使登录链接正确，连接器链接也可能指向旧包。启动时会分别核对 macOS 为这两条链接选中的应用。如果旧开发包占用了链接，只注销本项目已退出的对应构建在 Launch Services 中的登记。浏览器确认打开后，账号客户端恢复主窗口和键盘焦点。连接器页面从原操作回执读取进度。

日常账号客户端正常退出后，启动脚本为这两条链接登记本项目的启动器。从仍然打开的浏览器结果页点击返回，会经日常启动流程打开账号窗口。返回链接只携带固定路径。此项本地启动行为修复归为 `contract-impact = semantic`。[返回链接登记](../scripts/register-account-return.swift) · [启动器](../scripts/development-entry.swift)

在 macOS 上，`swift scripts/tests/account-browser-return.swift --running` 会从默认浏览器切回现有主窗口，并核对进程和键盘焦点。客户端已正常退出时，`--closed` 验证从同一链接启动账号窗口。[窗口回归检查](../scripts/tests/account-browser-return.swift)

## 运行中的账号窗口怎样更新

| 保存的改动 | 何时可以看到 |
| --- | --- |
| Vue 模板、CSS、Vue 样式 | Vite 自动更新当前窗口。模板和样式可以原位更新。 |
| Vue 脚本、前端 TypeScript 模块 | Vite 或 Vue 能接收的模块立即更新。Vue 脚本可能重建相应组件，组件自己的临时状态可能重置。 |
| 需要刷新整页的前端改动、账号登录控制器 | 空闲登录页可自动刷新。正在等待验证码、打开工作空间、交接资料或使用个人工作空间时保留当前页面，正常退出重开后加载这类改动。 |
| Rust/Tauri、Agent Host、媒体适配器、账号 API、短信适配器、依赖和启动配置 | 结束当前操作后用 ⌘Q 正常退出，再从同一入口打开。启动器按本机工作区构建，Host 与媒体适配器按校验值配对安装。 |
| Codex Runtime、预装专家资源、工作流编辑器 | 按各组件的构建流程更新登记的制品与清单，再正常重开账号版。 |

日常启动读取本机工作区，已保存且参与构建的未提交修改也会生效。远端提交需要先同步到本机。重复点击图标只会切回现有窗口。设置里的「检测更新」比较本地 Main 发行清单，与开发时的热更新分别运行。[图标重开](../scripts/development-entry.swift) · [版本检查](../src/api/desktop-updates.ts)

### 开发服务与静态制品

“我的店铺”及两组工作流卡片使用内置示例。新建工作流进入临时画布，离开即释放。账号窗口仅从账号 API 加载 `/editor/` 下的前端静态文件。准备静态制品可在 `yijie-coze` 按既有 prepare/install 流程安装构建依赖，运行 `node scripts/yijie/workflow-editor.mjs build-showcase` 和 `check-showcase`。在 Desktop 运行 `python3 -B scripts/workflow_showcase.py ../yijie-coze/bin/workflow-showcase-editor/dist` 暂存对应版本。账号启动器会复用已暂存的制品，首次可从同一构建目录暂存。部署服务器只需要分发后的静态目录和 manifest 摘要。

本机开发启动接口的变更为 `contract-impact = semantic`。日常账号启动器为本次运行开启 Vite。签名窗口继续在 `tauri://localhost` 下加载界面，沿用账号存储与原生 IPC。前端模块经本次启动专用的 Unix 套接字提供。只有热更新通知使用本机 `127.0.0.1:1421`。正常退出后启动器关闭服务并释放端口。端口已被占用时，启动日志会给出错误。[账号启动器](../scripts/login-local.py) · [前端开发服务](../scripts/account-dev-ui.mjs)

`pnpm tauri:login-local --build-only`、登录验收、带短信次数限制的验证和迁移演练继续使用打包的静态前端。真实账号登录、原生 IPC 及个人数据在签名窗口中验证。[账号环境](personal-login-local.md)

## 原 Demo 数据

本机旧 Demo 身份已退役。旧聊天、定时计划及运行记录封存在原来源中。获准迁移的资产与积分归指定承接账号，其他用户进入各自的空间。旧打包命令 `pnpm tauri:demo-fast:app` 和 `pnpm tauri:demo-fast:stable` 在本机提示使用账号入口后结束。[切换与封存记录](../../yijie/docs/features/FEAT-179-account-first-daily-demo-migration/08-verification-report.md) · [原开发入口的历史验收](verification/2026-10-31-fixed-development-client.md)

## 聊天与资源的兼容行为

问题卡支持多题、选项/自由输入、逐题跳过，X 关闭并跳过整组。停止任务使用原有停止入口。
敏感输入默认遮罩、可显隐；提交/切换会话清除本地敏感草稿，不进入持久聊天草稿。
答案仍提供给模型并由原生会话保存；平台凭据配置保持原连接器入口。
可选超时由 Host 协调，交互后暂停；结果未知时只读原回执，不自动重发。

显式重绑的草稿保护继续有效：前端以有效tenant/revision/能力集合和原生generation/request/turn/item/题目定义确认同一问题；短期重新确认期间隐藏输入并关闭明文显示，确认后恢复原卡片内存草稿。权限或原请求变化、投影失效、页面离开、提交或终态均清理；重新确认60秒仍未完成也清理，不自动发送。审批和持久化语义不变，不将旧版本的真实模型证据作为新续期入口的验收结果。 [聊天授权续期与页面连续性](chat-authority-renewal.md)

未选择专家时可直接请求生图；选定专家后仅使用该专家能力。专家、授权或工具不可用，输入不支持，以及执行失败或结果未知，都不自动切换易界内置生图；保留专家选择并展示原状态。用户可自行更改/移除专家后发起新请求。

当前非公开本机部署由运营方在受管 macOS Keychain 预置 Seedream 凭据。Host 仅非交互读取，缺凭据或读取需要授权时返回内置服务不可用，不向用户索取供应商 Key。没有新增凭据数据库或公网代理服务；公开分发另行设计。媒体调用不依赖文档功能开关，图片沿现有 Artifact 提交、预览、保存流程交付。

FEAT-174 的兼容修复引入 Native schema 46。仅在已验证Host未派发证明后，用户向尚无Host绑定的同一本地会话显式发送新操作时升级。原失败消息/回执保持；新意图映射为首次Host创建并再次核对创建权限。旧reader拒绝46；当前reader保留46且不降级。新表沿现有父记录正常删除级联清理，不单独重写原消息或重放任务。
