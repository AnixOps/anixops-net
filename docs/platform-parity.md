# 全平台功能对照

本表保留切换前的功能核对记录，Windows 和 Linux 两列大多描述当时的 Tauri 版本；2026-12-27 按原生客户端代码更正了其中标 ❌ 的格子（其余格子未重新核对）。当前桌面发布使用 WinUI 3 和 GTK 4／libadwaita，
原生实现和接入进度见 [桌面架构](architecture/desktop-native.md)。iOS 和 macOS 使用 SwiftUI，Android 使用 Jetpack Compose。

图例：✅ 已有 · ◐ 部分（见备注） · ❌ 缺，计划补齐 · ⛔ 系统限制或产品决定不做（见“系统限制”） · — 不适用

**五个平台（iOS、macOS、Windows、Linux、Android）是否补齐 1.0.4 的功能，以机器可读的 [`parity/features.json`](parity/features.json) 和发布闸门为准**，
见 [功能对等闸门](release-gate-parity.md)：清单为每个功能在每个平台登记入口（控件的定位名）或已记录的例外，原因见下文
[平台例外](#平台例外)，`pass` 只来自 CI 的检查报告。本表是切换前的历史记录，除上述更正外不再逐项维护，与清单不一致时以清单为准。

核对基准：2026-11-15，main `2731671`，内核 `e5e158a`；进行中的 PR 单独标出。

## 调试（网络调试客户端计划）

| 功能 | iOS | macOS | Windows | Linux | Android | 备注 |
|---|---|---|---|---|---|---|
| 代理 / 调试双模式、首次启动选择 | ✅ | ✅ | ✅ | ✅ | ✅ | #119、#122 |
| 调试模式直连出口 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 开始 / 停止 / 清空抓包 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 连接抓包内容（文本 / 十六进制） | ✅ | ✅ | ◐ | ✅ | ✅ | 同上 |
| 导出 pcapng / HAR | ✅ | ✅ | ◐ | ✅ | ✅ | 同上 |
| HTTP 请求列表、快捷筛选、表达式搜索 | ✅ | ✅ | ◐ | ✅ | ✅ | Apple #126 |
| 单条请求导出 cURL / 代码 / Postman / Insomnia，默认脱敏 | ✅ | ✅ | ◐ | ✅ | ✅ | Apple #137（A1） |
| 抓包会话加密保存、7 天清理、载入回看 | ✅ | ✅ | ✅ | ✅ | ✅ | Tauri 见 `debug-mode.md`；Apple #137（A1） |
| 断开或重连时自动保存抓包、重连后恢复抓包 | ✅ | ✅ | ✅ | ✅ | ✅ | 内核没有解密策略热替换，改解密域名、映射、插件会重启引擎；Tauri / Android 见 `debug-mode.md`“抓包跟引擎同生命周期” |
| 单条重放、编辑后重放 | ✅ | ✅ | ◐ | ✅ | ✅ | Android 经内核重放代理（#128） |
| Map Local / Map Remote | ✅ | ✅ | ✅ | ✅ | ✅ | 桌面和 Android 需开启 HTTPS 解密；Apple 端不受插件总开关影响，首次新增要解密的主机时先确认条款（docs/debug-mode.md） |
| HTTP/2 MITM | ✅ | ✅ | ✅ | ✅ | ✅ | 内核 #233，各平台共用 |
| HTTPS 解密开关 + 首次开启确认条款 | ✅ | ✅ | ✅ | ✅ | ✅ | #117；Apple 端解密域名、“解密此域名”和映射也先确认（docs/debug-mode.md） |
| 根证书由用户手动信任、关闭解密保留证书 | ✅ | ✅ | ✅ | ✅ | ✅ | 桌面 #123；Android 本来就在系统设置里手动安装 |
| 手机连电脑抓包（局域网共享 + 证书页） | — | ✅ | ✅ | ✅ | — | 手机本身不需要；默认要求随机生成的代理用户名和密码（存系统密钥库），可关闭。Windows / Linux 在扩展页有开关与端口（核心命令 `lan_share`、`start_lan_share`、`stop_lan_share`）：开关与端口由核心保存，只在引擎运行时才在局域网上监听，每次启动都带已保存的凭据；监听失败时开关退回关闭 |
| Windows 证书安装与移除（当前用户） | — | — | ✅ | — | — | 扩展页“安装证书 / 移除证书”，核心命令 `install_certificate`、`remove_certificate`：只写入当前用户的“受信任的根证书颁发机构”，由 Windows 自己的确认框确认；移除按指纹，且只接受本应用根证书的指纹 |
| 导入自有根证书（团队 CA） | ⛔ | ✅ | ✅ | ✅ | ⛔ | macOS 在扩展页“使用自定义根证书…”粘贴 PEM（A2），密钥须为 P-256；iOS / Android 见系统限制 |
| 解密对第三方 App 生效 | ✅ | ✅ | ✅ | ✅ | ⛔ | Android 7 起 App 默认不信任用户证书 |

## 代理与规则

| 功能 | iOS | macOS | Windows | Linux | Android | 备注 |
|---|---|---|---|---|---|---|
| 订阅导入、更新、自动更新、重命名 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 节点测速、选择最快、策略组切换 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 节点体检（几轮建连、TLS 握手和请求，可选测下载速度） | ✅ | ✅ | ✅ | ✅ | ✅ | `client-core` 的 `node_checkup`；Windows、Linux 在节点详情对话框里，Android 在节点列表里打开 |
| 节点分享链接 | ✅ | ✅ | ✅ | ✅ | ✅ | Tauri 在节点卡片的“更多”菜单里；触屏上菜单按钮常显（T4） |
| 手动添加 / 编辑节点 | ✅ | ✅ | ✅ | ✅ | ✅ | 添加 = 粘贴分享链接导入；编辑名称、服务器、端口和删除节点只改本机，更新订阅后恢复，与 iOS 相同（`crates/node-edits`，T5）。策略组或规则用到的节点和最后一个节点不能删；iOS / macOS 还不能删其他节点经它连接的前置节点（`via`），桌面与 Android 的 `crates/node-edits` 暂未检查这一项 |
| 扫码导入 | ✅ | — | — | — | ✅ | Android：订阅页“扫码”用相机读订阅或分享链接二维码，填进链接框后点“导入”（CameraX + ZXing，T5） |
| 分流模式：规则、直连（不带预设分流模式，见 [no-presets.md](no-presets.md)） | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 分流模式：全局 | ✅ | ✅ | ✅ | ✅ | ✅ | 2026-11-24 起桌面与 Android 也有全局（此前只有 iOS、macOS）。桌面与 Android 用内核 `engine_embedded::profile::RoutingMode::Global`：信封带顶层 `"mode": "global"`，全部流量走 `FINAL` 经过的第一个策略组（或它直接指向的节点），切换该组的节点仍生效；规则保留但不使用。三种模式由各平台测试锁定（内核 `tests/profile.rs`、`client-core`、桌面 `rule_mode_round_trips` 和 `labels.test.ts`、Android `RoutingModesTest`），少一个 CI 就失败 |
| 我的规则（规则文本编辑、连接中原地换规则） | ✅ | ✅ | ◐ | ◐ | ◐ | 内核 `reload_rules`（T2）。桌面与 Android 用 `RULE-SET,https://…,策略` 导入规则集（经 PROXY 每天下载，上次成功下载的内容保存在本机，重启后直接使用），GEOSITE,cn / GEOIP,CN 用内置公开列表，其他 GEOSITE 分类要订阅自带同名规则集；Windows TUN 模式下次连接生效 |
| 规则测试、规则命中次数、GeoIP / ASN 数据（按 URL 添加，缺数据逐条显示） | ✅ | ✅ | ✅ | ✅ | ✅ | 内核 `test_route`、`rule_hits`、`rule_sets.missing`。PROCESS-NAME 只在 Windows 和 Linux 的 TUN 生效，iOS、macOS、Android 在规则页提示不生效 |
| SRC-PORT、HOSTNAME-TYPE、SUBNET、PROTOCOL STUN / DOH / DOQ 规则，FINAL dns-failed | ✅ | ✅ | ✅ | ✅ | ✅ | 内核 networkcore #259。SUBNET 按客户端上报的网络（`set_network`）匹配，iOS / macOS 读不到 Wi-Fi 名 |
| CELLULAR-RADIO 规则 | ✅ | — | — | — | — | iOS 隧道上报蜂窝制式（Core Telephony）；macOS、Android 在规则页提示不生效 |
| DEVICE-NAME 规则与设备名 | — | ✅ | ✅ | ✅ | — | Mac 作网关、桌面局域网共享时按来源 IP 给设备起名（引擎 `routing.devices`）；iOS、Android 在规则页提示不生效 |
| 规则集查看、更新远程规则集 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| DNS 预设 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 自定义 DNS 服务器、分域 DNS、Hosts | ✅ | ✅ | ✅ | ✅ | ✅ | T3：桌面与 Android 用文本编辑（`名称 = 地址`、`DOMAIN-SUFFIX,cn,服务器`、`域名 = 地址`），iOS / macOS 是表单 |
| DNS 上游 UDP / DoQ、默认竞速、备用与系统 DNS | ✅ | ✅ | ✅ | ✅ | ✅ | 上游可写 `udp://`、`quic://`（DoQ）、`system`（本机网络的 DNS，总是直连）；最多 4 个 `default` 同时查询取最先的应答，`fallback` 在默认或规则的服务器失败时再查（公司 VPN 内部域名）。桌面与 Android 在服务器行尾写 `default` / `fallback`，iOS / macOS 长按服务器设置。Windows / Linux 的 TUN 把系统 DNS 指向隧道，客户端读物理网卡的 DNS 填给内核（`desktop_dns::system`），iOS 与 Android 的隧道进程本身不走隧道，用系统解析 |
| Fake-IP | ✅ | ✅ | ✅ | ✅ | ✅ | IPv4 用 198.18.0.0/15，IPv6（AAAA）用 fc00::/18。只在接管 IP 流量时有意义：Windows、Linux 在 TUN 模式下生效，Android 在 VPN 里生效（T3）。Windows 的网卡把引擎登记为 DNS 服务器并拦截其他网卡上的 DNS；Linux 在打开网卡时（Fake-IP 已开）用 systemd-resolved 把该网卡设为全部域名的解析路径，指向引擎的 198.18.0.2，没有 systemd-resolved 时只有经过网卡的 DNS 查询才拿到假地址。系统代理模式下代理拿到的本来就是域名，开关可保存但不起作用 |
| 屏蔽 QUIC | ✅ | ✅ | ✅ | ✅ | ✅ | #106 |
| 流量重定向（TCP / UDP 劫持到开发服务器） | ✅ | ✅ | ✅ | ✅ | ✅ | 扩展 / 改写页“流量重定向”，与 iOS 相同的地址 / 域名 / 端口 / 协议 → 目标写法（引擎 `redirects`，`desktop_dns::redirects`）。Windows 和 Linux 不走系统代理的程序要开 TUN 模式（T6） |
| 测试环境（成组的重定向、测试服务器直连、连接判定内“转到测试服务器”、命中计数与连通测试） | ✅ | ✅ | ✅ | ✅ | ✅ | “流量重定向”页内分区；同时最多启用一个，其重定向先于单独的重定向，合计 256 条；切换环境断开现有连接（#860）。iOS / macOS 存 `redirect-environments.json`，启用环境的行随 VPN 配置交给隧道 |
| TUN（接管全部流量） | ✅ | ✅ | ✅ | ✅ | ✅ | Linux 每次连接经 pkexec（polkit）提权助手创建虚拟网卡，App 本身不提权，见系统限制（T14） |
| 系统代理 | ✅ | ✅ | ✅ | ✅ | — | 苹果平台的“接管方式”：iOS 默认 VPN + 系统代理（隧道里同时注册 `NEProxySettings`，指向内核 `127.0.0.1` 的 `system_proxy` 监听），可改仅 VPN；macOS 另有仅系统代理（不建默认路由）。跳过代理的地址可编辑；macOS、Windows、Linux 还有网关模式（局域网设备把路由器设为本机，Windows / Linux 需 TUN 模式），见 [`system-proxy.md`](system-proxy.md) |

## 扩展（插件与脚本）

| 功能 | iOS | macOS | Windows | Linux | Android | 备注 |
|---|---|---|---|---|---|---|
| 从网址导入插件 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 从文件 / 剪贴板导入插件 | ✅ | ✅ | ✅ | ✅ | ✅ | 插件卡片的“更多导入方式”：从文件导入、粘贴插件内容；同名插件再导入会替换（T7） |
| 插件开关、删除 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 脚本运行前确认 | ✅ | ✅ | ✅ | ✅ | ✅ | 写法不同：Windows、Linux、Android 导入的插件先关着，导入后立即打开审阅（解密域名、改写行数、脚本和数据文件，`*` 等解密所有网站的通配醒目警告），点“打开插件”才生效；打开插件的开关也先经过审阅。再导入同一插件时，只有文本和每个脚本的内容都没变才保持打开，否则关掉重新审阅；升级前已导入的插件保持原来的开关（`crates/desktop-mitm` `plugins::save`）。iOS / macOS 导入后插件的解密域名和改写立即生效，脚本逐个允许后才下载运行 |
| 插件内容查看（MITM 域名、改写、脚本列表） | ✅ | ✅ | ✅ | ✅ | ✅ | 插件行“更多 → 查看内容”：支持行数、解密 / 排除域名、脚本和数据文件、引擎逐行报告（T7） |
| 脚本（QuickJS） | ✅ | ✅ | ✅ | ✅ | ✅ | |

## 状态、诊断与系统集成

| 功能 | iOS | macOS | Windows | Linux | Android | 备注 |
|---|---|---|---|---|---|---|
| 概览：实时流量、连接列表、断开连接 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 出口地址探测 | ✅ | ✅ | ✅ | ✅ | ✅ | Android 的 VPN 不经过 App 自己的连接，探测时临时起一个本地代理（同一份配置），查完即停（T8） |
| 请求页的请求检查器 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 吞吐曲线 | ✅ | ✅ | ✅ | ✅ | ✅ | Windows、Linux、Android 在概览页。规则命中次数见“代理与规则” |
| 上下文行、流量带（iOS 概览页、macOS 活动页） | ✅ | ✅ | ❌ | ❌ | ❌ | 第一阶段，按 live-data.md；Windows、Linux、Android 只有按主机、策略的流量统计（下一行），没有上下文行和代理 / 直连流量带 |
| 链路时延（网关、DNS、当前节点分段与各探测结果） | ✅ | ✅ | ✅ | ✅ | ✅ | Windows、Linux 在活动页，Android 在概览页；iOS 在概览页、macOS 在活动页的链路时延卡，见 [`ui-ux.md`](ui-ux.md) |
| 路由判定详情（未命中规则、命中规则、策略组选择原因与连接明细） | ✅ | ✅ | ✅ | ✅ | ✅ | Windows、Linux 在打开的连接对话框，Android 在完整连接列表，iOS、macOS 在连接的检查器；见 [`ui-ux.md`](ui-ux.md) |
| 流量统计（按天） | ✅ | ✅ | ✅ | ✅ | ✅ | 活动页“流量统计”：今天 / 7 天，按小时（天）、主机、策略；与 iOS 相同每 5 秒从连接列表累计，保留 7 天（`crates/traffic-stats`，T9） |
| 导出日志 / 诊断报告 | ✅ | ✅ | ✅ | ✅ | ✅ | Android 报告存到「下载」目录；Linux / Android 报告附最近 80 行应用日志（T8） |
| 扩展日志级别与模块筛选、开发者模式 | ✅ | ✅ | ✅ | ✅ | ✅ | 活动页“日志”：级别（全部 / 警告 / 错误）、模块、文字筛选，拷贝与清空（`crates/app-log`，T10）。桌面和 Android 只有应用自己的日志：内核不单独记日志；Windows 读窗口、应用、HTTPS 解密三份日志，Linux / Android 记连接、断开、订阅更新、网络切换和出错原因，网址只保留协议和域名（路径、查询参数、分享链接的密码与 UUID 都去掉），订阅下载失败的原因、订阅卡片上的错误和系统通知也不含网址 |
| 系统通知（脚本通知、意外断开、订阅更新失败） | ✅ | ✅ | ✅ | ✅ | ✅ | 设置页“通知”三个开关，默认全开（`crates/app-notifications`，tauri-plugin-notification，T11）。桌面点击脚本通知不能打开它附带的链接：桌面通知插件不支持点击回调；Android 点击通知打开脚本附带的 http / https 链接，没有链接时打开 App，长文字可展开，“意外断开”“订阅更新失败”各只保留最新一条，脚本通知逐条叠加 |
| 网络变化后重建连接 | ✅ | ✅ | ✅ | ✅ | ◐ | Android 共用 `network_watch`，Wi-Fi / 移动网络切换待真机确认 |
| 按 Wi-Fi 自动连接 / 断开（On Demand） | ✅ | ✅ | ✅ | ⛔ | ✅ | 设置页“Wi-Fi 规则”：指定 Wi-Fi、其他 Wi-Fi、蜂窝（Android）、有线和其他网络各选连接 / 断开 / 保持不变；Windows、Android 由 App 运行时每 10–12 秒取样、换网络时执行一次（T12） |
| 开机 / 登录后启动、自动连接 | ✅ | ✅ | ✅ | ✅ | ◐ | Android 在系统设置里把本 App 设为“始终开启的 VPN”后，开机由系统启动并自动连接；App 自己不能开机连接，见系统限制 |
| `anixops://` 链接 | ✅ | ✅ | ✅ | ✅ | ✅ | 与 iOS 相同的动作：connect / disconnect / toggle、`mode?set=`、`select?node=&group=` 或 `policy=`、`import?url=`（只填进导入框，用户点“导入”才保存）。`mode?set=` 接受 `rule`、`global`、`direct`；公开版不带预设分流模式（[no-presets.md](no-presets.md)），旧版预设模式名一律拒绝。Windows 写当前用户的 `HKCU\Software\Classes\anixops`，命令是不需要管理员权限的 `anixops-net-link.exe`：客户端在运行时经窗口消息把链接交给它，不弹 UAC；没运行时才以管理员身份启动客户端（一次 UAC），拒绝 UAC 时链接保留一小时、下次启动客户端时处理（`installer/windows/README.md`）。Linux 写 `~/.local/share/applications` 里的 handler 并调 `xdg-mime`，都在启动时注册；第二次启动先把链接交给已运行的窗口再退出，不打开数据目录、不碰系统代理（Linux 因此改为单实例，并以数据目录里的 `instance.lock` 兜底）。冷启动收到的链接排队，等节点和状态读完、模式选定后再执行。Android 在 manifest 里声明 scheme，由共用的 `view.parse_app_link` 解析（T13） |
| 崩溃报告（本机、脱敏） | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 本机 Prometheus 指标 | ⛔ | ✅ | ✅ | ✅ | ⛔ | `127.0.0.1:9477/metrics`，各端都默认关闭，在设置页打开（macOS A3；Windows / Linux 在“诊断与隐私”）；只回答 `Host` 为本机回环地址的请求。iOS 见系统限制；Android 上本机任何 App 都能连回环端口，不提供 |
| 用户协议同意、协议入口 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 简体 / 繁体中文 / 英文 | ✅ | ✅ | ✅ | ✅ | ✅ | 跟随系统语言；其他语言一律显示英文（[ui-ux.md](ui-ux.md)“界面语言”） |
| 应用内更新 | — | ✅ | ❌ | ❌ | ❌ | macOS 渠道未开；其余平台不在应用内下载安装，从下载页更新（提示与手动检查见下两行） |
| 更新提示（静态，不联网） | — | — | — | — | ✅ | 设置 › 关于 › 软件更新：Google Play 安装的版本说明更新由 Google Play 提供，其他安装方式给“打开下载页”按钮；不检查更新，没有安装应用的权限 |
| 手动检查更新（提示新版本并打开下载页） | — | — | ✅ | ✅ | — | 设置 › 通用 › 关于；只在点按钮时读取下载页的 `latest.json`，不自动检查、不在应用内下载（核心命令 `check_update`，docs/network-behavior.md「Windows 与 Linux 手动检查更新」）。Linux 的 DEB 安装另给 `apt install` 命令 |
| 命令行工具 | — | ✅ | ✅ | ✅ | — | Windows、Linux 的 `anixops`（`crates/client-cli`，[desktop-cli.md](desktop-cli.md)）：MSI 装在窗口旁并加入 PATH，DEB 装到 `/usr/bin`；设置页显示位置和可复制的命令 |
| 小组件、灵动岛、快捷指令 | ✅ | ◐ | — | — | ◐ | Android 有快捷设置磁贴（连接 / 断开，显示所用节点）；系统能力不同，其余不做对齐 |

## Windows 运行方式（W1）

Windows 只有一种运行方式：内核在客户端窗口进程里运行，关窗口即断开。服务模式（`networkcore-windows-service`）已删除：
MSI 升级时旧服务随旧版本一起卸载；便携版注册过的服务由客户端下次启动时删除，并恢复它改过的系统代理。卸载时的清理
（卸载时已登录用户信任过的 HTTPS 解密根证书、它的私钥、设置页安装的驱动）改由 `networkcore-windows-gui.exe --purge` 完成，
升级时不执行；升级保留托管配置、登录后启动任务和信任过的根证书（`installer/windows/README.md`）。数据目录
`%ProgramData%\AnixOps\NetworkCore` 只有 SYSTEM 和 Administrators 可以访问。


## 组网（预览，发布版关闭）

发布版不显示组网，直到内核 0.3 完成并通过审计（发布闸门见 [`architecture/mesh-client.md`](architecture/mesh-client.md)「发布闸门」）。

| 功能 | iOS | macOS | Windows | Linux | Android | 备注 |
|---|---|---|---|---|---|---|
| 组网页：成员、子网、路径、本机 | ✅ | ✅ | ✅ | ✅ | ✅ | 共用 `view.mesh_*` 规则 |
| 自定义路径的添加、编辑、移除（客户端 1.3） | ✅ | ✅ | ✅ | ✅ | ✅ | 手机也可编辑，不是只读展示：iOS `MeshPathSheet`，Android `MeshPathScreen`（net #320，2026-12-05 决定保留） |
| 添加、加入、退出、移除网络 | ✅ | ✅ | ✅ | ✅ | ✅ | |
| 受管接入：用入网凭据加入与退出，各受管网络的原生协议开关 | — | — | ✅ | ✅ | ✅ | `view.mesh_managed`（[mesh-ui.md](mesh-ui.md)「受管接入」）；iOS、macOS 尚未实现，清单 M6 记为 `fail` |
| 只开组网（代理断开时组网照常运行） | ✅ | ✅ | ✅ | ✅ | ✅ | Linux 由守护进程创建 `anxmesh` 设备、路由和 nftables 守卫 |
| 只开组网时解析内网域名 | ✅ | ✅ | ◐ | ◐ | ✅ | Windows 以名称解析策略表（NRPT）规则把 `internal` 之下的内网后缀和内核给出的反向解析区指向组网 DNS，其余域名仍用本机 DNS，同一地区可只写主机名。限制：组策略下发名称解析策略表规则时本机规则不生效（组网页提示）；组策略下发全局后缀搜索列表时只写主机名不可用。代理以虚拟网卡模式连接时由引擎解析；以系统代理模式连接时只有经代理的程序能解析内网域名，其他程序既不能解析也无路由可达。Linux 由守护进程经 systemd-resolved 把内网后缀和反向解析区指向组网 DNS；没有 systemd-resolved 时内网域名不可用（会报告），真实 systemd 环境的验收见 `manual-intervention.md` |
| 拒绝宽于 IPv4 /8、IPv6 /7 的组网路由 | ✅ | ✅ | ✅ | ✅ | ✅ | `client-core` `mesh::too_wide`，Apple `MeshTunnel.tooWide` |

桌面本地代理与组网共存为 [1.4.0 目标](architecture/mesh-client.md)，各平台通过相应验收后再更新上表。

## 系统限制

- **iOS 导入自有根证书**：iOS 只信任用户通过描述文件安装、并在“证书信任设置”里打开的根证书。App 可以用团队 CA 签发，但要让
  用户自己安装描述文件，和现在的流程相同，所以不单独提供“导入”。
- **Android 解密第三方 App**：Android 7 起 App 默认只信任系统证书，用户安装的 CA 只对声明信任用户证书的 App（多数浏览器、
  调试构建）生效；装系统证书需要 root。
- **Android 自动连接**：VpnService 第一次建立前要用户在系统对话框授权。App 不能自己在开机后连上；用户在系统设置里把它设为
  “始终开启的 VPN”后，由系统在开机时启动并连接。
- **Android 导入自有根证书**：解密在手机本机进行，不需要把团队 CA 装进别的设备；如需统一证书，见上一条，用户仍要在系统设置里装。
- **Linux TUN**：创建 TUN 需要 `CAP_NET_ADMIN`，改路由需要 root。App 本身不提权：每次在 TUN 模式下连接时，用 `pkexec`
  以 root 启动同一个程序的 `--tun-helper`，它只创建非持久的 `anxtun` 网卡、配地址和 `0.0.0.0/1`、`128.0.0.0/1`（IPv6
  同理）两半默认路由，把描述符交回 App 后退出；App 退出或断开时网卡随描述符消失，路由一起删除。所以每次连接会询问一次
  管理员密码（`.deb` 装的 polkit 规则在同一会话里短时间内不再询问）。引擎自己的连接用 `SO_BINDTODEVICE` 绑到原来的默认
  网卡避免回环，需要 Linux 5.7 以上。需要系统装有 `pkexec`；AppImage 运行在只有本用户可读的挂载点上，root 进程读不到，
  不支持 TUN 模式。核心已经以 root 运行时（systemd 单元里的 `anixops-netd`，单元禁止提权，`pkexec` 不可用），不经 `pkexec`，由核心自己创建同样的网卡、地址和路由，其余相同；创建或配置失败时网卡随之关闭，已连接时的切换退回原状。Linux 的 TUN 模式在 Fake-IP 打开时才改 systemd-resolved；打开“启动时自动连接”时，启动后也会先弹出一次授权。
- **Wi-Fi 规则（Windows、Android、Linux）**：iOS / macOS 由系统执行规则，App 不运行也生效；Windows 和 Android 没有对应的系统
  功能，规则只在 App 运行时（Android 包括后台）生效。Android 打开规则后，VPN 断开时服务留在前台并显示“等待网络”通知，
  以便在后台按规则重新连接；规则发起的连接失败时按 30 秒起、最长 10 分钟的间隔重试，并发一条通知。读 Wi-Fi 名称都要位置
  权限：Android 在打开规则时询问精确位置；Android 10 起后台读名称还要“始终允许”位置（设置页说明用途后再跳到系统设置），
  没有时 App 在后台读不到名称，按名称写的规则这段时间保持不变，而不是当成“其他 Wi-Fi”。Windows 11 要在
  “隐私和安全性 > 位置”里允许桌面应用访问位置，否则只能区分“Wi-Fi / 有线”。Linux 桌面的网络管理器各不相同（NetworkManager、
  systemd-networkd、iwd），自带按连接执行脚本的办法，客户端不做。
- **iOS 指标端口**：Packet Tunnel 扩展的监听端口对其他 App 不可见，iOS 上用导出日志代替。
- **macOS 指标端口与自有根证书**：端口由 App 自己在 127.0.0.1 上监听（沙盒加了 `network.server`），每次抓取时向系统扩展里的
  引擎要指标，所以 App 退出后端口关闭；为免意外开放端口默认关闭，Windows / Linux 同样默认关闭。引擎只用 ECDSA P-256 签发证书，
  所以自有根证书的私钥必须是 P-256。

## 平台例外

对等闸门（[`parity/features.json`](parity/features.json)，见 [桌面功能对等闸门](release-gate-parity.md)）对 iOS、macOS、Android 的做法：
清单里每个功能在每个平台要么有入口（`entries`，由检查器逐项找到、按下、核对），要么有已记录的例外（`exceptions`）。
例外只有三类：**平台限制**（系统不允许或没有对应物）、**产品决定**（按平台惯例选择不做或换一种做法）、**不适用**（该平台没有这个概念）。
清单里每条例外都写 `reason` 和 `source`（本仓库的文档），例外的编号必须出现在本节；没有写在这里的例外，清单检查会失败。
例外不是豁免失败：入口一旦存在就必须通过，不能因为没通过而改成例外（清单守卫拒绝这样的改动）。

### 功能内的例外

| 编号 | 类别 | 原因 |
| --- | --- | --- |
| `X-windows-driver-self-install` | product-decision | 用户决定（2026-12-08，决策卡片）：新版 Windows 客户端不提供 1.0.4 的「驱动 INF 安装与移除」按钮（S15）。TUN 使用的 Wintun 驱动随应用分发，开启 TUN 时由应用自行加载，用户不需要单独安装或移除。桌面平台的例外只能是用户做出的产品决定，并且只能取代从未通过的入口（清单字段 `user_decision`）。 |
| `X-android-no-system-proxy-status` | product-decision | 用户决定（2026-12-08 10:14 伦敦时间，决策卡片，选项「三项都登记为例外」）：VPN 应用没有系统代理开关，Android 客户端以 VpnService 接管流量，不存在系统代理状态可显示（S7 的 `settings.system_proxy_status`，只对 Android）。入口从未通过，由这条用户决定的例外取代（清单字段 `user_decision`）。 |
| `X-ios-no-app-attribution` | product-decision | 用户决定（2026-12-08 13:32 伦敦时间，决策卡片，选项「两个平台都登记为例外」）：平台限制。iOS 的隧道运行在网络扩展里，扩展看不到其他进程的套接字，内核无法得知连接属于哪个 App，所以没有「正在联网的程序」可显示（H10 的 `overview.top_apps`，只对 iOS；macOS 走系统代理时能查到进程，保留）。1.0.4 在 iOS 上也没有这一项。入口从未通过，由这条用户决定的例外取代（清单字段 `user_decision`）。 |
| `X-android-no-app-attribution` | product-decision | 用户决定（2026-12-08 13:32 伦敦时间，决策卡片，选项「两个平台都登记为例外」）：平台限制。Android 应用读不到系统连接表，内核无法从隧道的连接得知所属应用，所以没有「正在联网的程序」可显示（H10 的 `overview.top_apps`，只对 Android）。1.0.4 在 Android 上也没有这一项。按应用统计（`ConnectivityManager.getConnectionOwnerUid`，需要内核在连接列表里给出隧道连接的五元组）记为 1.3.x 的后续，配内核 0.5.1，做好后删除本例外、恢复入口。入口从未通过，由这条用户决定的例外取代（清单字段 `user_decision`）。 |
| `X-ios-recover-on-demand` | product-decision | 用户决定（2026-12-08 10:14 伦敦时间，决策卡片，选项「三项都登记为例外」）：iOS 的内核运行在网络扩展里，宿主 App 不能在后台拉起隧道，没有自动恢复开关（S6 的 `settings.auto_recover`，只对 iOS）；恢复由系统按需连接（On Demand）负责。入口从未通过，由这条用户决定的例外取代（清单字段 `user_decision`）。 |
| `X-android-always-vpn` | platform-limit | Android 始终经 VpnService 接管全部流量，没有 TUN 开关，也不需要。 |
| `X-android-auto-connect` | platform-limit | VpnService 第一次建立前要用户在系统对话框授权，应用不能在开机后自己连上；用户在系统设置里设为始终开启的 VPN 后由系统启动。 |
| `X-android-metrics` | platform-limit | Android 本机任何 App 都能连回环端口，不提供本机 Prometheus 指标端口。 |
| `X-android-recover-default` | product-decision | Android 内核意外退出后默认恢复，没有设置开关。 |
| `X-android-root-system` | platform-limit | Android 用户证书只能在系统设置里安装和移除，应用不能导入自有根证书，也没有信任状态与移除信任的接口。 |
| `X-apple-decrypt-per-domain` | product-decision | Apple 端的解密按域名列表开启，没有全局解密开关（H13）。理由：解密是对具体站点的操作，同意也应落在具体域名上；首次新增要解密的主机时先确认条款，之后只对列表里的域名解密，列表外的主机始终不解密。一个全局开关会让用户一次同意就覆盖所有现在和以后的域名，与逐域名确认的做法相反。解密的开启与关闭都由用户在列表里操作，核心照常收到命令，仍受“无人值守不能开启”的限制。 |
| `X-device-name-desktop` | platform-limit | DEVICE-NAME 规则和设备名只在作网关或局域网共享的桌面上有意义，iOS 和 Android 在规则页提示不生效。 |
| `X-ios-metrics` | platform-limit | Packet Tunnel 扩展的监听端口对其他 App 不可见，iOS 用导出日志代替。 |
| `X-ios-no-hotkey` | not-applicable | iOS 没有全局快捷键，也没有为手机提供键盘导航。 |
| `X-ios-root-profile` | platform-limit | iOS 只信任用户通过描述文件安装并在证书信任设置里打开的根证书，导入自有根证书的流程与现有描述文件流程相同，不单独提供。 |
| `X-ios-root-remove` | platform-limit | iOS 移除信任只能在系统设置里删除描述文件，应用内没有入口。 |
| `X-ios-store-update` | not-applicable | iOS 只能经 App Store 或 TestFlight 更新，应用内没有安装更新的入口。 |
| `X-mcp-phone-no-config` | not-applicable | AI 宿主程序在电脑上，手机扫码与电脑配对，没有可复制的宿主配置（D2 的 `settings.agent_config`，见 [mcp-mobile.md](mcp-mobile.md)）。 |
| `X-mesh-custom-path-sort-mobile` | not-applicable | iOS 和 Android 在 1.3.1 的自定义路径列表均未提供排序。M1 仅登记在该版本提供目标、路径和状态排序的 Linux 与 macOS。 |
| `X-no-hotkey-touch` | not-applicable | 触屏平台没有全局快捷键和键盘导航。 |
| `X-no-cli-mobile` | not-applicable | 手机没有终端，不提供命令行工具 anixops（D1）。 |
| `X-no-login-item` | not-applicable | 没有登录项概念：iOS 由系统管理，Android 由系统的始终开启的 VPN 在开机时启动。 |
| `X-no-system-proxy` | not-applicable | iOS：系统代理和 DNS 随隧道由系统撤销，没有需要应用恢复的残留（`settings.restore_network`；用户 2026-12-08 10:14 伦敦时间在决策卡片上确认，沿用本编号，不另立）。Android：没有可恢复的系统代理网络设置。 |
| `X-phone-not-gateway` | platform-limit | 手机本身不是抓包网关，局域网共享、代理凭据和设置页二维码只在电脑上提供。 |
| `X-process-name` | platform-limit | PROCESS-NAME 规则在 iOS 和 Android 不生效，规则测试没有程序名输入。 |
| `X-signed-by-system` | not-applicable | 安装完整性由系统签名与公证保证，没有应用内的完整性与启动耗时展示。 |
| `X-system-language` | product-decision | 界面语言跟随系统，Apple 和 Android 13 以上用系统的按应用设置语言，没有应用内切换。 |
| `X-windows-only` | not-applicable | Windows 专有功能（证书窗口、驱动 INF），其他平台没有对应物。 |

### 不在 1.0.4 清单里的平台入口与待决定项

小组件、控制中心开关、实时活动、快捷指令、后台刷新（iOS），快捷设置磁贴、始终开启的 VPN（Android），菜单栏图标（macOS）是系统入口，
各平台各用自己的，Windows 和 Linux 对应的入口是托盘。语言跟随系统。原先登记为「待用户决定」的四项（macOS 命令行工具、MCP、网关模式、应用内更新）已经决定补齐，
改成功能 D1–D4（`features.json`）：macOS 已有；Windows 和 Linux 在做出来之前状态为 `fail`，闸门在发布时阻断；
Android 只给更新提示（D4，同样为 `fail` 直到做出来），D1、D3 在手机上不适用（见上表 `X-no-cli-mobile`、`X-phone-not-gateway`）；iOS 的 D4 见 `X-ios-store-update`。
D2 在手机上是扫码配对的电脑访问（[mcp-mobile.md](mcp-mobile.md)，用户 2026-12-27 要求）：Android 已实现，清单状态为 `pass`（模拟器 ParityGate 报告通过）；
**iOS 界面已实现，尚未在 iOS 上验证**，清单为 `fail` 且是必需项：与其他未验证的功能一样阻断发布 iOS 的版本（打 tag 前的 `pretag` 检查），ParityGate 走查（夜间运行和发版验证）通过后把状态改为 `pass`。页面与确认框的无障碍审计（iOS UI 测试 `phone-link-audit` 分组，[ui-ux.md](ui-ux.md)「iOS 无障碍审计门禁」）已加入，尚未运行过。

| 编号 | 平台 | 名称 | 类别 | 原因 |
| --- | --- | --- | --- | --- |
| `P-ios-system-entries` | ios | iOS 小组件、控制中心开关、实时活动、快捷指令、后台刷新 | product-decision | 这些是系统入口，各平台各用自己的；Windows 和 Linux 对应的入口是托盘。 |
| `P-android-system-entries` | android | Android 快捷设置磁贴、始终开启的 VPN | product-decision | 系统入口，按平台惯例保留；Windows 和 Linux 对应的入口是托盘。 |
| `P-macos-menu-bar` | macos | macOS 菜单栏图标 | product-decision | 系统入口，按平台惯例保留；Windows 和 Linux 对应的入口是托盘。 |
| `P-apple-vpn-profile-removal` | ios、macos | 移除 VPN 配置（`settings.remove_vpn_configuration`） | platform-limit | 从设置中确认移除本应用保存的系统 VPN 配置。Windows、Linux、Android 不使用这种系统配置，均为 N/A（不适用）。 |
| `P-qr-scan-phones` | ios、android | 扫码导入订阅和节点 | platform-limit | 只在有相机的手机上提供，桌面不需要。 |
| `P-cellular-radio` | ios | CELLULAR-RADIO 规则 | platform-limit | 只有 iOS 隧道能上报蜂窝制式，其他平台在规则页提示不生效。 |

## 补齐计划

每一项单独分支和 PR，按顺序推进；完成后把上表对应格子改成 ✅。

| 编号 | 内容 | 平台 | 状态 |
|---|---|---|---|
| A1 | 单条请求导出（cURL / 代码 / Postman / Insomnia）、抓包会话加密保存 | iOS、macOS | 已完成（#137） |
| A2 | macOS 导入自有根证书 | macOS | 已完成 |
| A3 | macOS 本机指标端口 | macOS | 已完成 |
| T1 | 抓包会话加密保存、列表、载入、删除 | Windows、Linux、Android | 已完成 |
| T2 | 我的规则：规则文本编辑，连接中原地换规则 | Windows、Linux、Android | 已完成 |
| T3 | DNS：自定义服务器、分域 DNS、Hosts、Fake-IP | Windows、Linux、Android | 已完成 |
| T4 | 节点分享链接入口 | Windows、Linux、Android | 已完成 |
| T5 | 手动添加 / 编辑节点，Android 扫码导入 | Windows、Linux、Android | 已完成 |
| T6 | 流量重定向 | Windows、Linux（TUN 模式）、Android | 已完成 |
| T7 | 插件从文件 / 剪贴板导入、插件内容查看 | Windows、Linux、Android | 已完成 |
| T8 | Android 诊断报告保存到“下载”、出口地址 | Android | 已完成 |
| T9 | 按天流量统计 | Windows、Linux、Android | 已完成 |
| T10 | 日志查看（级别、模块筛选） | Windows、Linux、Android | 已完成 |
| T11 | 系统通知 | Windows、Linux、Android | 已完成 |
| T12 | 按 Wi-Fi 自动连接 / 断开 | Windows、Android | 已完成（Linux 桌面不做，见“系统限制”） |
| T13 | `anixops://` 链接 | Windows、Linux、Android | 已完成 |
| T14 | Linux TUN 模式（polkit 提权助手） | Linux | 已完成 |
| W1 | Windows 服务模式下的调试功能 | Windows | 已完成（删除服务模式，调试固定在窗口进程） |
