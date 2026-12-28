# 苹果平台的接管方式

iOS 和 macOS 的隧道可以用三种方式把流量交给内核，设置页“接管方式”里选，连接中切换会自动重连一次。

| 方式 | iOS | macOS | 做什么 |
|---|---|---|---|
| VPN + 系统代理（默认） | ✅ | ✅ | VPN 接管全部流量（默认路由、DNS 指向 198.18.0.2），同时在隧道设置里注册系统 HTTP / HTTPS 代理（`NEProxySettings`）指向本机 `127.0.0.1` |
| 仅 VPN | ✅ | ✅ | 只有 VPN，和加这个设置之前完全一样 |
| 仅系统代理 | — | ✅ | 注册系统代理，隧道不带默认路由和普通 DNS；已加入组网时另带组网精确路由与分域 DNS（见下文） |

iOS 不提供“仅系统代理”：VPN 不带路由时，不遵守代理设置的 App 会悄悄绕开规则，用户看不出原因。

## 为什么要加系统代理

只走 VPN 时，每条 TCP 连接都要经过隧道里的用户态 TCP/IP 协议栈（smoltcp），域名靠 Fake-IP 或首包嗅探才能拿到。
遵守系统代理的 App（URLSession / CFNetwork、浏览器、系统服务，占日常流量的大头）改走代理后：

- 不经过用户态协议栈，省电、省 CPU。
- 规则直接拿到 `CONNECT host:443` 里的域名，不依赖 DNS 映射。
- 明文 HTTP 的请求头（完整网址、User-Agent）在建连前就交给 `URL-REGEX` / `USER-AGENT` 规则（内核 `connect_client_with_first`）。
- macOS 上有 `PROCESS-NAME` 规则时按本机进程名分流。

经代理的连接和 VPN 里的连接用同一个分发器：分流、连接列表、抓包、HTTPS 解密（MITM）、脚本都一样。

## 实现

- 内核：`networkcore_anixops` 的 `engine-embedded::system_proxy`，控制命令 `start_system_proxy`（首选端口 8890，被占用时自动换空闲端口并在回答里报告）、`system_proxy`、`stop_system_proxy`。监听只绑 `127.0.0.1`、不要凭据（能连上它的程序本来也能把同一条连接送进 VPN）。
- 隧道（`PacketTunnelProvider`）：建好内核会话后、应用接口设置前先开监听，拿到端口写进 `NEProxySettings`（HTTP 和 HTTPS 都指向它，`matchDomains = [""]` 对所有域名生效，`excludeSimpleHostnames = true`），再启动隧道。内核拒绝（粘贴的 WireGuard 配置作整机隧道时没有分发器）时不设代理；macOS 的“仅系统代理”此时退回 VPN 接管，诊断事件会记一条。
- 配置：App 的 UserDefaults 保存选择（`networkcore.takeover`、`networkcore.proxy-exceptions`），隧道配置里带一份（`TunnelProfileKeys.takeover`、`TunnelProfileKeys.proxyExceptions`）。

## 跳过代理的地址

`NEProxySettings.exceptionList`，每行一项：域名、`*.` 通配符、IP 或网段，最多 256 项，`0.0.0.0/0` 这类全网段不接受。默认：

```
localhost
*.local
captive.apple.com
127.0.0.0/8
10.0.0.0/8
172.16.0.0/12
192.168.0.0/16
169.254.0.0/16
100.64.0.0/10
::1
fc00::/7
fe80::/10
```

“VPN + 系统代理”下，跳过代理的地址仍按规则走 VPN；“仅系统代理”下它们沿用系统路由。

### 仅系统代理与组网（1.4.0）

加入组网后，扩展保留系统代理及例外，在同一隧道上启用组网入站防火墙，只安装组网前缀、组网 DNS 主机路由与分域解析。
跳过代理的程序也能访问组网。其余流量的默认路由和普通 DNS 不变。

扩展用内核的暂存加入取得组网范围：启动时对每个已加入的网络和之后的每次加入都带 `staged`，内核先把扩大的范围作为候选给出，扩展写入系统设置成功后才确认。
确认前，经本地代理或进入隧道、目的地在候选范围内的连接由内核拒绝，不改走普通出口。设置被系统拒绝时原代理继续服务，扩展保留上一份已确认设置，候选不放弃
（放弃会让这部分按普通规则出去），按退避重试，直到系统接受或退出该网络；同时照旧封住尚无设置承载的组网范围（丢弃往返的包，并尽力把它们的路由留在隧道内）。

受保护的目标不回退到普通出口仍是目标，未在所有情况下达到。已知缺口：既不经代理也没有进入隧道的包内核无法拦截。默认的代理例外包含私有网段（见上），
发往这些组网地址的程序不经代理，系统连只含路由的设置也拒绝时，这些包可能走普通出口（登记在 `compat-register.md`，已逾期）。

隧道连接后才加入网络，或退出最后一个网络，扩展按 `mesh_status` 即时写入或撤回组网设置，不重启隧道。
退出最后一个网络后恢复仅系统代理设置。详见[组网共存设计](architecture/mesh-client.md)和[组网页](mesh-ui.md)。

## macOS 网关模式

设置页“网关模式”打开后（需要“VPN + 系统代理”或“仅 VPN”），同一局域网的设备把**路由器**改成这台 Mac 的局域网地址、**DNS** 改成 `198.18.0.2`，
它们的流量就经过 Mac 进入隧道：Mac 打开 IPv4 转发后，转发的包沿默认路由进 utun，被内核的用户态协议栈接住，
规则、MITM、抓包、连接列表都和本机流量一样；发往任何地址 53 端口的 UDP 查询都由内核回答，`198.18.0.2` 在隧道网段内，
设备的 DNS 查询经 Mac 转发进隧道。

- IPv4 转发（`net.inet.ip.forwarding`）：隧道连接后尝试打开、断开时关掉自己打开的；系统扩展在沙盒里，系统不允许时，
  设置页显示状态和命令 `sudo sysctl -w net.inet.ip.forwarding=1`（可复制，重启 Mac 后失效）。
- 只支持 IPv4。粘贴的 WireGuard 配置（`wg-quick`）作整机隧道时把包原样封给对端，对端不会回送局域网设备的地址，不支持；
  订阅或 `wireguard://` 链接导入的 WireGuard 节点在内核的用户态协议栈里运行，不受这一限制。
- 设置页会列出本机的私有 IPv4 地址（`en*` 优先）作为设备要填的路由器地址。

## Windows / Linux 网关模式

行为与 macOS 相同（只做路由、不做 NAT、仅 IPv4），设置 › 网络 › 「网关模式」；**只有已连接且 TUN 模式开启时可用**，
否则开关灰掉并写明原因。不保存：断开连接、关闭 TUN、重启核心都会关掉并还原。设备把路由器填为本机私有 IPv4、DNS 填 `198.18.0.2`。
没有密码保护，同一网络的任何设备都能这样使用你的节点。

- **授权**：Linux 开启时守护进程向 polkit 询问动作 `io.anixops.net.gateway`（`auth_admin_keep`，需要管理员密码，与 TUN 并列，
  包内 `io.anixops.net.gateway.policy`）；关闭不需要。Windows 与 TUN 一致，本机登录的任何用户可开。
- **Linux**（守护进程，root）：按接口写 `/proc/sys/net/ipv4/conf/<局域网网卡>/forwarding` 与 `conf/anxtun*/forwarding`，不动全局 `ip_forward`；
  这些接口上严格的 `rp_filter`（1）改为宽松（2）；自有 nft 表 `ip anixops_net_gateway` 只放行私有源地址（10/8、172.16/12、192.168/16）
  从局域网网卡进入 TUN 设备、以及回包出到私有目的地址，其余丢弃，不做地址转换。数据目录的 `gateway-restore.json` 记录“改了什么、原来是什么”，
  先写文件再改设置；关闭、断开、守护进程正常退出时还原，崩溃后下次启动按文件还原；某项已被别人改过则不覆盖。
- **不改用户的防火墙**：检测到 ufw / firewalld / iptables / 其他 nft 表的 FORWARD 策略为 drop 时，设置页显示警告和可复制的放行命令。
- **Windows**（服务，SYSTEM）：用 `GetIpInterfaceEntry` / `SetIpInterfaceEntry` 按接口开启 IPv4 转发（局域网网卡与 `AnixOps Net` 适配器）；
  局域网网卡只取物理的以太网（IfType 6）与 Wi-Fi（71）适配器（`HardwareInterface` 且 `ConnectorPresent`），WireGuard（53）、TAP、ZeroTier、Hyper-V 等虚拟适配器不算。
  原值记入同一个恢复文件，关闭、断开、服务停止、崩溃后启动、卸载（`--purge`）时还原。
  断网保护（kill switch）：在转发打开之前，用 WFP（Windows Filtering Platform）在 `FWPM_LAYER_IPFORWARD_V4` 安装本程序专属 provider / sublayer
  （固定 GUID）下的**持久**过滤器：只放行“局域网网卡 → TUN 适配器”与“TUN 适配器 → 局域网网卡”（按接口 LUID），从这两类接口进入的其余转发包一律丢弃
  （局域网内互转、从物理网卡直接出去、TUN 适配器消失后的泄漏都被挡住）。持久意味着服务崩溃或重启后仍生效（失败即关闭）；转发还原成功之后才移除，
  任何一项转发未能还原则保留过滤器并报错；恢复文件缺失时，服务启动按 provider GUID 清理遗留过滤器。只管 IPv4（本程序不开启 IPv6 转发）；
  不改用户自己的 Windows 防火墙规则、不改全局 `IPEnableRouter`。真机清单见 `docs/manual-intervention.md`。
- 命令：`gateway_status`（`on`、`available`、`reason`：`not_connected` / `needs_tun` / `no_privilege`、`lanAddresses`、`dns`、`forwarding`、`firewall`、`firewallHint`）、
  `set_gateway {enabled}`；错误码 `error.gateway_not_connected`、`error.gateway_needs_tun`、`error.gateway_no_privilege`、`error.gateway_not_authorized`、
  `error.gateway_no_lan`、`error.gateway_no_tunnel`、`error.gateway_failed`。

## 已知限制

- macOS 仅系统代理与组网共存（1.4.0 起）：组网设置被系统拒绝、且系统连只含路由的设置也拒绝时，不经代理发往组网范围的包可能走普通出口（见上文「仅系统代理与组网」）。
- 经代理的明文 HTTP 每个请求单独建一条上游连接（代理在转发时加 `Connection: close`，防止一条上游连接被复用到另一个主机），与 VPN 路径的长连接相比多一次握手。
- iOS 上经代理的连接没有进程名（系统不提供）。
- 真机验收清单见 [`manual-intervention.md`](manual-intervention.md)。
