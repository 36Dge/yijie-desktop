# 本地手机号登录客户端

## 日常账号入口

桌面「易界 AI.app」和 `pnpm client:dev` 使用本机账号环境、应用标识和钥匙串访问组。`pnpm tauri:login-local` 与 `pnpm client:account-candidate` 也可启动同一客户端。[启动与更新](development-client.md)

短信登录统一开放给中国大陆 +86 手机号，无需预先登记。新号码首次验证后开通个人空间并获一次 30.00 积分。已有号码（含早期测试账号）验证后回到原账号和空间。运营人员通过 `--prepare` 准备服务，通过 `--configure` 设置短信签名、模板和凭据。升级可直接读取原有配置，下次保存时自动去掉旧名单。

启动后先显示易界水獭和「登录」按钮。点击后，系统浏览器打开手机验证码登录页。App 等待期间可以复制本次登录链接到本机浏览器、重新发起登录或取消。重新发起会结束上一次等待。

在浏览器输入 +86 手机号，点击「获取验证码」。短信服务商受理后，「重新获取」开始 60 秒倒计时。等待期间即可输入六位验证码、勾选协议并登录。验证码核验、发送额度和频控由账号服务及短信服务商处理。「用户服务协议」和「隐私政策」保留悬停效果，点击勾选框或「我已阅读并同意」可切换勾选状态。

客户端完成会话保存后，浏览器显示「登录成功」。点击「打开易界 AI」并确认浏览器的打开请求，macOS 会恢复易界 AI 的主窗口。账号版随签名构建登记专属链接 `yijie-account://login/return`，只用它激活主窗口。验证码和登录凭据均通过原有登录流程处理。

同一表单、同一号码在 60 秒内重复提交发送请求会返回剩余等待时间，此项私有表单交互为 `contract-impact = breaking`。等待时间保存在当前身份验证会话中，已打开的旧表单下次提交时使用服务端的剩余时间。表单主题与处理程序在同一身份服务镜像中更新或回退。应用返回链接是账号版与 macOS 之间的增量接口。

本次私有短信表单的 `contract-impact = breaking`。勾选协议是新版验码提交的必填项。更新时，仍有效的旧表单提交会返回新版表单，可在当前验证码有效期内勾选并重新提交。登录页和表单处理程序随同一个身份服务镜像更新或回退。桌面端的链接就绪通知是 `personal_login` 的可选参数，复制操作仅接收当前尝试编号，由原生端写入本机剪贴板。

`--qualify` 使用真实登录页。进入「新建任务」后，原生端在受保护的本机目录记录本次空间与账本水位，然后正常退出。这条验证路径无需发起模型任务。

设置菜单中的默认用户名取自本次短信认证，例如 `用户(157****2186)`。身份服务在核验成功后生成脱敏昵称，通过仅面向桌面端的 ID token `nickname` 声明提供。原生端验签并检查格式后，向请求昵称的页面返回显示名。旧会话缺少昵称时显示「用户」，再次验证手机号后补齐。此项私有接口增量的 `contract-impact = additive`，原有登录调用仍可省略昵称选项。

## 账号环境维护

账号客户端的应用标识为 `ai.yijie.feat178.desktop`，账号服务使用专属数据库。

| 命令 | 用途 |
| --- | --- |
| `pnpm tauri:login-local --prepare` | 准备专属数据卷和本地 TLS，构建 API、短信适配器，启动专属 PostgreSQL 和 Keycloak。 |
| `pnpm tauri:login-local --build-only` | 构建桌面 App 和账号 Host，供本地核对。正常启动时再选择或生成签名 App。 |
| `pnpm tauri:login-local --trust` | 在当前用户的登录钥匙串中为本项目配置 localhost 的 HTTPS 信任。Chrome 使用同一安装签发、仅含 `DNS:localhost` 的服务器证书。 |
| `pnpm tauri:login-local --configure` | 在本机弹窗录入或轮换阿里云 AccessKey、短信签名和匹配模板。方案名称可留空。 |
| `pnpm tauri:login-local --sms-status` | 以新进程静默读取短信专属条目，只报告就绪状态。退出码 0 表示已配置，4 表示首次待配置。 |
| `pnpm tauri:login-local --authorize-sms` | 当钥匙串已解锁但系统要求为当前构建授权时，打开系统授权流程，再以新进程验证静默读取。 |
| `pnpm tauri:login-local --diagnose-sms` | 核对模板类型、登录注册模板和默认方案，并用阿里云 STS 验证已保存的 AccessKey。此检查不发短信。发码权限和签名模板组合由短信服务另行校验。 |
| `pnpm tauri:login-local --qualify` | 打开签名客户端进行真实登录验收，进入个人空间后记录登录回执并正常退出。 |
| `pnpm tauri:login-local --status`、`--stop` | 查看或优雅停止该专用 Compose 项目，保留账号数据卷。 |

短信配置工具沿用易界生图的登录钥匙串机制，条目为 `ai.yijie.feat178.sms-operator / configuration-v1`。首次配置和轮换时显示掩码输入框。保存后新进程会立即核对静默读取，下次启动直接复用。只有登录页点击“获取验证码”才会发起阿里云发送请求。日常发码进程禁止弹出钥匙串授权窗口。工具更新后若系统要求重新授权，可使用上表的授权命令。[生图凭据实现](../../yijie-agent-host/internal/imagegen/credential_darwin.m)

配置登录短信时，从当前账号的「号码认证服务 → 短信认证参数配置 → 赠送签名配置」复制审核通过的完整签名名称，搭配赠送的登录/注册模板 `100001`。该模板使用 `code` 和 `min` 两个变量。修改签名时，重新打开配置窗，密钥可留空沿用，原发送配额继续累计。运营端可将控制台的赠送签名数组以 JSON 传入本机短信工具的 `check-signs` 子命令，比对结果仅显示是否匹配。[阿里云发码接口](https://help.aliyun.com/zh/pnvs/developer-reference/api-dypnsapi-2017-05-25-sendsmsverifycode)

账号客户端继续使用 Data Protection Keychain 保存登录令牌、每个账号的聊天数据库密钥及回执密钥。运行它需要本机具有私钥的 Apple Development 签名身份，以及覆盖 `ai.yijie.feat178.desktop` 及其钥匙串访问组的 Mac App Development 描述文件。描述文件在非标准目录时可用 `FEAT178_DESKTOP_PROFILE` 指定其本机路径。短信配置工具可以单独运行。[Apple 开发描述文件说明](https://developer.apple.com/help/account/provisioning-profiles/create-a-development-provisioning-profile/)

账号客户端使用系统浏览器完成短信验证，返回 Native 后开通空间并读取权限。未完成签名、短信和 Host 验证的构建不能作为 A/B 产品验收。完整能力和已执行证据见[实施记录](../../yijie/docs/features/FEAT-178-local-sms-login-personal-workspace/12-implementation.md)。
