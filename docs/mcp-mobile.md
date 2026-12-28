# 手机端 MCP

让电脑上的 AI 助手读取手机上 AnixOps Net 的运行状态，在用户允许并于手机上逐次确认后执行少量操作。
2026-12-27 用户要求手机端也支持 MCP（取代 [mcp-desktop.md](mcp-desktop.md) 原 1.1「手机端不做」），接入方式由用户选定为扫码配对的加密连接。

状态：加密通道（`crates/client-mcp/src/link.rs`）、手机端逻辑（`crates/client-core/src/client/phone.rs`）、电脑端的 `anixops-mcp`
命令和 Android 界面（设置 › 高级 › 外部工具访问：扫码配对、开关、分项授权、确认框、访问记录）已实现；Android 的真机行为尚未验收
（[manual-intervention.md](manual-intervention.md)）。iOS 有 Rust 层（`crates/phone-link-ffi`，C 接口）、XCFramework 打包、
Swift 侧逻辑和界面（`NetworkCorePhoneLink` 与 App，§8）；界面尚未经编译和设备验证。没有实现
`Platform::confirm_computer_action` 的平台，电脑请求的操作一律拒绝。

## 1. 结构

```mermaid
flowchart LR
    HOST["AI 宿主程序"] -- "stdio" --> MCP["电脑上的 anixops-mcp"]
    MCP -- "TLS 1.3，双向固定证书<br/>局域网" --> PHONE["手机上的 AnixOps Net<br/>闸门 · 确认 · 记录"]
```

- MCP 协议、工具定义和结果整形仍在电脑上的 `anixops-mcp`；手机只回答 `client_mcp::agent` 的请求，和桌面后台进程用同一套闸门。
- 手机不需要实现 MCP，也不提供 HTTP。

## 2. 配对

1. 在电脑上运行配对命令。电脑监听一个临时端口，显示二维码，内容为配对码：
   `anxpair1:<电脑证书指纹>:<一次性密钥>:<地址:端口,…>`。
2. 手机在应用内扫码，按指纹核对电脑证书后连接，出示一次性密钥、自己的名称和之后监听的端口。
3. 电脑记下手机证书指纹和地址，手机记下电脑证书指纹和名称。

一次性密钥只用一次，同一地址出示错误密钥 5 次后不再理会该地址，每个地址同时最多 4 个握手中的连接；配对码里只能是本地网络地址，最多 8 个。
二维码由电脑显示、手机扫描，因为电脑未必有摄像头。两端都先确认再保存：

- 电脑：`anixops-mcp pair` 显示二维码与配对码，等待 5 分钟；手机应答后显示手机名称和它的来源地址，输入 `y` 才保存。
- 手机：扫码后 `phone_mcp_pair` 连接电脑并返回电脑名称，界面请用户确认后调用 `phone_mcp_confirm_pair` 才保存（5 分钟内有效，
  取消用 `phone_mcp_cancel_pair`）；确认之前不信任该电脑的证书。
- 任一端没有确认时，另一端可能已经保存了记录，需在那一端手动删除。
- 电脑端保存时锁住 `phones.lock` 并重读记录，只合并或删除这一条，另一次运行保存的内容保留；等待期间本机身份变了则报错，不保存。
- 名称由对方自报：两端显示前去掉控制字符、双向控制符和零宽字符。电脑保存手机名称时只保留字母、数字（含中文）、空格和 `-_.`，
  其余换成 `_`，因为名称会进入供复制的 shell 命令。同名的手机或电脑加编号区分。

### 电脑上的命令

```
anixops-mcp pair [--address IP]... [--name NAME]   配对一台手机
anixops-mcp phones                                 列出已配对的手机
anixops-mcp remove NAME                            删除一台手机
anixops-mcp --phone NAME                           供 AI 宿主程序启动，读取并操作该手机
```

本机地址取到若干私有网段、100.64/10 与默认路由的出口 IPv4 地址（只查路由，不发送数据）；取不到或取得不对时用 `--address` 指定。
身份与手机记录存当前用户配置目录的 `anixops-mcp/phones.json`（Linux `$XDG_CONFIG_HOME` 或 `~/.config`，macOS
`~/Library/Application Support`，Windows `%LOCALAPPDATA%`，不随漫游配置同步）。

Windows 防火墙可能拦截手机连入 `anixops-mcp pair` 的临时端口（首次运行时系统通常会询问是否允许）；手机连不上时在防火墙里放行本程序。

### 手机端窗口命令

只在有系统 VPN 的平台（手机）提供，桌面上拒绝：`phone_mcp_status`（开关、已配对电脑、监听端口、访问设置、待确认的电脑、监听错误）、
`phone_mcp_set_enabled`、`phone_mcp_pair`（`code`、`name`、可选 `addresses`）、`phone_mcp_confirm_pair`、`phone_mcp_cancel_pair`、
`phone_mcp_remove`。访问设置与访问记录沿用 `agent_access`、`set_agent_access`、`agent_access_log`。

## 3. 连接与安全边界

- 只用 TLS 1.3；双方各有一张自签名证书，只接受配对时记下的那一张，不依赖证书机构和主机名。
- 监听方只接受回环、私有网段、100.64/10、链路本地和 IPv6 ULA 来源。这只是缩小尝试范围（运营商共享地址和带地址转换的端口映射也会显示为本地），
  真正的边界是固定证书。
- 手机只在用户打开开关、至少配对了一台电脑且客户端已连接时监听；关开关立即关闭端口与连接，断开连接后约 1 秒内关闭
  （期间的请求一律回答未连接；电脑要求执行的操作结束后再多留一个检查周期，让应答送达），客户端退出后不再监听；在手机上删除某台电脑后
  关闭它的连接，之后的请求一律拒绝；关开关和删除电脑即使写盘失败也立即生效，命令返回错误（下次启动仍可能读到旧记录）；已认证的连接最多 4 个，
  握手中的连接另行限量，握手有 10 秒总时限。
- 确认框写明是哪台电脑和什么操作；15 分钟授权与访问记录按电脑区分（记录带电脑的名称和证书指纹 `computer_id`）；确认之后、执行之前再核对一次读取与执行开关、配对和连接，
  全部通过才给予授权并记为已允许，否则记为拒绝。确认框须在 60 秒内给出结果（超时为未回答），多台电脑同时请求时由界面排队。
- Android 的确认框（`ComputerConfirmations`、`ComputerConfirmDialog`）：只有应用界面在前台时才询问；不在前台时直接拒绝，
  并告知电脑需要在手机上打开应用（系统不允许后台应用弹窗，用通知放行则锁屏上一触即可授权）。多个请求按先后逐个显示，最多 8 个，
  每个请求从到达起计 59 秒（客户端的限时为 60 秒），超时记为未回答。「允许」出现 1 秒后才可点，被其他应用的悬浮窗遮挡时不接受点击，
  返回键为拒绝，点框外无效。
- 确认框弹出后电脑断开连接，之后点「允许」时只要开关和配对仍在，操作可能仍会执行。
- 通道内只接受 AI 工具的请求（`agent.access`、`agent.status`、`agent.nodes`、`agent.logs`、`agent.engine`、`agent.act`、
  `agent.refused`），没有读取配置原文、密码、订阅链接或私钥的请求。
- 私钥：电脑上只有当前用户可读（Unix 为 0600；Windows 依靠用户目录的访问控制）；手机上存客户端数据目录的 `phone-mcp.json`
  （应用私有目录、0600，原子写入），未再用系统钥匙库加密。

## 4. 权限（与桌面端一致）

默认全部关闭。「读取状态」「执行操作」分项打开，请求内容默认仅摘要且始终脱敏；每个操作在手机上确认，可选 15 分钟内允许同类操作；
保留最近 200 条访问记录。不提供导入订阅、编辑节点与规则、读取配置原文。

## 5. 平台限制

- 手机只在客户端连接（VPN 开启）期间提供服务。
- **iOS 在 App 进程里监听，且只在 App 处于前台时**，不放在隧道扩展内（已决定）。原因：Apple 的技术说明 TN3120 不建议在
  Packet Tunnel Provider 里开监听端口。离开前台即停止监听，回到前台按开关和连接状态重新监听。
- 写操作的确认需要应用能显示界面；无法显示时操作按拒绝处理。
- 配对记录的是当时的地址；手机换了局域网地址后需要重新配对。
- 监听端口在首次配对时选定并保存；该端口之后被占用时手机无法监听（状态里给出原因）。
- **Android 只支持同一局域网。** VPN 把本应用排除在外（`AnxVpnService` 的 `addDisallowedApplication`），监听与配对连接直接走系统网络；
  按代码推断局域网可达，尚待真机核对，包括系统开启「未启用 VPN 时阻止连接」的情形。
- **经 AnixOps 组网不能访问 Android 手机，也不能经组网配对。** 手机上的组网是引擎内用户态协议栈的出站，发给手机组网地址的连接
  到达该协议栈而不是应用的监听端口（协议栈不接受入站）；手机作为组网接入节点也不监听；应用本身排除在 VPN 之外，也拨不到电脑的组网地址。

## 6. 计划

1. 加密通道与测试（本文件）。
2. Android：`anixops-mcp` 的配对与连接命令、手机端共享逻辑、扫码配对、开关与分项授权、确认、访问记录的界面（已实现，待真机验收）。
3. iOS：Rust 层与 C 接口（§7）、XCFramework 打包与 Swift 侧逻辑（§8）与界面已实现，未在设备上验证。功能对照表的 iOS 入口为 `fail` 且是
   必需项，走查通过前阻断发布 iOS 的版本。页面与确认框的无障碍审计已写好（§8），尚未运行过。
4. 功能对照表：`X-no-mcp-mobile` 已删去，手机端入口已登记。

## 7. iOS 的 C 接口（`crates/phone-link-ffi`）

接口与 JSON 形状见头文件 `include/anixops_phone.h`。App 用拉取方式工作（`next_request`，再 `reply`），Rust 的线程从不调用 Swift；
连接线程在闸门里排队等回复。

- **库里做掉的**（Swift 无法漏掉）：只接受配对名单内的电脑；`agent.engine` 先过 `client_mcp::policy`（强制脱敏与试运行、内容级别），
  回复时按当时的内容级别再过一遍，并剔除连接明细；回复按 `client-mcp` 的类型重写，多出的字段丢弃；形状不对的回复不转发。
  内容级别设在句柄上，默认仅摘要。
- **App 负责**：保存身份（钥匙串）、配对名单和端口；读取与执行两个开关；客户端未连接时回复 `not_connected`；操作的确认、15 分钟授权、
  访问记录（库自己拒绝的请求以带 `refused` 的条目交给 App 记录）；确认后、执行前调用 `begin_action`，返回假则不得执行。
- **时限**：读取类请求 25 秒；操作须在到达后 60 秒内 `begin_action`（确认的最后结果另给 2 秒送达），开始执行后最晚在到达后 140 秒回复。
  都短于电脑端的等待（30 秒与 150 秒）。
- **停止**：`stop` 释放全部等待者并关闭端口与连接；刚回复过操作（0.5 秒内）时先等应答送出。因为断开连接而停止监听时，先回复再停止。
- **首次配对**：先以端口 0 启动（名单为空）取得端口，再带该端口配对；用户确认电脑名称后把它加入名单。端口之后沿用。


## 8. iOS 应用侧（`apps/ios/Sources/NetworkCorePhoneLink`）

- 打包：`.github/scripts/build-phone-link-xcframework.sh` 生成 `AnixOpsPhoneLink.xcframework`，打包时核对导出符号与头文件一致；
  只有 iOS App 链接，扩展、Widget 和 Mac App 不含它（`check-extension-isolation.sh` 检查）。
- `PhoneLinkController` 负责开关、配对、监听的起停、闸门、15 分钟授权和访问记录，权限规则与 §4 和 Android 相同。身份存应用自己的
  钥匙串访问组（`ThisDeviceOnly`，不同步、不随备份迁到别的设备）；开关、电脑名单与端口存应用的偏好设置。
- 离开前台（`.background`）立即停止监听，即使有操作正在执行，电脑可能收到「已停止」；`.inactive` 时保留监听但不弹确认框、不配对。
  电脑要求断开连接时先送出应答再停止监听。
- 确认由界面实现：显示 `PhoneLinkConfirmations.current`，视图出现和消失时调用 `attach`、`detach`，用户选择后调用 `answer`。
  没有能显示确认框的视图或应用不在活动状态时，操作直接拒绝。停止监听或删除电脑时待答的问题记为未回答。
- 首次配对时系统会询问本地网络权限，第一次连接可能失败：应用回到活动状态后自动再试一次。
- 界面在 设置 › 高级 › 外部工具访问（`PhoneLinkAccessView.swift`），页面写明仅在应用处于前台且已连接时接受请求。确认框
  （`PhoneLinkConfirmationView.swift`）在应用窗口之上的独立窗口里显示，打开的 sheet、全屏页和提示框不能遮挡它；“允许”出现
  1 秒后可点，框外点按无效，VoiceOver 退出手势和键盘 Esc 视为拒绝。「允许」不响应回车键，
  避免误触（与 Mac 端一致，按不可撤销操作对待）。
- 演示与截图模式用另一份偏好设置和不打开任何端口的假库（`PhoneLinkDemo.swift`），不接入应用状态、不打开相机，因此不监听、不弹系统权限框。
  仅调试构建的启动参数 `-AnixOpsDemoPhoneLink paired|pairing|confirm|log` 摆出已配对、待确认配对、电脑请求确认和访问记录四种状态，供 UI 测试和截图用。
- 访问记录按日期分组，分组头写日期和条数、固定在顶部并可折叠；折叠时写未允许的条数。
- 无障碍审计（`UITests/NetworkCoreApp/PhoneLinkAuditTests.swift`，iOS UI 测试的 `phone-link-audit` 分组，只在夜间运行和发版验证里跑）
  覆盖页面（关闭、已配对，各看首屏和页尾）、访问记录（有记录、无记录）、清除记录 / 配对 / 移除三个提示框和确认框。尚未运行过。
- 回答的 JSON 与 `client_mcp::backend` 的类型一致，样例 `crates/client-mcp/tests/fixtures/phone_answers.json` 两端测试共用。
  执行操作与 Mac 端共用 `TunnelController+AgentActions.swift`。
