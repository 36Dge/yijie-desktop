# 本地手机号登录客户端

FEAT-178 使用独立客户端标识 `ai.yijie.feat178.desktop` 和专属数据库。原有 `pnpm tauri:dev`、`pnpm tauri:demo-fast` 保持既有免登录行为。当前代码为最小真实联通候选。

| 命令 | 用途 |
| --- | --- |
| `pnpm tauri:login-local --prepare` | 准备专属数据卷和本地 TLS，构建 API、短信适配器，启动专属 PostgreSQL 和 Keycloak。 |
| `pnpm tauri:login-local --build-only` | 构建独立的未签名候选 App 和 Host，供编译及制品核对。 |
| `pnpm tauri:login-local --trust` | 在当前用户的登录钥匙串中为本项目配置 localhost 的 HTTPS 信任。Chrome 使用同一安装签发、仅含 `DNS:localhost` 的服务器证书。 |
| `pnpm tauri:login-local --configure` | 在本机弹窗录入或轮换阿里云 AccessKey、阿里云短信签名及匹配模板、A/B 两个授权号码和短信条数上限。方案名称可留空。 |
| `pnpm tauri:login-local --sms-status` | 以新进程静默读取短信专属条目，只报告就绪状态。退出码 0 表示已配置，4 表示首次待配置。 |
| `pnpm tauri:login-local --authorize-sms` | 当钥匙串已解锁但系统要求为当前构建授权时，打开系统授权流程，再以新进程验证静默读取。 |
| `pnpm tauri:login-local --qualify` | 启动真实短信登录候选。进入“新建任务”后以“验证 Host 绑定”执行一次不调用模型的受理/领取，然后正常退出。 |
| `pnpm tauri:login-local --status`、`--stop` | 查看或优雅停止该专用 Compose 项目，保留账号数据卷。 |

短信配置工具沿用易界生图的登录钥匙串机制，条目为 `ai.yijie.feat178.sms-operator / configuration-v1`。首次配置和轮换时显示掩码输入框。保存后新进程会立即核对静默读取，下次启动直接复用。只有登录页点击“获取验证码”才会发起阿里云发送请求。日常发码进程禁止弹出钥匙串授权窗口。工具更新后若系统要求重新授权，可使用上表的授权命令。[生图凭据实现](../../yijie-agent-host/internal/imagegen/credential_darwin.m)

账号客户端继续使用 Data Protection Keychain 保存登录令牌、每个账号的聊天数据库密钥及回执密钥。运行它需要本机具有私钥的 Apple Development 签名身份，以及覆盖 `ai.yijie.feat178.desktop` 及其钥匙串访问组的 Mac App Development 描述文件。描述文件在非标准目录时可用 `FEAT178_DESKTOP_PROFILE` 指定其本机路径。短信配置工具可以单独运行。[Apple 开发描述文件说明](https://developer.apple.com/help/account/provisioning-profiles/create-a-development-provisioning-profile/)

账号客户端使用系统浏览器完成短信验证，返回 Native 后开通空间并读取权限。未完成签名、短信和 Host 验证的构建不能作为 A/B 产品验收。完整能力和已执行证据见[实施记录](../../yijie/docs/features/FEAT-178-local-sms-login-personal-workspace/12-implementation.md)。
