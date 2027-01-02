# 组网：客户端与内核的接口

状态：草案（2026-11-25）。界面说明见 [`../mesh-ui.md`](../mesh-ui.md)，内核模块见 networkcore_anixops
`docs/architecture/mesh-module.md`。本页约定客户端从内核读什么、对内核做什么，以及各平台共用的界面逻辑放在哪里。
内核接口的正本是内核仓库的 [`docs/architecture/mesh-status.md`](https://github.com/AnixOps/AnixOps-core/blob/main/docs/architecture/mesh-status.md)（AnixOps-core #296），字段以那份为准；本页只记客户端怎么用。

## 分版本

| 客户端 | 内核 | 界面内容 |
|---|---|---|
| 1.1（不单独发布，并入 1.2.0） | 0.3 | 加入开关（独立于连接开关）、网络状态与加密模式、成员与子网视图、内网域名、添加与移除网络 |
| 1.2 | 0.4 | 地区分组与归属依据、迁区建议与申请（R24）、边界与宿主组（组地址段，R21、R26）、地址分配（固定 / 自动）、其他地区与骨干的可达状态（R19）、外部网络（R36） |
| 1.3 | 0.5 | 自定义路径与回落提示、个人电脑用入网凭据加入 |
| 1.4.0 目标 | 0.6 | Windows、Linux 的「本地代理」及 macOS 的「仅系统代理」可与组网同时运行 |

构建不支持组网时，各平台不显示组网入口。代理与组网共存模式就绪前，运行实例的 `mesh: false` 仅表示组网命令尚不可用。版本内尚未提供的字段缺省即可，
界面按缺省值降级：没有 `regions` 时成员不分组，没有 `links` 时路径页不显示跨区链路，没有 `paths` 时不显示自定义路径。

## 读取：状态快照

内核给出一份完整快照，界面不自行拼接多次查询。字段名用 lowerCamelCase，未知字段忽略，枚举遇到未知取值按 `other` 处理。

```json
{
  "statusVersion": 1,
  "network": {
    "id": "office",
    "name": "office",
    "state": "joined",
    "security": "standard",
    "failure": null,
    "joining": null,
    "routingPolicy": "latency",
    "dnsSuffix": "mesh.internal",
    "dnsEnabled": true
  },
  "self": {
    "id": "m-self",
    "name": "par-laptop",
    "role": "client",
    "address": "10.144.144.5/24",
    "addressV6": null,
    "addressManaged": true,
    "domain": "par-laptop.eu.mesh.internal",
    "region": "eu",
    "regionBasis": { "border": "fra-border", "latencyMs": 12 },
    "regionState": "auto",
    "relay": false,
    "hostMode": false,
    "listen": [{ "transport": "tcp", "port": 11010 }],
    "advertised": [],
    "suggestedSubnets": [{ "cidr": "192.168.10.0/24", "interface": "en0", "public": false }],
    "ipForwarding": "not_needed"
  },
  "regions": [{ "code": "eu", "name": "欧洲", "local": true }],
  "members": [
    {
      "id": "m-1",
      "name": "fra-border",
      "role": "border",
      "region": "eu",
      "state": "online",
      "address": "10.144.144.1/24",
      "domain": "fra-border.eu.mesh.internal",
      "addressManaged": true,
      "connection": "direct",
      "hops": 0,
      "transport": "udp",
      "latencyMs": 11,
      "path": ["m-1"],
      "pathState": "auto",
      "unreachable": null,
      "subnets": [],
      "vms": [],
      "duplicateOf": []
    }
  ],
  "subnets": [
    {
      "cidr": "192.168.20.0/24",
      "region": "eu",
      "advertisers": [{ "member": "m-3", "inUse": true }],
      "latencyMs": 24,
      "path": ["m-1", "m-3"],
      "state": "ok",
      "overlaps": [],
      "localOverlap": false,
      "route": "mesh"
    }
  ],
  "links": [
    {
      "from": "eu", "to": "cn", "via": null, "borders": ["m-1", "m-9"],
      "latencyMs": 180, "loss": 0.0, "state": "ok", "reason": null
    }
  ],
  "paths": [
    { "id": "p-1", "target": { "subnet": "192.168.20.0/24" }, "via": ["m-4"], "state": "active", "unreachable": null }
  ],
  "refusedAdvertisements": 0
}
```

### 取值

| 字段 | 取值 |
|---|---|
| `network.state` | `joined`、`joining`、`partial`（部分不可达）、`not_joined`、`failed` |
| `network.engineRunning` | 布尔，仅在无引擎运行时由客户端核心给出 `false`（`offline_status`：按已保存网络生成的占位快照，没有成员、本机、DNS 与策略）；引擎的真实回答不含此字段，缺失按运行中处理。`state` 在占位快照里仍可为 `joining`（VPN 正在启动的平台如此），客户端据此字段区分「正在加入」与「组网未运行」 |
| `network.security` | `forward_secrecy`、`standard`（未启用前向保密）、`none`（未加密） |
| `network.failure` | `{ "code": …, "detail": "…" }`；`code` 为 `secret_mismatch`、`handshake_refused`、`security_mismatch`、`unencrypted_refused`（握手阶段被拒，`detail` 为对端的底层地址，只给人看；前三个只在网络没有邻居时给出，`unencrypted_refused` 可与邻居并存；见内核 `mesh-status.md`「握手阶段被拒的记录」）、`port_in_use`（`detail` 为端口）、`tun_in_use`、`route_overlap`（`detail` 为网段）、`address_in_use`、`identity_online`、`permission_denied`、`unreachable_peers`、`paused_local_proxy`（桌面客户端在本地代理不支持共存时自行填入，仅用于没有 `mesh_local_proxy` 能力的旧引擎或没有共存宿主的客户端，组网随代理暂停，`state` 保持 `joining`、`engineRunning` 为 `false`；`detail` 不显示）、`peer_not_native`（managed 网络只接受 `network.native_keys` 中的静态公钥，对端非本系统节点时拒绝；`detail` 为对端节点 ID）、`native_keys_pending`（managed 网络的名单尚未列入本机公钥，网络暂缓，状态为 `not_joined`；`detail` 不显示），与安装器的冲突码一致。`failure` 不依赖 `state`：`unreachable_peers`、`peer_not_native` 出现时网络照常运行，提示仍按 `failure` 生成。`existing_program` 不由内核给出，桌面客户端或安装器检测到现有组网程序时自行填入 |
| `network.joining` | `{ "stage": "connecting" \| "assigning_address" \| "measuring_regions", "peersConnected": 2 }` |
| `routingPolicy` | `latency`、`hops` |
| `network.deviceManaged` | 布尔，新内核总是给出（AnixOps-core #578）；缺失（内核 0.4、0.5 的旧引擎）按 `false`。为 true 时网络由设备配置管理，内核以 `managed_owner_conflict` 拒绝 `mesh_set_paths` 与 `mesh_set_policy`，路径页只读。与 `network.kind` 为 `managed`（前向保密）无关 |
| `network.savedHere` | 布尔，由客户端写入（内核不给出）：快照里的网络是否是本机已保存的网络。false 表示该网络来自用户自己写或导入的配置（带 `"type":"mesh"` 出站），路径页只读；缺失按 true。桌面与 Android 由 client-core 在 `mesh_status` 的回答上加；iOS、macOS 由 App 对隧道的回答加（`MeshView.markSaved`） |
| `role` | `border`（边界）、`gateway`（网关）、`host`（宿主）、`server`（主机）、`client`（接入端）；内核 0.3 只有 `server`（完整节点）和 `client`（接入节点） |
| `member.state` | `online`、`unreachable` |
| `connection` | `self`、`direct`（直连）、`relay`（中转，`hops` 为跳数）、`cross_region`（跨区，`hops`）、`via_host`、`via_gateway`、`unreachable` |
| `transport` | `tcp`、`udp` |
| `latencyMs` | 整数；测不通为 `null` |
| `pathState` | `auto`、`custom`、`fallback`（已回落，`unreachable` 为不可达成员的 id）、`first_hop_only` |
| `vms` | `[{ "name", "domain", "address" }]`，宿主行的虚拟机 |
| `duplicateOf` | 同一地区内重名成员的 id |
| `names[]` | 嵌入式内核从 0.3.1 起在当前 `network.id` 的快照下提供 `name`、`addresses`、`source`、`answerable`、`duplicate`，以及可选的 `duplicateNetworks`（其他网络 id）。`duplicateNetworks` 非空时显示这些网络，优先使用 `networks[]` 的名称。仅有 `duplicate: true` 时提示本网络有同名记录。 |

0.3.0 和 0.3.1-rc.1 的嵌入式快照均不写成员 `domain`。共用 Rust 投影先使用显式域名。缺省时，仅在当前网络有唯一可应答的成员来源条目，且其主机标签和虚拟地址均匹配时，将条目名与该网络的 `dnsSuffix` 组合为完整域名。面板别名、歧义条目及只有地址的数据保留原显示。`duplicateOf` 仍提供同地区重名提示。多个地区有同一主机名的可应答记录时，提示这些记录同时存在。RC.1 未提供有效的本地区字段，因此界面无法据此判断短名会优先命中本地区还是合并其他地区的地址。
| `subnet.state` | `ok`、`unreachable`、`refused`（公网网段，未安装路由） |
| `subnet.overlaps` | 与之重叠的其他通告网段 |
| `subnet.localOverlap` | 与本机所在网络重叠；此时 `route` 默认为 `local`（使用本机网络），用户可改为 `mesh` |
| `link.state` | `ok`、`detour`（已自动切换，`via` 为绕行地区，`reason` 为 `{ "loss": 0.12 }` 或 `{ "latencyMs": 400 }`）、`down` |
| `path.state` | `active`、`fallback`（`unreachable` 为不可达成员）、`first_hop_only` |
| `regionState` | `auto`、`pinned`、`pending`（变更申请待批准） |
| `member.id` | 不透明字符串（对端实例 UUID，重启不变）；不得用数字对端编号 |
| `ipForwarding` | `on`、`off`、`not_needed`；仅桌面与服务器的完整节点给出 |
| `self.suggestedSubnets` | 完整节点自动发现的本机局域网网段，作为建议列出，用户确认后经 `mesh_advertise` 通告；`public` 为 `true` 的不可通告（R17）；仅完整节点给出 |

多源子网用 `advertisers` 的多项表示，`inUse` 标出使用中的一项。子网内手动命名的设备只存在客户端本机，不经内核。

### 1.2 内核 0.4 的字段

以下字段的名字与形态取自内核 `mesh-status.md`（AnixOps-core #384）；客户端按夹具实现，缺省时界面按「没有该信息」降级，不推断。
`links[]` 只在边界成员上给出，普通成员的快照没有 `links`，其他地区的状态改由 `regions[].reachable` 和汇总网段推出（见下）。

| 字段 | 形态 | 用途 |
|---|---|---|
| `subnets[].kind` | `lan`（缺省）、`host_group`、`external`、`summary`；未知按 `lan` | 子网类型标记 |
| `subnets[].hostGroup` | `{ "gateway": 设备实例 id, "backupGateway": 设备实例 id 或 null }`，仅 `host_group`；取自配置 `host_groups`。设备实例 id 与成员 `id` 不是同一命名空间（成员 `id` 只在对端一次运行内稳定），界面不拿它查成员 | 「网关 X 通告的组地址段」，X 取 `advertisers` 中 `inUse` 的成员（备用网关只在主网关离线时通告）；`backupGateway` 只用于判断是否配置了备用网关（`view.mesh_subnets` 的 `hostGroup.hasBackup`） |
| `members[].vms[].cidr` | 所属组地址段；`vms` 来自面板下发的名单，挂在当前通告该组地址段的成员下 | 组地址段行展开列出虚拟机 |
| `subnets[].bridge`、`subnets[].name` | 桥接节点的设备实例 id（不查成员）；面板给出的名称（可缺省），仅 `external` | 「经 X 桥接」，X 取 `advertisers` 中 `inUse` 的成员 |
| `members[].bridgesExternal` | 布尔，缺省 `false`（顶层的 `externalBridge` 是另一个对象） | 「外部网络桥接」标记 |
| `self.regionRequest` | `null` 或 `{ "id", "region", "state": "pending" \| "rejected", "reason", "rejectReason" }`；批准后为 `null`。`rejected` 与撤回只在内核 `features` 列出 `mesh_region_request_state` 时出现 | 待批准的目标地区、已拒绝及管理者原因 |
| `self.regionSuggestion` | `null` 或 `{ "region", "currentMedianMs", "suggestedMedianMs", "since" }`（中位 RTT） | 迁区建议 |
| `self.regionState` | `auto`、`pinned`、`pending`；可能另有 `migrating`、`measuring`、`unassigned`，一律按 `other` | 地区行 |
| `self.regionBasis` | `{ "border", "latencyMs" }`，可能另加 `kind` | 归属依据 |
| `self.backbone` | `null` 或 `{ "state": "ok" \| "partial" \| "down" \| "unavailable", "linksUp", "linksTotal", "failure" }`，仅边界成员 | 本机页「骨干」行 |
| `regions[]` | `{ "code", "name", "local" }`（`name` 内核恒为空串，共用层的 `regionName` 因此给出代码，窗口按代码本地化默认四个地区），另有可选的 `prefixes[]`、`borders[]`（本地区边界成员 id）、`remoteBorders[]`、`reachable`（布尔） | 其他地区的可达状态（没有 `links` 时） |
| `links[]` | `{ "from", "to", "via", "borders", "latencyMs", "loss", "state", "reason" }`，另有 `localBorder`、`remoteBorder`；仅边界成员给出 | 其他地区的状态、出口边界成员、绕行 |
| `mesh_withdraw_region_request` | 命令，参数 `network`；需 `mesh_region_request_state` | 「撤回申请」 |

其他地区的摘要行（`view.mesh_members` 的 `groups[].summary`）按以下顺序取值：

- 有 `links[]` 中本地区与它之间的一项：`ok` 为可达，`detour` 为已绕行，`down` 为中断；出口边界成员取 `localBorder`，没有则取 `borders`
  中属于本地区的第一个，再没有则取其汇总网段中 `inUse` 的通告者；延迟、丢包、绕行地区取自该项。
- 没有 `links[]`（普通成员）：`regions[].reachable` 为 `false` 是中断、`true` 是可达；该字段缺省时，汇总网段全部不可达为中断，否则可达；
  延迟取汇总网段中最低的，出口边界成员取汇总网段 `inUse` 的通告者，没有绕行与丢包。
- 三者都没有的地区不出现摘要行。
- 汇总网段为 `kind` 为 `summary` 的子网，按其 `region` 归入对应地区的摘要行。

连接 `cross_region` 保留，内核 0.4 不给出；界面照旧处理。

## 控制

| 命令 | 参数 | 版本 |
|---|---|---|
| `mesh_status` | 无 | 1.1 |
| `mesh_join` / `mesh_leave` | `network` | 1.1 |
| `mesh_save_network` | 网络配置（内核 `type: mesh` 的 `config_version: 1` 结构，`network.name` 即网络 id；可选 `node.hostname`、`node.mtu`、`node.relay`、`routing.system_routes`；密钥由钥匙串注入） | 1.1 |
| `mesh_remove_network` | `network` | 1.1 |
| `mesh_set_dns` | `enabled`、`suffix`；给出 `network` 时只作用于该网络，并同时写入该网络保存的配置 `dns`（`client-core` 的 `backend/mesh/dns.rs`，写入失败返回 `dns_not_saved`、`dns_not_restored`） | 1.1 |
| `mesh_set_subnet_route` | `cidr`、`route`（`local` \| `mesh`）；写入本机覆盖设置，不改网络配置 | 1.1 |
| `mesh_set_relay` / `mesh_set_host_mode` | `enabled`（仅完整节点） | 1.2 |
| `mesh_advertise` / `mesh_withdraw` | `cidr`（仅完整节点） | 1.2 |
| `mesh_request_region` | `region`、可省的 `reason`（交由网络管理者批准） | 1.2 |
| `mesh_withdraw_region_request` | `network`（撤回待批准或已拒绝的申请；需内核 `features` 列出 `mesh_region_request_state`） | 1.2 |
| `mesh_set_policy` | `policy` | 1.3 |
| `mesh_set_paths` | `paths`（与内核 `routing.paths` 同结构） | 1.3 |
| `mesh_join_credential` | 一次性入网凭据（个人电脑） | 1.3 |

命令失败时返回 `{ "ok": false, "error": { "code": …, "detail": … } }`，`code` 为 `unsupported`、`invalid_argument`、`not_found`、`not_allowed` 或上文的某个失败原因；界面按「错误」状态写明原因和下一步。

各平台的通道（命令名在三条通道上相同，未编进组网时返回 `unsupported`）：

- iOS、macOS：组网与代理共用一个 VPN 和一个引擎实例，命令走现有的 `networkcore_ios_runtime_control`，
  请求体 `{ "cmd": "mesh_status", … }`；`networkcore_ios_feature_set_version` 为 8，与是否带组网无关；组网是否可用问引擎（`capabilities.mesh`，见发布闸门）。
  App 经 NetworkExtension 消息转发。
- Android：JNI 桥转到 `client-core` 的同名命令。
- Windows、Linux：窗口经 `client-ipc` 帧发同名命令到后台服务。

## 保存的网络与配置

网络配置（含 `network.secret`）由客户端保存，引擎每次启动时随配置下发；运行中的增删与加入退出同时直接发给引擎，不重启。
同一设备同时只加入一个网络，加入一个即退出其他网络。

- 配置写法：每个已加入的网络是 `routing.outbounds` 的一项，值为 `{"type":"mesh", …config_version 1 配置}`。
  键只含 `[A-Za-z0-9._-]`：名称本身合规时为 `mesh-<名称>`，否则为 `mesh-x` 加名称 UTF-8 字节的十六进制，
  各平台相同。规则不必提到它们：引擎把各网络的 `tunnel.routes` 先于规则送入对应出站（R23）。
  配置只有单个出站时，改写为路由表：该出站为 `node`，`rules` 为 `["FINAL,node"]`，`global` 为 `node`。
  引擎不接受带组网出站的配置时（未编进组网），照常不带组网启动，并记入日志或诊断。
- 路径与选路策略的修改会持久化：内核只在内存里保留 `mesh_set_paths`、`mesh_set_policy` 的结果，引擎一停就丢，而每次启动都把已保存的配置
  （含 `routing.paths`、`routing.policy`）注入配置。所以修改生效后，把发给引擎的同一份 `routing.paths` / `routing.policy` 写回该网络的已保存配置。
  桌面与 Android 在 client-core 的 `runtime_control` 里统一处理（`mesh::save_routing`）：先发给引擎，引擎拒绝则不保存；再写文件，
  写失败时把文件里原有的路径与选路方式发回引擎，并回答 `{ "ok": false, "error": { "code": "routing_not_saved", "detail": … } }`；
  撤销也被引擎拒绝（或没有回答）时回答 `routing_not_restored`：引擎在本次运行中保留新值，已保存的是旧值，重启后用旧值；
  没有引擎在运行时（本机既没有隧道也没有组网专用引擎）只改文件。未保存的网络（来自配置文件）返回 `mesh.not_found`，不改任何东西。iOS、macOS 由 App 在
  `MeshModel` 里做同样的事（`MeshNetworkLibrary.setRouting`，随后 `applyMeshNetworks` 写入隧道配置），失败时同样撤销。
- iOS、macOS：App 设置保存不含密钥的配置，密钥在共享钥匙串（账户 `mesh-network.<名称>`）；
  每个网络另有各自的安全模式静态私钥（`node.private_key`）：由网络扩展用系统随机数生成 32 字节，以标准 base64（带填充）
  保存在扩展专用的钥匙串访问组 `networkcore.tunnel-private`（账户 `mesh-network-key.<名称>`，不与主 App 共享；macOS 系统扩展使用系统钥匙串，
  失败时退为扩展数据容器内仅 root 可读的文件，遵循 core#406）。主 App 不生成、不读取、不持有私钥，只读引擎快照里的公钥。
  扩展在启动组网和处理 `mesh_save_network` 时读取，没有则生成，读取出错或已存的值不合法时报错、不重新生成；
  App 随 `mesh_save_network` 发出的配置不含 `node.private_key`，由扩展注入。网络被移除时，扩展在收到 `mesh_remove_network` 或下次启动时
  （隧道配置的 `networkcore.mesh-saved-names` 列出全部已保存网络）删除不再保存的网络的私钥；App 只清理旧版本留在共享钥匙串（账户 `mesh-network-key.<名称>`）的副本。
  旧版本存入共享钥匙串的私钥，由扩展首次启动时迁入专用访问组并删除共享副本，面板已登记的公钥保持有效。
  设备实例 id（`node.instance_id`，`^[0-9A-Za-z][0-9A-Za-z-]{0,63}$`）同样由扩展在首次使用组网时生成（小写 UUID v4）、
  保存在同一专用存储（账户 `mesh-instance-id`），各网络的配置使用同一个值；已存的值不合法时报错、不替换。
  隧道配置的 `networkcore.mesh-networks` 只带已加入的网络，扩展启动时补上密钥。
- iOS、macOS 只开组网：代理断开而有网络已加入时，隧道配置标记 `networkcore.mesh-only`，VPN 重启为只带组网出站的配置
  （`rules` 为 `["FINAL,DIRECT"]`，`mode` 为 `rule`，不需要节点密钥）；`includedRoutes` 只放 `tunnel.routes`，
  内网域名开启时 DNS 只对 `tunnel.dns.matchDomains` 生效。扩展每 2 秒读一次 `mesh_status`，`routesVersion` 变化时重新应用，
  间隔至少 1 秒。代理连上时去掉标记并重启；退出最后一个网络时关闭 VPN。入口在 `MeshSupport.available`（发布门打开且引擎回答 `capabilities.mesh` 为 `true`）时显示。
  Apple 扩展串行提交初始系统设置和组网路由更新。每次启动有独立标识；只有当前启动的成功回调可更新已应用的路由快照。
  停止时作废旧请求；若系统尚未完成已提交的请求，下一次启动等其回调之后才提交设置。系统回调仅确认设置结果，包的路由代际及受管前缀保护还需要独立的数据面交接。
  提供程序始终只在包流上挂起一次读取。运行时成功启动后才接收数据，退出时先切断并排空正在派发的包，再停止运行时。
  旧读取回调返回的包会被丢弃，新的读取在该回调返回后才发起。
- Android 只开组网：代理断开（或连接失败、Wi-Fi 规则断开）而有网络已加入时，`client-core` 不关 VPN，改为以只带组网的接口
  重新打开（地址与 MTU 同代理，起初没有路由），再在该描述符上启动只带组网出站的引擎（`rules` 为 `["FINAL,DIRECT"]`），
  与代理引擎分开，连接状态仍为未连接。每 2 秒读一次 `mesh_status`，接口所需的路由或 DNS 变化时重新打开接口，间隔至少 1 秒；
  新描述符在运行中的引擎下替换旧的，组网连接不断。内网域名开启时 DNS 服务器为隧道地址并加主机路由；Android 的 VPN
  没有按后缀的 DNS，此时所有域名由引擎解析，内网后缀走组网。代理连上时停掉只开组网的引擎，接口按代理重新打开；
  退出最后一个网络时关闭 VPN。未运行引擎时 `mesh_status` 由保存的网络作答（加入的网络，否则第一个，无成员），
  入口照常显示；引擎是否支持组网由能否接受只开组网的配置判断。断开时加入网络先取得 VPN 授权。
- Windows 只开组网：代理断开而有网络已加入时，由后台服务（`apps/windows-service`，LocalSystem，TUN 代理也在其中创建 Wintun 网卡）在
  自己的虚拟网卡上启动只带组网出站的引擎（与代理共用固定 GUID，两者不同时运行）。窗口只经 IPC 发 `save_mesh_network`、
  `mesh_network_form`、`edit_mesh_network`、`set_mesh_joined`、`remove_mesh_network` 与 `mesh_status*`，不碰网卡。流程在 `client-core`：
  - 谁决定：`Platform::mesh_only_host()`（`MeshOnlyHost`：`None`、`SystemVpn`、`OwnAdapter`）。安卓为 `SystemVpn`（沿用系统 VPN 的流程），
    Windows 服务的平台（`client-service` 的 `WindowPlatform`）显式返回 `OwnAdapter`（核心自己建网卡，`has_system_vpn()` 仍为假：Wi-Fi 规则、诊断报告等只认系统 VPN），
    `Platform` 的默认值与其他系统为 `None`，所以单元测试里的平台不会建 Wintun 网卡。
    是否运行由 `mesh_only::step(wants, running)` 判定：代理断开、本构建的引擎能跑组网且有已加入的网络时启动，否则停止。
  - 何时判定（`Client::settle_mesh` → `Backend::settle_mesh_only`，在同一次持锁内判定并启动）：保存、加入、退出、移除网络之后
    - Windows：启动前内核可能仍在删除上一个引擎的防火墙规则（负载高时超过 15 秒），启动要等这些删除完成（最多 30 秒）。该等待不在后端锁内：`settle_mesh_only` 在要启动且尚未等待时返回 `Settled::AwaitFirewall`，`Client::settle_mesh` 放开后端锁等待，再重新判定并启动（`mesh_only::settle_outside_lock`），等待期间窗口的状态请求照常应答。防火墙规则本身（含首次启动时对上次遗留规则的恢复）与网卡的创建、路由、名称解析规则同样是内核的慢调用（负载高时各需数十秒），也不在后端锁内：同一次放开锁的等待之后，`Client::await_mesh_firewall_removals` 执行 `settle_mesh_only` 预先备好的 `AdapterOpen`（`Drive::start`，设备、防火墙、路由、名称依次），随后在锁内的启动发现网卡已就绪（`MeshOnly::adapter_opened_ahead`），只把引擎放到网卡上，不再关闭重开（关闭会撤销刚加的规则，内核后台删除期间又拒绝重加）；没有等到启动（网络已退出、代理的 TUN 接手）时，第二次判定会把预开的网卡关掉（`release_unused_adapter`）。
    （立即，不等重试间隔）、代理断开或连接失败之后（立即）、服务启动与此后每 2 秒（监督线程 `mesh-host`，兼管引擎自行退出、
    代理引擎意外退出后的补启动）。连接进行中（`mesh_connecting`）和服务停止中（`mesh_ending`）不启动。服务停止的标记同时在后端锁内
    设置（`Backend::shutdown`）与读取（`Backend::settle_mesh_only` 把它交给 `mesh_only::settle`）：监督线程在检查之后才拿到锁时，
    不会在 `shutdown` 之后再启动引擎。已保存网络的读取（DPAPI 解封）按文件的修改时间与大小缓存（`mesh_only::JoinedCache`，不含密钥，
    保存、加入、退出、移除时失效），每 2 秒不再解封一次；读取暂时失败时保持现状（不停运行中的引擎、不放下防火墙规则，只记一次日志）。
  - 配置：`mesh::only_profile`（只含已加入网络的 `mesh-*` 出站，`rules` 为 `["FINAL,DIRECT"]`，不需要节点密钥），经
    `mesh::start_envelope` 写入 `allow_mesh`（发布门），启动入口 `MeshOnly::start`；与代理引擎的差别只在网卡设置
    （`tun_windows::mesh_only_settings`：路由列表为空而非捕获路由，不向系统登记 DNS，不拦截外部 DNS，不要求有物理默认路由，
    因为服务在开机时网络可能尚未就绪）。仅组网（没有本地代理）时，引擎的套接字按网络变化跟随物理网卡（`physical_interface_handle`），没有物理出口时不绑定；本地代理在旁时不绑定，见「共存时的套接字绑定」；
    网络变化与唤醒时与代理引擎一样发 `reset_network`。
  - 不支持共存时，代理连接由 `Backend::start` 先停止仅组网引擎。TUN 模式的代理引擎承载已加入的网络并接手同一 GUID 的网卡；
    本地代理模式下，已加入网络的 `mesh_status` 返回带 `paused_local_proxy` 的占位快照，其余 `mesh_*` 返回 `unsupported`。
    代理断开后由 `settle_mesh` 接回。支持共存的本地代理按「桌面代理与组网共存」交接，Linux 见下文「Linux 共存」，Windows 见「Windows 共存」。服务停止时 `Client::shutdown` 先停全部引擎（规则先删，网卡随引擎移除），
    再放下防火墙守卫并最多等 10 秒。服务崩溃时网卡随进程移除，名称解析规则与防火墙规则的残留由下次启动前的 `clear_leftovers`、
    `recover_mesh_host` 清理，卸载（`--purge`）同样清理。
  - 启动失败或引擎自行退出：停掉残留，按 5、10、20、40 秒、之后每 60 秒重试（`mesh_only::StartRetry`）。启动成功**不**清零：引擎崩溃循环
    （启动后几秒就退出）会继续拉长等待，不会每 5 秒建删一次网卡；只有引擎稳定运行满 60 秒（`STABLE_AFTER`）、用户操作（保存、加入、退出、移除，
    即 `force`）或没有要启动的网络（未加入网络、代理连上）时清零；
    重试期间离线快照中已加入的网络为 `failed`，`failure.code` 为 `permission_denied`（系统错误码拒绝访问）或 `other`
    （不按错误文本猜测；无 `tun_in_use`：服务是网卡的唯一持有者）。
  - 代理引擎（TUN 模式）自行退出后接手：它的网卡（同一 GUID）和捕获路由 `0/1`、`128/1` 仍在，`settle_mesh_only` 在启动前先完整停止这个已结束的
    引擎（`Engine::release_dead_tunnel`，不改变用户的 TUN 模式选择），网卡和路由释放后才建只开组网的网卡。
  网卡起初没有路由，每 2 秒读一次 `mesh_status`，只在路由**集合**变化时差量替换（`MeshOnly::adapter_work` 算出方案，适配器控制器下发）：两边先规范化（主机位清零，
  `10.144.144.5/24` 即 `10.144.144.0/24`）、排序、去重，网卡内部的顺序与引擎的顺序不同、列表里有重复项都不算变化，不会每 2 秒重复下发和写日志。
  只有完整落在私有范围（10/8、172.16/12、192.168/16、100.64/10、fc00::/7，与反向区共用 `mesh_dns::private_prefix`）内的路由上网卡：
  默认路由及其两半、更宽的网段、公网网段、本机局域网网段一律不上，写一条日志（只在集合变化时）；唯一的例外是引擎自己的隧道 DNS 地址
  （`198.18.0.2`、`fd00::53`）的主机路由。DNS 服务器同样限于私有地址和隧道自己的 DNS 地址（`mesh_dns::dns_server_allowed`），公网地址的
  DNS 服务器不写规则也不加主机路由，否则本机所有用户发往该地址的流量会进组网。路由下发失败（引擎不答复、某条路由加不上）只在错误变化时记一次
  日志，之后按 5、10、20、40、60 秒的间隔重试（`mesh_only::ErrorBackoff`）。每一轮先下发路由，再写名称解析规则（首个查询能走到解析服务器）。网卡不向系统登记 DNS，也不拦截外部 DNS；内网域名开启时，每个 `tunnel.dns.matchDomains` 后缀以名称解析策略表（NRPT）规则指向
  `tunnel.dns.servers`（IPv4 地址在前；规则注释固定为 `AnixOps Net mesh`，其余域名仍用本机 DNS），引擎停止时删除。
  规则对整机所有用户和程序生效，因此：
  - 后缀须至少两段且以 `internal` 结尾（如 `mesh.internal`、`eu.mesh.internal`），并符合 core#370：ASCII 标签
    （允许 Punycode `xn--`），每段 1–63 字节且不以连字符开头或结尾，全长不超过 172 字节，只去掉末尾一个点，前导点、
    空标签和多个末尾点均拒绝；单段名、公共后缀、`local`、`arpa` 及根一律不写规则，被拒的后缀写入日志并在组网页提示
    （与内核侧 F-03 的限制一致）。
  - 反向解析区（`*.in-addr.arpa`、`*.ip6.arpa`）只取 `tunnel.dns.matchDomains` 中由内核给出的（core#375：内核取网络
    地址范围与内网白名单的交集，按标签边界展开），同样指向组网 DNS；客户端不自行推导。客户端只接受 `in-addr.arpa` 下
    1–4 段 0–255 的十进制标签、`ip6.arpa` 下 2–32 段单个十六进制标签，`arpa`、`in-addr.arpa`、`ip6.arpa` 本身及更宽的区
    一律拒绝并写入日志。此外，区须整个落在内网白名单（intranet-mesh §15.4：IPv4 10.0.0.0/8、172.16.0.0/12、
    192.168.0.0/16、100.64.0.0/10，IPv6 fc00::/7）之内：标签倒序即前缀，前缀长度不短于白名单范围且前导位一致，
    如 `16.172.in-addr.arpa`、`c.f.ip6.arpa`、`d.f.ip6.arpa` 接受，`172.in-addr.arpa`（比 172.16/12 更宽）、`15.172.in-addr.arpa`、
    `b.f.ip6.arpa`、`e.f.ip6.arpa` 拒绝，作为纵深防御，防止公网地址的反向查询被指向组网 DNS。
  - 同一地区只写主机名：本机所在地区的后缀（`self.domain` 去掉主机名，如 `eu.mesh.internal`）设为组网网卡的连接后缀，
    Windows 对单段名称追加该后缀后按规则解析；组策略下发了全局后缀搜索列表时，连接后缀不生效。连接后缀按网卡 GUID
    保存，网卡不存在时也保留；删除规则时同时按固定 GUID 清除注册表中的这项设置，崩溃后下次启动即清除，
    同一 GUID 的代理网卡不会继承。
  - 解析地址 IPv4 在前；只有 IPv6 解析地址而本机无法经 IPv6 到达时，组网页提示。
  - 每次写入或删除规则后清空 DNS 缓存。写入失败时按 5、10、20、40 秒、之后每 60 秒重试，组网页提示「内网域名暂不可用」。
  - 每次 PowerShell 调用都有硬超时并在超时后终止进程（`system_programs::run`）：写入 30 秒，删除 10 秒，按失败处理。周期性写入不在后端锁内：
    监督线程在锁内算出方案（`MeshOnly::adapter_work` 返回 `AdapterWork`），锁外由控制器先下发路由、再经宿主写规则（`AdapterWork::run`）；
    引擎停止或重启过（代次不同）时方案不再应用（`Drive::apply`）。适配器关闭时（引擎停止、TUN 接手）在网卡删除之前删除规则，这次删除在后端锁内，
    最长 10 秒。删除失败记为「可能有残留」（`leftovers_possible`），下一个引擎启动前由 `clear_leftovers` 清理。
  - 组策略下发了名称解析策略表规则时（`HKLM\SOFTWARE\Policies\Microsoft\Windows NT\DNSClient\DnsPolicyConfig`
    下有规则），本机规则被系统忽略，组网页提示由组策略管理。
  - 规则只由核心（服务，每台机器一个）改动：只开组网的引擎运行期间由它写入。崩溃残留（规则与按网卡 GUID 保存的连接后缀）由
    `mesh_dns::clear_leftovers` 在**任何**引擎（只开组网的，或 TUN 模式的代理引擎）在组网网卡上启动之前清理，在后端锁外执行：监督线程
    每一轮（服务启动后第一轮即是，不论是否加入了网络）、只开组网启动之前（有网络要启动时）、TUN 代理连接之前；组网网卡上已有引擎运行时不清理。
    一次清理失败后 30 秒内不再试，失败标记保留到清理成功为止。卸载（MSI `--purge`）时同样按注释删除。
  - PowerShell 以系统目录下的绝对路径启动，系统目录由 `GetSystemDirectoryW` 取得，不读环境变量。
  - CI 的 Windows Rust 任务（`windows`，步骤「Mesh name resolution rules on Windows」）以管理员身份实际写入并删除规则一次
    （`the_rules_are_written_and_removed_on_windows`，`--ignored`），核对只删除带本程序注释的规则、并清除按 GUID 保存的连接后缀。
  - 网卡 GUID `{4E3C5B8A-7D21-4F0B-9A6E-1C2D3E4F5A6B}` 抄自内核 `platform-windows` 的 `tun::ADAPTER_GUID`（内核未导出）；
    单元测试 `the_adapter_guid_is_the_kernels` 核对其各段，内核钉版（根 `Cargo.toml` 的 `rev`）每次升级时必须对照新的
    `tun.rs` 重新核对。
  - 同一时间只加入一个网络，所有后缀对应同一组解析地址；以后允许同时加入多个网络时，须改为按网络分别对应。
  网卡 GUID 全机唯一，由服务这一个进程持有，因此没有跨用户的网卡锁。窗口不负责重试：启动失败、引擎自行退出由服务按上面的间隔重试，
  网络变化时（保存、加入、退出、移除）立即重试。服务停止时显式停止该引擎并撤下网卡与路由；崩溃时网卡随进程移除，下次启动按同一 GUID 替换。
  CI（`windows-native` 任务的 `MeshOnlyTests`）经真实服务在代理关闭时保存并加入一个 `legacy` 网络（`managed` 网络在没有成员名单时暂缓，不贡献路由），
  核对只开组网的引擎运行、网卡 Up、网络的虚拟网段（`10.144.144.0/24`）出现在该网卡的路由里、没有默认路由或其两半，退出网络后网卡消失；
  失败时在消息里附服务的 `app.log` 最后 60 行和最后一次 `mesh_status` 答复。尚未覆盖：代理 TUN 连接后接管、服务停止清理、崩溃恢复。
  与 Tailscale 等其他组网软件长期共存（规范 §15.4）：网卡只添加引擎给出的精确前缀，不改默认路由，也不比 `mesh_only::carried_routes` 的私有范围更宽；
  离开网络或停止引擎时只撤销本客户端自己添加的路由（`tun.set_routes` 按自己记录的集合逐条精确删除，不按前缀匹配，网卡随引擎移除时路由一并消失）。
  - Linux 同样把固定的本机虚拟地址装到只开组网的 `anxmeshN` 上（与 Windows 对等，是用户可见的变化）：整理规则与 Windows 相同（`view.interface_addresses` 的 `host` 模式，/32、/128，仅私有白名单内的地址），集合变化才下发；删除失败的地址继续记在账上，下一轮重试；整组失败后不在每次读状态时重复尝试，隔 10 次读状态再试一次，集合变化时立即重试。仅用于只开组网的模式；代理 TUN 上的地址监视尚未加入。Linux 尚未提供 `mesh_state_dir`（传 `None`），所以自动地址在 Linux 上暂不可用，目前生效的只有固定地址。
  - Windows 把每个已加入网络的本机虚拟地址（`mesh_status` 的 `self.address`，内核给出的带前缀长度的形式只用来取地址）放到只开组网的网卡上（`WindowsTun::set_extra_addresses`，整组下发由内核对账，离开网络时为空组）：系统自己应答对本机虚拟地址的 ping，组网流量的源地址也正确。每次读状态时整理地址（`mesh_only::own_addresses`，建立在 `view.interface_addresses` 的 `host` 模式上：不论内核给出的前缀多长，一律以主机长度 /32（IPv4）、/128（IPv6）装到网卡上，不产生直连路由；装上的固定地址因此也是 /32、/128，且只收私有地址白名单内的地址，白名单之外的丢弃；内核自动取得的地址（`tunnel.addresses`）与固定地址同属一组，见「隧道网卡上的组网地址」），集合变化才下发；失败只记一条警告，不影响隧道。
  Windows 上在添加之前再核对一次：`engine_embedded::mesh_host::route_conflicts` 读取其他网卡的路由与地址网段（隧道自身网卡由 `claim_own_interface` 登记后排除），
  与之重叠的路由不添加，日志写明网卡与网段（`routes kept off the adapter`），组网页的子网行显示「与网卡 X 的路由 Y 重叠，保留本地，未经组网转发」
  （`view.mesh_subnets` 的 `overlapSource` 与标记 `foreign_overlap`）。引擎自己读取其他网卡的路由，已使成员通告的重叠子网保持 `route = local`；
  客户端这一步另外覆盖组网自己的虚拟网段，以及引擎的读取滞后于其他软件启动的时间。读取失败时不拦截，沿用引擎给出的路由。
  CI（`MeshCoexistTests`）用第二张 Wintun 网卡模拟 Tailscale（`Tailscale`，`100.76.1.2/32`，路由 `100.64.0.0/10`），同时加入一个网段空闲的网络和一个网段在
  `100.64.0.0/10` 内的网络，核对空闲网段只以精确前缀装在组网网卡上、重叠的不装且日志点名，加入与退出之后模拟网卡的地址、路由与默认路由都不变。
  尚未覆盖：成员通告的重叠子网（需要一个真实对端通告子网，CI 里没有）与 `overlapSource` 的端到端显示，由内核的单元测试与共享层的用例分别覆盖。
  已知缺口：组网页尚未显示 `network.local_dns` 的几条提示（名称解析规则写入失败、仅 IPv6 解析地址、组策略接管、入站防火墙未生效、后缀被拒、Linux 没有分域名解析）：
  服务已在 `mesh_status` 的 `network.local_dns` 里给出这些项（`mesh_only::with_local_issues`），共用界面（`client-view` 的 `view.mesh_notices`）与字符串表尚未读取它们。
  同样不可见的还有：被拒的 DNS 服务器与路由（只写日志）。
  不支持共存时，本地代理（非 TUN）模式下组网随代理连接而暂停，组网页现在说明原因：已加入网络的 `mesh_status` 答占位快照（`engineRunning: false`、`state` 仍为 `joining`，加入开关保持开启），
  `failure.code` 为 `paused_local_proxy`（`mesh_only::paused_status`；字符串 `mesh.failure.paused_local_proxy`：本地代理模式下组网已暂停，改用 TUN 模式可同时使用代理和组网）。
  没有已加入的网络时仍答 `unsupported`。代理与组网在本地代理模式下并存：Linux（「Linux 共存」）与 Windows（「Windows 共存」）已提供，本提示只留给没有共存宿主的客户端和没有 `mesh_local_proxy` 能力的旧引擎，正常状态下不再出现。
- Linux 共存（1.4，`docs/architecture/mesh-module.md#三种模式的切换`）：守护进程用内核的 `AdapterController` 驱动 `LinuxAdapterHost`（`mesh_adapter_linux`、`mesh_block`），
  `mesh_adapter_drive::Drive` 是守护进程对它的用法。
  - 模式：本地代理已连接且已加入网络时为 `Mode::LocalProxyMesh`（只开组网的引擎与代理引擎并存，代理流量不受影响；`mesh_*` 请求与 `mesh_status` 转给组网引擎，
    `Backend::mesh_beside_proxy`）；没有代理时为 `Mode::MeshOnly`；代理在 TUN 模式时只开组网的引擎停下，适配器切到 `Mode::Tun`，TUN 引擎起来后调用 `tun_took_over`。
    代理连上或断开只改模式，设备与引擎不动。
  - 启动顺序：控制器同步完成 open（宿主建 `anxmesh*` 设备）、防火墙、路由、名称；引擎在宿主已开好的设备上启动（`TunEngine::start_on_device`，`take_device` 交出描述符）。
    引擎的路由与名称（每两秒读一次 `mesh_status`）变化时交给 `controller.update`，不再由轮询线程直接写；`ip`、`resolvectl`、`nft` 在放开后端锁后执行。相同方案不重复写；
    本机已有同网段路由而被留出的路由每 30 秒再试一次；已在设备上的路由也每 30 秒（`RECHECK`）对照本机路由表一次（`LinuxAdapterHost::check_shadowed`，不改动适配器、不经控制器）：本机之后出现了与某条相等或落在其内的路由（如稍后连上的 VPN）时，该条保留，并与被留出的路由一起报 `route_overlap`；比它更宽的本机路由不报。写入失败只记一次日志，按 5、10、20、40、60 秒重试。没有名称可移除时不调用 `resolvectl`。
  - 失败：任何一步失败，控制器先对内部网段加阻断表（`inet anixops_net_mesh_block`，对所有接口 reject，不随设备移除），再关设备；引擎随即重启，成功后才撤销阻断。
    控制器把候选变更撤回并保持 `Ready` 时（例如新路由写入失败），`Drive` 自己对候选范围加阻断，直到下一次变更成功。这是客户端一侧的保护：内核的回滚回到上一个已确认的方案，首个方案失败时就是空方案，它不路由候选的范围，而控制器此时不加阻断，流向这些范围的流量会走默认路由；内核日后阻断回滚后未被覆盖的候选范围时，删除这段保护（`docs/compat-register.md`，测试 `a_change_the_controller_took_back_blocks_its_ranges_until_one_works`）。阻断不依赖设备，所以失败期间流向内部网段的流量被拒绝，不会走默认路由。
  - 停止：组网关闭、最后一个网络退出、守护进程退出调用 `shutdown`（撤销阻断）；引擎自行结束或适配器失败只停引擎并保留阻断。守护进程启动时若发现遗留的阻断表，
    用 `with_existing_block` 接管（第一轮计划先按表里的范围写路由，写成功才撤销）；组网已关闭则直接 `shutdown`。表里的范围读不出来时，以当前已保存且已加入的网络的范围（各网络 `node.address` 的网段，`mesh_adapter_drive::saved_scope`）接管；没有保存任何网络时范围为空，此时组网等于关闭，同样 `shutdown` 并删除该表。
  - 状态：`mesh_status` 的 `network.failure.code` 带控制器的固定故障码（`block_failed`、`route_failed`、`dns_failed`、`firewall_failed`、`permission_denied`、`adapter_unavailable`），
    字符串 `mesh.failure.<code>` 在 `client-strings`；能力 `mesh_local_proxy` 写入 `capabilities.mesh_features`，仅 Linux 守护进程声明。
    本地代理模式不再答 `paused_local_proxy`。
  - 没有 systemd-resolved：机器没有 `resolvectl`，或 systemd-resolved 的运行目录不存在时，没有可用的分域名解析，这是机器的能力而不是故障：`set_dns` 成功返回、不安装任何东西，控制器照常继续（不加阻断），
    `network.local_dns` 带 `split_dns_unavailable`（字符串 `mesh.notice.split_dns_unavailable`：本机没有可用的分域名解析，内部域名无法解析；内部网段的访问不受影响），不影响 `network.failure`。
    `resolvectl` 存在而写入失败仍是 `dns_failed`，属于故障，按上文处理。
  - 限制：nftables 不能匹配域名，内部域名后缀不被阻断（阻断期间内部 DNS 服务器在被阻断的范围内，解析自然失败）。
  - e2e（`linux-mesh-only-e2e.py`）：本地代理已连接时设备、路由、守卫不变且监听口应答；路由写入失败（同前缀同 metric 已经由 `anxtun*` 命名的设备路由，内核拒绝重复路由）时
    阻断表出现、到内部网段的 TCP 被 reset 且计数增加、移除冲突后阻断撤销；阻断存在时 `kill -9`，表留存，下次启动接管并在应用成功后撤销；组网关闭时遗留阻断在启动时被清除。
    CI 没有真实对端，成员 ping、TCP 与内部域名解析未覆盖。
- Windows 共存（1.4，`docs/architecture/mesh-module.md#三种模式的切换`，T11）：服务用与 Linux 相同的 `mesh_adapter_drive::Drive` 驱动 `WindowsAdapterHost`
  （`mesh_adapter_drive_windows::SharedWindowsHost` 是控制器与服务共用的那份宿主，所有调用经同一把锁）。
  - 接线：服务启动时 `Client::start_mesh_host` 调 `Backend::init_mesh_adapter`（`Adapter::system(saved)`）：读出上次遗留的 WFP 范围阻断（`find_leftover`，不清理）交给
    `AdapterController::with_existing_block`，读不出范围时以已保存且已加入网络的范围（`saved_scope`）接管，没有已加入的网络就不留阻断（立即撤销）。此后每次启动仅组网引擎
    （`MeshOnly::start_on_adapter`）都先经 `Drive::start`（建网卡、防火墙、路由、名称，失败则阻断范围并关网卡），再在宿主持有的网卡上启动引擎
    （`TunEngine::start_on_adapter`：引擎只借用网卡，停止引擎不删网卡，网卡在控制器 `close` 时删除）。监督线程 `mesh-host` 与 Linux 一样用 `Backend::mesh_adapter_work`
    在持锁时算出引擎要的路由与名称，放锁后交给 `AdapterWork::run`（组策略 PowerShell 慢，不占后端锁）。节点自己的虚拟地址（`apply_own_addresses`）经宿主放到同一张网卡。
    与本机其他网卡重叠的路由由宿主让出，页面的「与网卡 X 的路由 Y 重叠」说明经 `Snapshot.overlap_notes` 给出，不在状态读取时再读系统。
  - 交接：`Backend::start` 的 `make_way_for_proxy`：TUN 模式先停引擎并 `begin_tun`（阻断保留到 TUN 拿到路由后 `tun_took_over`），本地代理模式保留引擎并把适配器模式切到
    「本地代理加组网」（`set_local_proxy`），网卡、路由和防火墙不动，所以连接与断开代理、切换 TUN 再切回都不会让组网断开；没有共存宿主的客户端沿用「先停仅组网引擎」。
  - 状态：能力 `mesh_local_proxy` 写入 `capabilities.mesh_features`（服务与 Linux 守护进程相同）；控制器的固定故障码经 `with_adapter_fault` 成为 `network.failure`
    （`adapter_unavailable`、`firewall_failed`、`route_failed`、`dns_failed`、`block_failed`、`permission_denied`、`policy_override`），`policy_override` 同时作为 `network.local_dns` 的一项给出。
  - 卸载：MSI 的 `--purge`（`apps/windows-service/src/cleanup.rs`）调 `mesh_block_windows::remove_leftover` 删除 provider、sublayer 与全部过滤器（持久过滤器在服务停止后仍在，卸载不清理就永远没人撤）；
    升级不清理，新服务启动时接管。Linux 的 `.deb` 在 `remove` 时删除 `anixops_net_mesh_block` 表。
  - 阻断的删除与读取遍历全部 192 个键、跳过不存在的键（以前遇到第一个缺口就停，缺口之后的过滤器会留在系统里）。
  - 已知限制：阻断是自己 sublayer 里的阻断过滤器；别的程序在权重更高的 sublayer 里放的硬许可（清除后续过滤器动作权的许可）仍可放行到组网范围的流量，本程序读不到也不删别人的过滤器，只记录在此；
    与 Linux 一样，DNS 后缀不被阻断。
  - CI：`MeshLocalProxyTests`（Windows）：加入网络后连接本地代理，网卡索引、子网路由与节点自己的地址不变，对自己的组网地址 ping 通，页面没有 `paused_local_proxy` 且声明 `mesh_local_proxy`，经代理监听口取页面成功，
    切到 TUN 模式再切回、断开代理后组网仍在。Linux 的 `linux-mesh-only-e2e.py` 在同一场景里让代理经 SOCKS5 CONNECT 转发到本地回显服务。
    此外，`MeshLocalProxyTests` 在代理旁、TUN 阶段和切回之后都核对「接受直连」的本机条件：编辑表单读出的监听端口，防火墙规则组 `AnixOps Mesh` 里放行该端口的 TCP 与 UDP 入站和拦截其余入站的规则，范围阻断的过滤器不在，页面没有适配器、防火墙、路由、名称解析的故障码；TUN 阶段另核对组网子网路由与节点自己的地址仍在网卡上（该网卡同时带代理的路由，不再断言没有默认路由）。
    Linux 的 `linux-mesh-only-e2e.py` 在仅组网和代理旁两个阶段核对节点的监听端口在 TCP 与 UDP 上都有监听（成员据此不再显示「对方不接受直连」；成员一侧的显示需要第二个节点，列入人工补测）。
    范围阻断本身由 Windows Rust 任务的 `mesh_block_windows` 真实过滤器测试覆盖：被阻断的文档范围（IPv4、IPv6）连接立即以访问错误失败，系统的过滤器列表里有它，第二个读取者把它当作上次遗留的阻断读出，撤销后连接恢复，列表里不再有它。
    CI 没有第二个节点：ping 成员、到成员的 TCP 与内部域名解析尚未覆盖，列入 `docs/manual-intervention.md` 的人工补测。
- Windows 防火墙（需求 R5）：核心的引擎（TUN 模式的代理引擎或只开组网的引擎，由监督线程按 `Backend::mesh_adapter_up` 同步）运行已加入的网络期间，对每个网络持有内核
  `platform_windows::mesh_host` 的防火墙守卫：放行该网络 `node.listen` 各端口的入站（TCP 与 UDP；条目没有 `port` 时为内核默认的 11010，与引擎一致；
  没有写 `node.listen` 的网络，内核的 `listen` 为空，引擎不监听，因此没有端口可放行，也不添加规则；桌面保存或加入网络时由 `mesh::default_listen` 补默认监听，见「默认监听」），并拦截经组网网卡
  （`AnixOps Net`）到达本程序的入站流量，使组网成员够不到窗口的其他服务（代理监听、控制端口）。网络退出、被移除或引擎停止时
  放下守卫，由内核在后台线程删除规则；服务停止时（两个引擎都停止之后）最多等待 10 秒让删除完成，超时写入警告日志，残留规则由下次启动的
  `recover_mesh_host` 清理（卸载 `--purge` 同样调用）。同一主机上只有一个进程可持有此类改动：另一进程（组网节点服务）已持有时，
  客户端不添加规则，记录一次日志，并在组网页提示「入站保护未生效」（`network.local_dns` 的 `inbound_unprotected`，持有者在时 detail 为 `busy`；规则添加失败包括 `AlreadyExists` 同样提示）；每次更新都重新尝试恢复，只开组网的引擎的路由监视与代理引擎的恢复监视器也约每 30 秒同步一次，持有者退出后自动补上规则。服务停止时先停止全部引擎再放下守卫并等待删除；会话结束时不放下守卫也不等待（进程随会话结束，规则由下次启动恢复，期间组网网卡的拦截规则仍然生效）。完整卸载时 `--purge` 由清理程序移除这些主机改动（NRPT 规则与防火墙规则）。非 TUN 模式的代理引擎没有组网网卡，不添加规则。客户端尚未通告子网，因此不开转发、不做地址转换（NAT）；规则一律由内核写入，不使用 `netsh`。
- Linux 只开组网：代理断开而有网络已加入时，由后台守护进程（`apps/linux-daemon`，`anixops-netd`，systemd 单元以 root 运行，只留
  `CAP_NET_ADMIN`、`CAP_NET_RAW`、`CAP_NET_BIND_SERVICE`）在自己创建的 TUN 设备 `anxmeshN` 上启动只带组网出站的引擎。窗口（`apps/linux-native`）
  只经 Unix 套接字发 `mesh_network_form`、`edit_mesh_network`、`save_mesh_network`、`set_mesh_joined`、`remove_mesh_network` 与 `mesh_status*`，不碰设备、路由和 DNS，也不需要 polkit
  授权；界面没有改动：未运行时的占位快照、`failed` 与 `failure.code` 沿用共用投影（`engineRunning: false`、「组网未运行」）。
  此前 `mesh_changed` 在 `!has_system_vpn()` 时直接返回，而只有安卓覆盖 `has_system_vpn`，Linux 的 `open_mesh_only` 是死代码：
  保存的网络在代理关闭时永远显示占位的「正在加入」。现已删除这条死路径，改走与 Windows 相同的流程（`Platform::mesh_only_host()` 为
  `OwnAdapter`，`client-service` 的 `WindowPlatform` 在 Linux 上同样返回它；是否运行仍由 `mesh_only::settle` 判定，保存、加入、退出、移除之后
  立即判定，监督线程 `mesh-host` 每 2 秒判定一次并按 5、10、20、40、60 秒退避重试，页面显示 `failed`）。
  - 设备（`backend::mesh_device`，TUN 引擎是 `backend::tun::TunEngine::start_on_device`）：打开 `/dev/net/tun`，`TUNSETIFF` 创建非持久设备
    （名称 `anxmesh%d`），`ip` 设 MTU 1500、`198.18.0.1/32`（IPv6 `fd00:4e43::1/128`，失败不影响）并启动；起初没有路由。描述符归引擎，**不是**
    `tun::attach` 保存的那一个，所以代理的 TUN 模式和本地代理模式（`tun::attached()`）看不到它。引擎停止时关闭描述符，设备、路由、
    systemd-resolved 的链路设置随之消失；守护进程崩溃或被杀时同样（描述符随进程关闭）。设备创建失败按系统错误码给出
    `permission_denied`（`EPERM`、`EACCES`：守护进程没有 `CAP_NET_ADMIN`）或 `other`（没有 `/dev/net/tun`、`ip` 不在等），不按文本猜。
  - 路由：监督线程每 2 秒读一次引擎的 `mesh_status`，路由集合变化时差量下发（`ip route add` / `del`，先加后删）。进入设备的与 Windows 同一套规则
    （`mesh_only::carried_routes`）：只有完整落在私有范围内的路由，加上引擎自己的隧道 DNS（`198.18.0.2`）的主机路由；默认路由及其两半、更宽的网段、
    公网网段一律不上，写日志。路由一律带固定的高 metric 2000（IPv4 与 IPv6），所以即使与本机已有路由同前缀也排在后面，不会抢走本机局域网的流量；另外每次下发前读本机路由表，凡与非 `anxmesh*` 的已有路由相等或重叠的携带路由一律跳过、写日志，并在 `network.local_dns` 报 `route_overlap`（可见，不静默）。某条 `ip route add` 失败不会中止其余路由与删除，失败的按退避重试；设备没有 IPv6 时省略 IPv6 路由。重叠在每次下发时判定，被跳过的路由每 30 秒（`RETRY_LEFT_OUT`）重新判定一次：本机那条路由消失后自动补上，仍重叠则继续跳过。已在设备上的路由也每 30 秒对照本机路由表一次：本机之后出现了与某条相等或落在其内的路由（如稍后连上的 VPN）时，该条保留（本机路由 metric 更低，覆盖的网段走本机），但同样报 `route_overlap`；比它更宽的本机路由不影响（更具体者优先），不报。期望路由缩小时，已不再需要的重叠/无 IPv6 记录随之清除，不再报告已不存在的网段。重新启动引擎时全部状态从零开始（含已记录的重叠日志）。
  - 重新加入：内核的组网引擎是进程内唯一的一个，运行时撤销了的网络，换新的运行时后仍记为已退出（「配置再次载入不会加入用户退出的网络」）。退出后、引擎停止期间再加入，只改保存的状态，不会向引擎发命令，新引擎于是显示 `not_joined` 且没有路由。所以每次启动只开组网的引擎后，对每个保存为已加入的网络发一次 `mesh_join`（`mesh::join_saved`，已在运行的网络忽略它），被拒绝的写日志。这段逻辑是共用的，Windows 的只开组网路径同样受影响并同样修复。Apple 的扩展同样处理：系统扩展进程在隧道会话之间常驻（macOS），iOS 上扩展通常随停止退出但不保证，所以代理启动与只开组网两条路径在每次运行时启动成功后，都对启动配置里已加入的网络各发一次 `mesh_join`（后台执行，不拖慢启动；仅在引擎报告支持组网时发送，被拒绝只写诊断日志，不使启动失败）。
  - 内网域名：Linux 只支持 systemd-resolved。每个 `tunnel.dns.matchDomains` 后缀与反向区（同样的 `mesh_dns::plan`：至少两段且以 `internal` 结尾、
    反向区限于私有范围）作为设备链路的路由域（`~mesh.internal`、`~144.144.10.in-addr.arpa`），本区后缀作为搜索域，服务器为 `tunnel.dns.servers`；
    调用顺序为 `default-route no`、`llmnr no`、`mdns no`、`domain`、`dns`、`flush-caches`：先关默认路由再写域名与服务器，不存在查询泄漏窗口；任一步失败即 `resolvectl revert <dev>`，不留半成品。写入前后核对设备 ifindex，设备已被替换则放弃，避免把陈旧结果写到新设备上。其余域名仍走本机原有 DNS。链路不是默认路由，所以不改本机任何其他域名的解析。
    没有 `resolvectl`、systemd-resolved 没运行或调用被拒时，写入失败，组网页的 `network.local_dns` 带 `write_failed`，按 5、10、20、40、60 秒重试；
    不静默忽略。`resolvectl` 以绝对路径（`/usr/sbin`、`/sbin`、`/usr/bin`、`/bin`）启动，环境清空只留 `LC_ALL=C`，每次调用有超时并在超时后终止。
    设备删除时链路设置随之消失，所以没有 Windows 那样的残留清理。
  - 入站防火墙：设备启动后用 `nft -f -` 建 nftables 表 `inet anixops_net_mesh`（input 与 forward，优先级 -10）：从 `anxmesh*` 进来的包，除本机发出请求的回应
    （`ct state established,related`）外一律丢弃，经设备转发的包也丢弃，所以组网成员够不到守护进程的控制端口和本机其他服务（与 Windows 防火墙守卫等价）。
    引擎停止时删表；守护进程启动时（任何引擎启动之前）删除上次崩溃遗留的表，卸载不需要额外清理。守卫在创建设备**之前**建立（设备出现时已受保护），设备启动失败则撤销；已存在 `anxmesh*` 设备时不清理遗留表。规则以 `counter drop` 计数。`.deb` 声明 `Depends: nftables, iproute2`。没有 `nft` 或建表失败时不阻止组网，写日志，
    `network.local_dns` 带 `inbound_unprotected`（`detail` 为 `guard`）。
  - 范围阻断与本地代理共存的宿主（共存 C3b，内核 `mesh_coexist`，见内核 `mesh-module.md`「范围阻断」；`backend::mesh_block`、`backend::mesh_adapter_linux`）：
    `LinuxAdapterHost` 实现 `AdapterHost`，由 `AdapterController` 驱动。`open` 创建 `anxmesh*` 设备，`apply_firewall` 装上面的入站守卫，`set_routes`、`set_dns` 沿用
    差量路由（固定 metric、与本机重叠的路由不上，记为「已让出」而不是故障）和链路级分域 DNS；`close` 只移除设备、路由、链路 DNS 和守卫，**不**撤销范围阻断。
    阻断是独立的 nftables 表 `inet anixops_net_mesh_block`（不与 `anixops_net_mesh`、`anixops_net_tun` 共用，设备或守卫删除时它留着）：output 与 forward 钩子（优先级 -20），
    发往组网各前缀（IPv4、IPv6 各一个区间集合）的包在所有接口上立即拒绝（TCP 回 RST，其余回 ICMP admin-prohibited，快速失败而不是超时）。`block_scope` 把新范围与已阻断的范围取并集，
    用同一个 `nft -f -` 事务（`add table`、`delete table`、重新定义）整表替换，所以扩大范围时没有空窗（共存 C3a 审计 L2）；事务失败时旧表原样保留。`unblock_scope` 删表，表不存在视为成功。
    范围的取值只有前缀；nftables 无法按名字匹配，所以 DNS 后缀不在这张表里阻断（组网 DNS 服务器位于范围内，阻断期间不可达，后缀对应的链路域随设备移除）。
    守护进程启动时**不**清理这张表：`find_leftover` 用 `nft -j list table` 读出上次遗留的范围，交给 `AdapterController::with_existing_block`，只按常规规则撤销（应用成功、`tun_took_over`、用户停止组网）；
    表存在但读不出范围时按「已阻断、范围为空」接管，下一次 `block_scope` 以新范围整表替换。权限不足（`Operation not permitted`）返回 `permission_denied`，其余失败为 `block_failed`。
    设备、守卫、路由、DNS 各步失败分别对应 `adapter_unavailable`（建卡，`permission_denied` 按系统错误码）、`firewall_failed`、`route_failed`、`dns_failed`。
  - 组网虚拟地址（1.4.0，`backend::mesh_device`、`backend::mesh_adapter_linux`，规则见「隧道网卡上的组网地址」）：只开组网（含本地代理在旁）时，`mesh-host` 线程每轮把引擎的 `tunnel.addresses` 与各已加入网络的 `self.address`、`self.addressV6` 经 `mesh_only::own_addresses`（`host` 模式）整理成期望集合，交给 `LinuxAdapterHost::set_addresses`：与设备现带的差用 `ip addr add` / `ip addr del` 装上或撤下（主机长度 /32、/128，不产生直连路由；已在或已不在不算失败；设备没有 IPv6 时 IPv6 地址不装，不算故障），集合不变不调用 `ip`，失败的集合在变化之前不再试，只记一条警告（`adapter_unavailable`，权限被拒为 `permission_denied`），不影响路由和隧道。应答没有 `tunnel` 或另一个网络的应答读不出时本轮不动地址，一次失败的轮询不会撤掉地址。新设备不带任何地址，换设备后重新装。只有 `mesh_device::host_address` 认可的文本才会到 `ip`：规范写法的私有范围主机地址（`/32`、`/128`），不是设备自己的隧道地址（`198.18.0.1`、`fd00:4e43::1`）；不合格的一律拒绝，不执行。`ip` 在后端锁放开之后运行（`AdapterWork::run_addresses`）。
  - 代理 TUN（`anxtun*`）的地址命令（`tun_helper::set_addresses`，1.4.0 只提供命令，尚无监视调用它，完整代理隧道不新增地址处理，见「隧道网卡上的组网地址」「范围」）：守护进程（root）直接执行，其余经 `pkexec` 运行同一程序的 `--tun-helper addresses <设备> (add=<地址>|del=<地址>)...`。助手以 root 运行，所以输入逐项严格校验后才执行：设备名只能是 `anxtun` 加一到四位数字且现在存在；每项必须以 `add=` 或 `del=` 开头，地址同样只收 `mesh_device::host_address` 认可的写法；至少一项、至多 32 项；任何一项不合格，整条命令拒绝。应用侧在不合格时不启动助手（不弹出密码框）。
  - Windows 的宿主（共存 C3b，`backend::mesh_adapter_windows`、`backend::mesh_block_windows`）：`WindowsAdapterHost` 同样实现 `AdapterHost`。`open` 建只开组网用的 Wintun 适配器
    （`mesh_only_settings`，登记为本程序自己的接口，路由不会被读成别家软件的），`apply_firewall` 沿用 Windows 防火墙规则（`mesh_firewall`，端口取自已加入的网络），`set_routes` 用 `WindowsTun::set_routes` 差量设置，
    与其他适配器重叠的范围让出（记为「已让出」，不是故障），`set_dns` 写 NRPT 分域规则，组策略覆盖时答 `policy_override`；`close` 先撤 DNS 规则，再删适配器（路由随之消失），再撤防火墙规则，**不**撤销范围阻断。
    阻断是 WFP 持久过滤器，放在本程序专属的 provider 与 sublayer（与网关断网保护的各用各的键）：组网每个前缀在三层各一条阻断——`ALE_AUTH_CONNECT`（本机发起的连接与数据报，立即以访问错误失败，
    对应 Linux 的 TCP RST / ICMP 快速失败；WFP 不发 RST 或 ICMP）、`OUTBOUND_IPPACKET`（本机发出的所有包，含 ICMP 与原始套接字，静默丢弃）、`IPFORWARD`（转发的包，静默丢弃），IPv4、IPv6 各用各的层，所有接口。
    扩大范围时在同一个 WFP 事务里整组替换（旧过滤器在提交前一直有效，失败则原样保留）；过滤器键为固定基数加序号，所以删除与读取都不需要枚举，上限 192 条（64 个前缀），超出按 `block_failed` 处理而不是漏阻断。
    过滤器是持久的：服务崩溃或重启后仍然生效（失败时关闭），启动时按序号读出遗留的范围交给 `AdapterController::with_existing_block`，不清理；读不出范围按「已阻断、范围为空」接管。
    系统返回 `ERROR_ACCESS_DENIED` 为 `permission_denied`，其余失败为 `block_failed`。与 Linux 一样不按 DNS 后缀阻断。驱动器接线与引擎在适配器上的启动见下文「Windows 共存」。
  - 引擎的套接字（仅组网、没有本地代理时；本地代理在旁时不绑定，见「共存时的套接字绑定」）：每个套接字创建时按当时的默认路由接口 `SO_BINDTODEVICE`（`tun_helper::default_interface`，排除 `anxtun*`、`anxmesh*`），所以换网络
    （Wi-Fi 与有线）不需要重启，没有默认路由（开机时网络未就绪）时不绑定、按路由表走，设备本身从不带默认路由。IPv4 与 IPv6 各按自己的默认路由接口绑定；仅按地址族区分，不按目标地址逐个查路由。网络变化与唤醒时与代理引擎一样发 `reset_network`。
  - 不支持共存时，代理连接由 `Backend::start` 先停止仅组网引擎。Linux 与 Windows 本地代理模式下组网不再暂停，见「Linux 共存」「Windows 共存」；其余本地代理模式下，已加入网络的 `mesh_status` 返回带
    `paused_local_proxy` 的占位快照，其余 `mesh_*` 返回 `unsupported`。代理断开后由 `settle_mesh` 接回。支持共存的本地代理按「桌面代理与组网共存」交接。TUN 代理的
    设备是另一个（`anxtun%d`，`tun_helper`），两者互不相干。守护进程（root）创建 `anxtun*` 设备时，在设备出现之前用同一套规则建表 `inet anixops_net_tun`：从 `anxtun*` 进来的包，除本机发出请求的回应外一律丢弃；经设备转发进来的包同样丢弃，但转发连接的回应（`ct state established,related`）放行，网关模式因此不受影响。守卫随设备存在，设备关闭（`tun_helper::release`）时删表，守护进程启动时若没有 `anxtun*` 设备则删除崩溃遗留的表。没有 `nft` 或建表失败时不阻止代理，写日志，组网页提示入站保护未生效（`inbound_unprotected`）。非 root 的 `pkexec` 助手路径不建守卫。代理引擎自行退出后，接手前先 `release_dead_tunnel`。
  - 停止：守护进程收到 SIGTERM 时 `Client::shutdown` 设置停止标记（后端锁内读写，之后不再启动引擎），停引擎、关设备、删表。崩溃或 SIGKILL 时设备随进程消失，
    遗留的表由下次启动清理。
  - 权限：只有守护进程（root）做这些事；单元的 `CapabilityBoundingSet` 已含 `CAP_NET_ADMIN`，`AF_NETLINK`、`AF_UNIX` 在 `RestrictAddressFamilies` 内，不需要改单元。
    没有守护进程就没有核心，窗口显示核心未运行；不是 root 的进程（单元测试里的 Client、手动以普通用户启动的守护进程）创建设备得到 `permission_denied`，页面显示 `failed`，
    不会一直显示「正在加入」。
  - 测试：`mesh_device`（命令参数、路由差量、resolved 域名与调用序列、nft 规则文本、错误码、程序查找与超时）、`engine`（路由范围）、`client` 的
    `a_joined_network_with_the_proxy_off_runs_or_fails_visibly`（代理关闭、保存并加入的网络在不能建设备时显示 `failed` 与 `failure.code`，能建时引擎运行、移除后停止）、
    `client-service` 的平台测试。e2e 另含：与本机路由同前缀（metric 600 的 dummy 设备）时组网设备不带该路由并报 `route_overlap`，经 veth 与网络命名空间验证守卫丢包计数增加，加入状态下 SIGTERM 清理设备与表。 CI 的 `linux-native` 任务有步骤「Mesh alone through the daemon」（`.github/scripts/linux-mesh-only-e2e.py`，以 root 运行真实守护进程）：
    保存并加入一个 `legacy` 网络后引擎应答 `tunnel`、`anxmesh*` 设备在线、`10.144.144.0/24` 在设备路由里且没有默认路由或其两半、本机默认路由不变、nft 表存在且无
    `inbound_unprotected`；退出网络后设备和表消失；加入后 `kill -9` 守护进程，设备随之消失，重启后网络在新设备上恢复；无网络时启动，遗留的表被清除。
    失败时附守护进程 `app.log` 最后 60 行和最后一次 `mesh_status` 答复。尚未覆盖：真实 systemd 单元的加固下 `resolvectl` 是否被 systemd-resolved 接受（CI 不在
    systemd 下运行守护进程）、内网域名的实际解析、网络变化后的套接字跟随、与代理 TUN 连接的接管。
  - 已知缺口：同 Windows，组网页尚未显示 `network.local_dns` 的几条提示（`write_failed`、`inbound_unprotected` 等）；除 systemd-resolved 以外的解析方式
    （NetworkManager 自带 dnsmasq、纯 `/etc/resolv.conf`）不支持，内网域名不可用，名称按 IP 访问不受影响。
- 组网路由的范围（所有平台，`client-core` `mesh::too_wide`，Apple `MeshTunnel.tooWide`）：隧道不承载宽于 IPv4 /8、
  IPv6 /7 的组网路由，包括默认路由及其两半（`0.0.0.0/1`、`128.0.0.0/1`、`::/1`、`8000::/1`），无论引擎给出什么，
  与内核规范 intranet-mesh §15.4（U2）一致。被拒的路由写入日志。
- 受管组网设备（Android、Windows、Linux；`backend::mesh::device_state`）：设备会话（设备令牌、设备密钥、已接受的网络）与每个网络的兼容协议节点私钥、原生协议每个网络的两把私钥（X25519 静态密钥、Ed25519 签名种子）、当前平面一起存在 `mesh-device-state`（Windows `.dpapi`、Android `.sealed`、Linux 仅所有者可读的 `.json`）；引擎的网络图与信任状态放在 `mesh-native/<随机名>/`，每个网络一个目录。文件读不出、写过之后缺失（`mesh-device-state.present` 或 `mesh-native/` 仍在）或网络图目录丢失都报错并保持原样，不重新生成身份或密钥、不回到兼容平面；只有用户明确重置才清空。这些文件不进同步和系统备份。
- 受管组网设备的原生协议流程（约定 §7；`client-mesh-device` 与 `backend::mesh::native`，引擎尚未列出 `mesh_native_protocol_v1`，所以目前不发原生请求）：引擎列出该能力、下发状态为 `preparing`（且用户已打开开关）或 `active`（且未关闭）时，会话先取证书，按需取入网参数、让引擎生成请求、提交并等证书；图按头、清单、页拉取，内容原样交给引擎；引擎拒绝的图每 10 分钟才重试。证书剩余有效期过半时续签（到期时刻按首次见到证书时记录）。`preparing` 未同意时不把 `native` 节交给引擎；`active` 时关闭开关把该网络从引擎撤下并上报 `left`，不改走兼容协议；在原生平面上的网络收到没有 `native` 节的配置时整次应用失败。429、503 按 `Retry-After` 退避，清单带 `If-None-Match`（304 即未变化），409 按约定 §7.6 处理。只在约定要求处换新密钥（重新接入、撤回同意、`key_conflict`、持有证书却收到首次入网参数即面板已重置身份；拿到新密钥的证书前只换一次，本机状态读不出或缺失时从不更换）。尚缺：嵌入式引擎接收图状态目录的字段（约定 §7.7 未定，随内核 K4）。
- 原生协议开关的命令（经 IPC 与 JNI 的通用命令通道，Apple 构建不回答）：`mesh_native`（无参数）与 `set_mesh_native`（`{"network": 地区代码, "on": 布尔}`）都答 `{"ok": true, "networks": [{"id", "view"}]}`，`view` 是 `view.mesh_native` 的答复；`view.visible` 为 false 时不显示开关，`view.confirm` 非空时先确认再发 `on: false`。命令失败（包括旧服务答 `unknown command mesh_native`）时窗口隐藏开关。保存的状态读不出时 `mesh_native` 报错。开关写入活动会话，随即应用到引擎。
- 受管设备驱动（`backend::mesh::device` 与 `client::impl_mesh_device`；Windows 服务、Linux 守护进程、Android，Apple 除外）：命令 `mesh_device`（状态：`supported`、`phase`、`failure`、`link`、`control`、`deviceId`、`networks`、`fault`，不含凭据、令牌或密钥）、`mesh_device_enroll`（`{"control", "credential", "latencies"?}`）、`mesh_device_leave`、`mesh_device_reset`（删除保存的状态，只按用户明确要求）。设备接口只走校验证书的 HTTPS，不跟随重定向。轮询线程按会话要求读取配置与上报（上报内容每 10 秒刷新一次），配置读取与发送期间不持有后端锁。网络经 `mesh_managed_generation`、`mesh_apply_managed_generation` 整体交给引擎（TUN 代理的引擎，否则仅组网引擎），每个网络带持久的 `node.private_key` 与本机 `instance_id`；引擎换代（epoch 变化）后重新交付已接受的网络。离开、重置与关闭开关由命令当场作用于引擎，不等轮询；撤不下时停掉仅为受管网络运行的引擎并继续重试。保存的会话在启动时、自动连接之前恢复；单出口配置（例如没有规则的节点）在有受管网络时改写为带 `routing` 的等价配置，否则内核不承载受管网络；TUN 代理已用单出口配置运行时首次接入，要重新连接才生效。只有受管网络时，仅组网引擎按与已保存网络相同的方式启停，配置里放一个不被路由到的 `direct` 出口。保存的状态读不出时 `mesh_device` 答 `phase: unreadable`；`mesh_device_enroll` 拒绝输入时答 `{"ok": false, "error": {"code"}}`（`control_url`、`credential`、`enrolled`、`unsupported`、`other`）。窗口把 `mesh_device` 与 `mesh_native` 的答复交给 `view.mesh_managed` 取界面内容（`docs/mesh-ui.md`「受管接入」）。尚缺：无地区凭据的时延测量、Apple 的界面与宿主。
- Android、Windows、Linux：`client-core` 把配置连同密钥存在数据目录的 `mesh-networks.json`（仅所有者可读），
  窗口经以下命令管理，任何回答都不含密钥：

| 命令 | 参数 | 回答 |
|---|---|---|
| `mesh_networks` | 无 | `[{name, joined, security, peers, address?}]` |
| `mesh_network_form` | `network`（原名） | 当前网络的 `{name, peers, address, range, autoAddress, standard, listen, fieldEdits}`（`autoAddress` 是本机内核是否接受空地址，表单据此提供「留空自动分配」，与 `view.address_plan` 同一来源；`listen` 为共用端口的十进制字符串，未指定时为空串，不可编辑时为 `null`），对端每行一个，不含密钥。仅 `network.canEdit` 为真时显示入口。`fieldEdits: true` 表示服务支持按字段合并。该标志缺失、类型不符或为假时，窗口不打开编辑表单，提示更新服务（`edit_requires_update`），不回退到整表提交。未加密的本机网络以 `network.editRefusal` 给出 `edit_unencrypted`，读取和保存均返回该拒绝码 |
| `edit_mesh_network` | `network`（原名）为必填项。仅提交有实际变化的 `peers`（多行文本，整组替换）、`address`、`standard`（布尔）、`listen`（端口字符串）和 `secret`。省略的字段以及留空的端口和密钥保留最新保存值。不接受显式 `null`。同一字段以最后一次保存为准 | 成功返回 `{"ok":true}`。两条命令均重新核对本机记录与归属，拒绝返回 `ok: false` 与 `error.code`。编辑不改变加入状态。保留密钥且配置无实际变化时返回 `{"ok":true,"unchanged":true}`，不重写记录或触发重连 |
| `save_mesh_network` | `config`（含密钥） | 引擎的回答；引擎未运行时 `{"ok":true}` |
| `set_mesh_joined` | `network`、`joined` | 同上；引擎拒绝时不改保存的状态 |
| `remove_mesh_network` | `network` | 同上 |

- Android 通过 JNI 调用 `mesh_network_form` 和 `edit_mesh_network`，按 `network.canEdit` 和表单的 `fieldEdits` 决定是否开放编辑，解析及比较实际改动沿用共享层。保存只提交改动的字段，由 `client-core` 在最新记录上合并并应用；加入状态和 VPN 继续由现有运行时管理。
- 每个网络有各自的安全模式静态私钥：添加网络时由客户端用操作系统的密码学安全随机数生成 32 字节，以标准 base64（带填充）
  存入该网络的配置，作为 `node.private_key` 注入内核配置；Windows 随配置文件用数据保护（DPAPI）封存，Linux 为仅所有者可读的文件，
  安卓用 Android Keystore 包装的密钥以 AES-GCM 封存（`mesh-networks.sealed`），旧的明文文件在首次读取后转为封存并删除；密钥不可用时不读不写。已知偏差（core#406）：安卓界面与 VpnService、引擎同在一个进程，严格说不满足「界面进程不接触私钥」；计划在 1.1 之后把 VpnService、引擎与 Keystore 解封移到单独进程（`android:process=":vpn"`），界面只经 IPC 读状态。同名网络再次保存时沿用已存的私钥（面板的 `native_keys` 列出对应公钥，私钥变化会使设备失去接入），
  仅在网络被移除后重新添加时才生成新的；此前保存、没有私钥的网络在下次保存或加入时补上。引擎从不写出或输出该私钥，窗口也看不到它
  （`mesh_networks` 与离线状态都不含配置）。Apple 由网络扩展生成并保存在扩展专用的钥匙串访问组（不与主 App 共享），主 App 只读引擎快照里的公钥；macOS 系统扩展使用系统钥匙串（失败时退为 root 专用文件，遵循 core#406）。设备实例 id 在 Apple 同样由扩展生成并保存。
- 设备实例 ID：设备首次使用组网时由客户端用密码学安全随机数生成 16 字节，格式化为小写 UUID v4 文本，存入数据目录的
  `mesh-instance-id`（仅所有者可读；不是机密，不封存），此后不再改变。每个网络的配置都带同一个 `node.instance_id`
  （符合 `^[0-9A-Za-z][0-9A-Za-z-]{0,63}$`），状态快照的 `self.id` 与之相等；保存或加入网络时，以及生成引擎配置时，
  配置中不同的 `node.instance_id` 一律以设备的为准。该文件存在但内容不合格式时报错，不替换，以免面板看到的设备标识变化。
  `members[].id` 会随对端重启而变化，客户端不得以它作为任何持久化内容的键。

## 桌面代理与组网共存（1.4.0 目标）

本节记录客户端目标设计，运行时合同见[内核共存合同（#671）](https://github.com/AnixOps/AnixOps-core/blob/9ddc00a63dfb0886cc5be2f3545c59cef93a9d9f/docs/architecture/mesh-module.md)。
当前基础为现有代理、仅组网和全量 TUN 路径。组合模式须由当前宿主和内核共同声明支持，旧的组网暂停行为仅用于组合模式不受支持时。

| 平台 | 代理入口 | 组网入口 |
|---|---|---|
| Windows、Linux | 「本地代理」的原监听器 | 复用仅组网专用网卡的管理和收发路径 |
| macOS | 「仅系统代理」的原 HTTP/HTTPS 监听器 | 复用现有网络扩展内的 `MeshTunnel.interface` |

### 共存时的套接字绑定

套接字保护器（`engine_embedded::protect`）是整个进程的唯一一份：同进程内任何嵌入式引擎打开的套接字都会经过它。本地代理的引擎与组网引擎在同一进程，
所以适配器的启停不得替换代理连接的套接字绑定策略（内核 `mesh-module.md`「桌面本地代理与组网共存」）。规则：

- 本地代理在旁时，组网引擎不安装保护器：适配器从不带默认路由，引擎自己的对端套接字按系统路由表走，不会回流进适配器；代理直连组网成员的连接同样按路由表走到组网适配器，
  不被固定在物理网卡上，也不改变代理走其他适配器路由（企业 VPN 等）的连接。启动代理时，在代理引擎打开第一个套接字之前先撤下已有的保护器（`Backend::start`）；代理断开后
  `settle_mesh` 把保护器装回。没有本地代理的仅组网沿用原行为：套接字按物理出口绑定。
- 所有安装者（组网引擎、Linux 代理 TUN 设备、Windows 代理 TUN 引擎）经 `backend::mesh_sockets` 安装与释放，领到令牌；释放只在令牌仍是当前令牌时清除，
  引擎停止时绝不清除不是自己装的保护器。
- 组网路由只含已加入网络的私有子网（`mesh_only::carried_routes`），且与本机已有路由重叠的前缀不安装；引擎的对端端点是公网或局域网地址，局域网端点落在本机已有路由内，
  重叠的组网前缀已因此被排除，不会把底层套接字引回适配器。
- 回归：`mesh_sockets` 的单元测试（本地代理在旁不安装、停止不清除他人的保护器）；Linux e2e 经本地代理的 SOCKS5 CONNECT 访问组网子网内的地址，必须到达组网设备而不是物理网卡；
  `MeshLocalProxyTests` 在 Windows 上做同样的检查。

### 授权、加入与切换

- 两个入口由当前运行时的同一嵌入式引擎服务，共用一份已提交的组网配置和同一控制入口。代理模式与加入意图分别保存。
  沿用发布闸门和 `allow_mesh` 授权。只有已授权的当前用户连接实例且有待加入意图时才配置组网入口，临时测速代理不得启用组网。
- 宿主默认不参与组合模式。接入 `staged_mesh_join()` 和 `Pending::finish()` 的宿主须调用 `Backend::enable_mesh_proxy_host()`，
  为当前后端实例显式启用参与标志。
  仅在宿主已参与且 `include_mesh_adapter` 扩展应答中的 `mesh_local_proxy` 为真时开放组合模式，并按 `mesh_local_proxy_features` 选择暂存配置节。
  宿主未参与时，沿用组网暂停行为，即使内核声明支持组合模式。
  缺少必需能力时停止暂存。宿主只确认当前实例、代次和候选快照，路由、DNS 与保护生效后才提交并发布新范围。
  `mesh_adapter.state` 区分 `idle`、`starting`、`ready`、`failed`，对外组网命令仍按 `mesh` 和 `mesh_commands` 启用。
  `client-core` 承担共享校验、重试和状态归并，`client-view` 将状态与固定原因码转换为显示字段，原生界面负责呈现。
- 从仅组网开启组合模式时先确认代理绑定成功，绑定失败则继续仅组网。关闭代理时保留组网会话和网卡。
  退出最后一个网络时撤下组网资源，保留代理监听。启动中或失败时也可按网络取消加入，持久清除意图并使待提交凭据和重试失效。
- 与全量 TUN 双向切换时，先封住旧入口并停止旧宿主设置更新，再按网卡标识和运行时代次交接。每个前缀只由一个入口安装。
  新入口就绪才发布能力，过期的路由、DNS 和收包回调一律拒收。同进程且配置实质相同时保留会话，必要时沿用内核的 5 秒接手期。
  切换期间不发送 `mesh_engine_stop`，不提交过渡用的空网络清单。
  若配置实质变化、进程重启或超过接手期，则按保存意图重新加入。

### 路由、DNS 与失败恢复

- 按候选快照安装获准的 IPv4/IPv6 精确前缀及组网 DNS 主机路由，排除与本机网络重叠的前缀。
  组网解析限于获准后缀及反向区，匹配域为空时撤除分域 DNS 和专用 DNS 主机路由。保持系统默认路由、普通 DNS 和系统代理设置。
  组网目的优先走组网，其余交给代理的连接沿用原规则，未使用代理的普通流量仍走系统路由。
  分域规则与现有策略冲突且无法确认实际解析路径时，拒绝提交，保留原策略，禁止回退普通解析。
- 宿主在接受首次加入或扩展范围前，确认目标前缀及匹配域受到独立于网卡和分域转发规则的保护。
  受保护的目标只经组网路径转发和解析，未就绪或失败时拒绝。代理以原始目的检查新请求，并终止命中保护范围的既有普通代理流的后续传输。
  保护由保存的加入意图及尚未完成的清理共同持有，覆盖回滚、重试及宿主重启。仅在确认退出或撤销范围且没有其他持有者后解除对应保护。
  无法确认保护生效时拒绝本次变更。
- **Windows** 服务串行交接共用网卡标识，以空路由表建卡，按需更新地址与路由，关闭全局 DNS 宣告，复用按域解析规则。组策略覆盖本地规则时，即使配置调用成功也按 `policy_override` 处理。
  网卡级入站阻止在就绪前生效，即使没有传输监听端口也须安装。各网络的放行仅限实际监听的传输端口，网卡关闭后清除其规则。
- **Linux** 守护进程以所需权限管理独立网卡描述符，复用链路级分域 DNS 与接口入站过滤。
  允许本机发起连接的返回流量，阻止经该接口新发起的入站与转发，按网卡及规则所有者清理。
- **macOS** 扩展经 `TunnelSettingsWriter` 串行提交完整设置，每次携带原 `NEProxySettings`，保留代理监听、匹配范围和例外。
  组网路由及分域 DNS 分别写入 `includedRoutes` 和 `NEDNSSettings`，在就绪前确认组网入站防火墙生效。
  仅允许本机发起连接的返回流量，阻止经组网接口新发起的入站和转发，保护代理与控制入口。
  首次应用失败恢复仅系统代理设置，更新失败恢复上一份已确认设置。
  实现（`NetworkCorePacketTunnel/PacketTunnelProvider+MeshRoutes.swift`、`NetworkCoreBridge/MeshCoexistence.swift`）：仅系统代理时，扩展每 2 秒读 `mesh_status`，按快照随时决定，不只在启动时决定（`MeshScope`）：
  隧道已连接后才加入网络，第一份带组网路由的快照到达时先装入站防护，再写入设置；最后一个网络退出（快照没有路由）时写回仅系统代理设置、解除封口、适配器回到 `idle`，两种情况都不重启隧道、不碰代理。无法解析的应答不作判断。
  入站防护（`MeshInboundGuard`，经 `MeshIngress` 作用于引擎写回隧道接口的包）：TCP 只放行非新建连接（SYN 不带 ACK 的丢弃），UDP 只放行本机刚发出过的会话的回包（每条保留 120 秒，最多 4096 条），
  ICMP 只放行回显应答与差错（IPv4 类型 0、3、11、12；IPv6 类型 1 至 4、129），回显请求、重定向、路由器与邻居发现一律丢弃，目的不是隧道接口自身地址的包（转发）丢弃，代理端口一律不可达；
  没有接口地址或代理端口可保护时无法确认，报 `firewall_failed`，代理照常运行，不写组网设置。IPv4 后续分片没有端口，有意放行：没有首片系统无法重组，首片已单独判定。
  提交整份设置（经 `TunnelSettingsWriter`，`routesVersion` 变化时）：沿用原 `NEProxySettings`，`includedRoutes` 只含组网精确前缀与组网 DNS 主机路由，`NEDNSSettings` 的 `matchDomains` 只含组网后缀（无后缀则不设 DNS）。
  `MeshAdapterLedger` 记录已确认与候选：首次提交被拒时写回仅系统代理设置并报适配器 `failed`（`route_failed` 或 `dns_failed`），之后的候选被拒时写回上一份已确认设置、保持 `ready` 并报候选故障，写回也失败则按适配器故障处理；重试按 5、10、20、40、60 秒退避。
  暂存加入（内核能力集 9，`MeshStaging`，只用于本模式）：引擎的 `mesh_commands` 列出 `mesh_confirm`、`mesh_abort` 时，扩展在启动时于任何 `mesh_status` 读取之前对配置里的已加入网络发带 `staged` 的 `mesh_join`，
  App 之后发来的 `mesh_join` 同样改为带 `staged`。`mesh_status` 的 `candidate`（含对端通告带来的扩大）按整份范围写入系统设置，系统接受后发 `mesh_confirm`；`stale_candidate`、`not_found` 则重新读取。
  写入或确认被拒时账本与回滚同上，但不发 `mesh_abort`：放弃后这部分按普通规则出站，保持待确认则引擎持续拒绝经代理的连接。没有任何已加入网络时启动的隧道在第一次加入前不在暂存模式，
  保存与加入之间读到的范围按旧流程应用。引擎不列出上述命令时沿用读到即安装。
  被拒时先封口：候选里尚无设置承载的范围，由防护丢弃往返的包（出方向不交给引擎，入方向不放行），并尽力写入只含这些范围路由（无 DNS）的设置，使它们留在隧道内而不走普通出口，再写回已确认设置；候选落实后解除封口。
  扩展查询（`meshStatusWithCapabilities`）在适配器离开 `idle` 后给出 `capabilities.mesh_local_proxy`、`mesh_adapter.state` / `error_code` 与 `status.meshAdapter`，形态与共享层相同（`ready` 才有 `mesh: true` 与命令表，`failed` 无命令与特性）。
- 建卡、入站防火墙、路由或 DNS 失败时先封住受影响范围的组网收发与解析，再回滚本次设置。保留代理及无关连接。
  已确认范围仍安全可用时保留其设置及保护，扩展失败由宿主按候选报告并退避重试。首次启动失败或已确认范围无法安全维持时报告适配器失败。
  重试确认系统设置和分域解析实际生效后方可提交。
  组网失败不得触发全量 TUN，代理启动失败仍由代理启动入口报告。

### 共用状态接口

`mesh_status_with_capabilities` 对支持共存的本地代理查询 `{"cmd":"capabilities","include_mesh_adapter":true}`。
就绪前使用保存的网络快照，保留加入意图及配置错误，停止提供运行时编辑能力。就绪后读取同一实例的实时状态和命令表。
适配器仍能安全承载已确认范围时，扩展查询应答保持 `ready` 和 `mesh: true`，省略 `error_code`，保留 `mesh_status` 和 `mesh_leave`。
候选暂存、扩展及回滚的结果由宿主单独报告，实时状态仅反映已确认范围。
适配器整体失败时应答为 `failed` 和 `mesh: false`，携带固定 `error_code`，且 `mesh_commands` 与 `mesh_features` 均为空。
仅当实时快照包含有效的网络标识及状态，且应答未报告错误时，才可按命令表授予运行时编辑能力。
仅在有加入意图或已有实时组网时，`status.meshAdapter` 给出 `state`，失败时附 `errorCode`。
固定原因码为 `permission_denied`、`adapter_unavailable`、`firewall_failed`、`route_failed`、`dns_failed` 和 `policy_override`。能力应答中的未知原因码使该应答无效。
应答缺少共存能力时保留原处理。拒绝、矛盾或格式错误的应答不能授权操作。
`view.mesh_adapter` 从 `status` 返回显示状态、故障原因及重试和取消标志，显示时将未知故障归入 `other`。无组合状态时返回 `null`。
已请求但仍为 `idle` 时按正在加入显示，`ready` 时网络是否已加入仍以实时快照为准。
向代理发送任何组网命令之前，必须确认当前实例在 `mesh_commands` 中明确声明该命令。
该要求涵盖保存、加入、显式及隐式退出和移除。命令表缺失、格式错误或未列出所需命令时，禁止发送对应请求。

### 共存状态机不变量

支持共存的代理拒绝经通用命令入口直接发送的 `mesh_join`、`mesh_join_credential` 和 `mesh_leave`。所有新加入及配置替换均先持久化加入意图，代理已处于 `ready` 时亦同。
准备宿主设置时必须从同一次加载取得已保存且标记为加入的完整网络配置，设置与该原始快照绑定。创建暂存尝试前须重新核对当前保存记录；
快照已过期时丢弃其设置，每次重试均重新读取配置并准备设置。每次准备使用独立且只能使用一次的标识，提交时须同时核对该标识与对应的暂存尝试。
取消或重试后，旧准备结果和回执一律拒绝，即使当前网络名、完整配置与原快照相同。提交候选和重放加入前均须核对当前引擎代次、仍有效的暂存尝试，
以及最新保存的网络名、完整配置和加入标记。任一项不一致即作废该候选。
只有宿主通过 `Pending::finish` 成功确认且适配器为 `ready`，才可重放对应的加入意图。失败或过期确认不得触发重放。已确认的候选在重放期间不得重复提交。
`mesh_save_network` 可隐式启动目标。发出保存或其他可能激活目标的命令前，按实例、代次、网络及候选记录待清理责任。
保存成功后须再次核对候选才能发出显式加入。应答丢失、超时或迟到均按可能已激活处理。
取消待加入时先持久清除加入意图，随后作废受影响的候选与加入重试，封住取消范围的组网收发与解析。写入失败时保留原意图和待处理状态。
切换目标从未激活且未发过任何可能激活它的命令时，回滚候选设置即可，无需发送 `mesh_leave`，切换预检也不要求该目标有退出授权。
其余情况须确认退出或回滚，并确保已发出的旧命令与迟到回执无法重新激活目标，方可解除候选独占范围的保护。
显式退出应答明确返回 `ok: false` 且错误码为 `not_found` 时，视为退出完成并持久清除加入意图。
对已就绪网络执行显式退出时，应答同时报告成功与错误按失败处理，退出失败时保留已保存的加入状态。
删除与配置替换一经持久化即作废旧候选。清理旧候选时保留较新的加入意图、凭据与重试状态。同名的新候选须等旧操作清理完成才能重放。
撤销配置替换并保留原网络时，持久恢复原配置的加入意图，回滚须恢复其已确认配置。

由网络 A 切换到网络 B 时，在进程内保留 A 的待退出意图，并与 B 的暂存尝试独立处理。
已参与组合模式的宿主遇到能力查询暂时失败时，只要保存 B 已写盘，就须暂存后续加入并记录或保留 A 的待退出意图，即使首次查询未成功。
移除已加入的网络后，若运行时未确认移除，保留该网络的待退出意图。
能力恢复并确认当前实例及所需命令前，不向运行时发送组网命令。取消、移除或替换 B 均保留 A 的待退出意图。
运行时交接期间按网络保留每项待退出状态。每项独立确认退出及解除保护，失败项使用当前实例的授权和命令表重试。全部待退出项处理完毕后才可重放新的加入。
退出命令明确返回 `not_found` 表示该网络已不存在，按退出完成处理。重新选择 A 并持久化加入意图时，仅取消 A 的待退出意图。
引擎停止或重启时作废旧代次的暂存及回执，从磁盘重建加入意图，并继续处理可能已生效的待清理操作。退出旧切换来源前再次核对保存意图。
隧道或仅组网入口接手并开始重放时，清除切换目标尚未发出激活命令的标记。

组合模式下，迁区申请和撤回分别要求命令表列出 `mesh_request_region` 和 `mesh_withdraw_region_request`，同时满足原有功能及状态条件。
支持共存时不显示 #669 的 `paused_local_proxy` 提示，故障也不提示改用全量 TUN。

### CI 验收

- **共享合同**覆盖旧能力、未授权、首次热加入、候选确认和撤销、失败重试、过期回执及重复清理。
  验证宿主未参与时保留暂停状态、显式退出返回 `not_found` 后清除保存的加入意图，以及运行时交接期间多个网络的退出独立重试。
  验证保存隐式启动后尚未显式加入时的取消，以及保存应答丢失或迟到后的清理和同名替换。清理期间继续保护受影响范围，并保留原网络独立的待退出意图。
  分别验证扩展失败时保留就绪命令表和实时已确认范围，以及适配器整体失败时使用固定原因码并停用命令表。
  双向切换组合、仅组网与全量 TUN，验证会话接续、最后一个网络退出和重启恢复。
  核对前缀重叠与撤销、空匹配域、默认路由与普通解析。
  验证代理对命中保护范围的新旧流量生效，无关连接继续服务。回滚、重试和重启期间，确认受保护的包或查询均未到达普通出口或解析器。
- **Windows** 在有权限的 CI 作业经真实服务核对双栈路由、分域 DNS 与入站阻止。
  覆盖无监听端口、DNS 组策略覆盖、权限及设置部分应用失败，核对回滚和重试后无残留规则。
- **Linux** 在有权限的 CI 作业核对真实网卡、双栈路由、链路级 DNS、入站与转发过滤。
  注入权限、路由及 DNS 故障，验证描述符与规则按所有权回收。
- **macOS** 先核对扩展能力与完整设置对象，再在具备运行权限的 CI 作业验证组网地址和域名可达、正反向分域解析、
  原监听器和代理例外、普通流量路径、切换及退出清理。注入设置失败和旧实例回调，确认代理持续服务且候选范围未发布。

上述为分阶段验收要求。共享逻辑由 `rust-linux`、`windows` 检查；平台接入时分别扩展 `windows-native`、`linux-native`
和 macOS 扩展测试。苹果平台在合并队列执行包测试和编译，合并后执行界面、无障碍及截图门禁。真实系统测试须在具备对应权限的作业执行。

## 运行时编辑命令的能力

内核 0.4 的嵌入式引擎对 `mesh_set_relay`、`mesh_set_host_mode`、`mesh_advertise`、`mesh_withdraw`、`mesh_request_region`、
`mesh_withdraw_region_request`、`mesh_set_policy`、`mesh_set_paths`、`mesh_join_credential` 一律答 `unsupported`。内核 0.5 起在
`{"cmd":"capabilities"}` 的回答里加 `capabilities.mesh_commands: [str]`（与 `mesh`、`mesh_features` 同级），列出它运行的每条 `mesh_*` 命令。
客户端的规则：一条命令可用，当且仅当 `mesh_commands` 存在、是字符串数组并且包含它；没有该字段（内核 0.4）就是这些命令都不可用。这只读取能力，
客户端不推断内核行为。

共用视图 `view.mesh_region`（带同一引擎的能力回答）输出这些标志，各端只读它们：

| 标志 | 要求的命令 | 为假时 |
|---|---|---|
| `canEditPaths` | `mesh_set_paths` | 自定义路径只读列出：没有「添加自定义路径」、编辑、移除、撤销 |
| `canSetPolicy` | `mesh_set_policy` | 「默认选路」只读显示当前值；Windows 的网络设置里不提供该项 |
| `canSetRelay` | `mesh_set_relay`；窗口带 `platform` 时还要求桌面、网络已加入、完整节点（见「为其他成员转发」） | 不显示「为其他成员转发」开关 |
| `canSetHostMode` | `mesh_set_host_mode` | 不显示「宿主模式」开关 |
| `canAdvertise` | `mesh_advertise` 与 `mesh_withdraw` | 已通告的网段只读列出，不显示「通告」「停止通告」，也不列建议网段 |

没有能力回答（引擎没有回答，或回答 `ok: false`、`mesh: false`）时，标志全为假。演示数据与截图按内核 0.5 的形态列出全部命令，以保留控件。

## 为其他成员转发

每个已加入的网络在桌面（Windows、Linux、macOS）的「本机」页有一个开关「为其他成员转发」，默认关闭；手机（iOS、Android）没有这个开关。
副行写「开启后，本机可为同一组网中无法直连的成员中转流量，会占用本机带宽。」（`mesh.role.relay`、`mesh.role.relay_note`）。
接入点默认为他人中转，普通设备默认不中转，由用户按网络打开。内核侧见 core `docs/protocols/intranet-mesh.md` §14.2、§12.3。

- 命令：`mesh_set_relay`（`network`、`enabled`），内核 1.4 起由嵌入式引擎运行并列入 `mesh_commands`。仅完整节点；开启不改变 `node.waypoint_relay`；
  `node.waypoint_relay` 为 `true` 时关闭被拒绝（`invalid_argument`，`detail` 含 `waypoint_relay`）；取值即时生效；内核不保存，引擎停止、网络删除或
  配置的 `node.relay` 变化后回到配置值。
- 显示规则（`client-view` 的 `mesh_relay::narrow_region`）：窗口在 `view.mesh_region` 的参数里写 `platform: "desktop"`（手机写 `"mobile"`）时，
  `canSetRelay` 还要求桌面、`network.state` 为 `joined` 或 `partial`、`self.role` 存在且不是 `client`（接入端）。不写 `platform` 时只看能力。
  Apple 在 `MeshRelay` 里写同一规则，`fixtures/cases.json` 的样例两端共用。因此 Mac 上新添加的网络（完整节点，见「默认监听」）显示开关；macOS 在本次之前保存的 `role: access` 网络与 iOS 的网络不显示。
- 保存：选择存进已保存网络的 `node.relay`（`client-core` 的 `mesh::save_relay`，Apple 为 `MeshNetworkLibrary.setRelay`），与自定义路径存进 `routing` 的方式相同；
  没有该键的桌面完整节点按关闭（`default_listen`）。先问引擎，被拒绝则不保存；引擎接受而文件写不进去时，把旧值发回引擎并答 `relay_not_saved`，
  旧值也发不回时答 `relay_not_restored`。没有引擎运行时只改文件。不是本机保存的网络（用户自己的配置里的网络）答 `mesh.not_found`。
- 加入不重发：`mesh_join` 所用的网络配置（`save_network` 经 `mesh_save_network` 发出、引擎启动时由已保存的网络生成）带着已保存的 `node.relay`，
  内核按它启动网络（core §14.2 第 5 条：运行时取值只在运行中的网络上生效，配置重新下发且 `node.relay` 变化时回到配置值），所以加入后不再发 `mesh_set_relay`。
  开关的保存路径（`save_relay`）先改引擎、再改文件，两者因此始终一致。
- 拒绝的用词：`invalid_argument` 的 `detail` 含 `waypoint_relay` 时答 `relay_waypoint_on`（`mesh.failure.relay_waypoint_on`：网络配置已开启途经点中转，须先在网络配置中关闭），
  含 `do not relay` 时答 `relay_not_full`；配置开启 `node.waypoint_relay` 时关闭在询问引擎之前就以 `relay_waypoint_on` 拒绝。其余码照旧。

## 双向路径与双向途经点

内核 0.6 的双向路径（core `docs/protocols/intranet-mesh.md` §17.2.7、§17.2.9，状态字段见 core `docs/architecture/mesh-status.md`「双向路径快照与客户端显示」）由共享层处理，平台只画界面。

- 能力：`capabilities.mesh_features` 列出 `mesh_path_bidirectional`，且 `mesh_commands` 列出 `mesh_set_paths`，才可保存带「双向」的路径列表；途经点设置另需 `mesh_set_bidirectional_waypoint`。
  不按版本号推断。规则写在 `client-view` 的 `mesh::bidirectional::capability`，`client-core` 保存前用同一函数。
- 保存路径列表（`client-core` 的 `mesh::prepare_paths`，在 `save_routing` 之前）：列表含 `bidirectional: true`，或已保存的网络已有双向路径，而引擎没有该能力时，整份不发送，
  答 `bidirectional_unsupported`，不发送省略该选项的替代列表。`bidirectional` 不是布尔值，或双向条目没有途经点，答 `bidirectional_invalid`。
  所有窗口（桌面、Android、Apple）每次都明确写出 `true` 或 `false`；单向路径不写该字段时按单向处理，核心不再替省略的条目沿用已保存的取值。
- 显示：`view.mesh_bidirectional`（参数 `status`、`capabilities`、可选 `target`）给出每条双向路径的状态词、原因和后果（均为字典键，原因附成员名）、按网关汇总的目的结果（`scoped`、`mixed`）、
  能力、`target` 是否位于外部桥接之后，以及途经点设置。每条路径行带 `notes`（来源、桥接（目标在桥接之后时）、回包、MTU 说明的字典键，按此顺序），各窗口在路径详情（提示）里逐条显示；`status` 缺失时该路径显示「状态未知」，不显示为生效。
  按网关汇总的每条问题带 `state`（「双向不可用」）、`key`/`member`（原因；原因没有成员可填时 `key` 为 `null`）和 `consequence`（新流的处理），窗口逐条显示。窗口按路径 `id` 与 `view.mesh_paths` 的行对应。状态词：`active` 为「双向已生效」，`fallback` 为「双向不可用」，`first_hop_only` 沿用
  「仅保证第一跳」（与 #680 一致，不显示为生效），`scoped`、`mixed` 不显示整段生效，未知状态为「状态未知」且不提示回落。`bidirectional_capacity` 的后果是「新连接被拒，已有映射继续使用」，其余回落为「新连接改用默认路径」。
  样例在 `crates/client-view/fixtures/mesh_bidirectional.json`（不放进 `cases.json`：Apple 的 `MeshView` 镜像逐条比对该文件的 `view.mesh_*` 样例，本命令只有 Rust 端）。样例里的 `10.144.x.x` 是组网虚拟地址段，不是真实主机地址；`192.0.2.0/24` 等是文档保留网段。
- 途经点设置：`mesh_set_bidirectional_waypoint`（`network`、`bidirectional_waypoint`：`enabled`、`grants[{ member_key, to_peer | to_subnet }]`，整体替换）。设置存进已保存网络的
  `node.bidirectional_waypoint`（`mesh::save_waypoint`，与 `save_relay` 同样先问引擎、再写文件，写不进去时发回旧设置，答 `waypoint_not_saved`，旧设置也发不回答 `waypoint_not_restored`）。
  开启须为安全模式的完整节点且 `node.relay`、`node.waypoint_relay` 已开，缺哪项答 `waypoint_not_secure`、`waypoint_not_full`、`waypoint_relay_off`、`waypoint_forward_off`；保存不改这两项。
  授权的 `member_key` 须为 32 字节的标准 base64（`members[].authenticatedStaticKey`），`to_peer` 为一个地址且不是本机，`to_subnet` 为规范写法且不与本网络网段重叠，否则 `waypoint_invalid`；地址范围由内核再校验。
  没有该能力时只有默认设置（关闭、无授权）作为空操作通过，其余答 `waypoint_unsupported`。设备管理的网络由引擎答 `managed_owner_conflict`，配置文件网络不是本机保存的网络（`mesh.not_found`），界面均只读。
- 快照：`mesh_status` 经 `mark_saved` 为本机保存的网络加 `network.waypoint`（`enabled`、`grants[{ memberKey, kind, target }]`、`secure`、`fullNode`、`relay`、`waypointRelay`），内核快照不回传授权名单。
- 窗口规则：成员选择器只列出带 `authenticatedStaticKey` 的成员，缺少已验证身份的成员不可选，不按名称、地址或路由自报值授权。开启「双向」的保存前显示对端来源说明（`mesh.path.bidirectional_source`，
  目的在外部桥接之后再加 `mesh.path.bidirectional_bridge`），详情另写回包路径（`mesh.path.bidirectional_reply`）与 MTU 说明（`mesh.path.bidirectional_mtu`）。

## 发布闸门

客户端 1.2.0 起，组网的 1.1 闸门（内核 0.3）与 1.2 闸门（内核 0.4）在所有构建里（含发布版）打开；内核 0.3、0.4 均已完成并通过审计
（1.2 固定在内核 v0.4.0，1.2.1 起为 v0.4.1；1.3.0-rc.1 固定在内核 `release/0.5` 的 v0.5.2-rc.1（`698331a9`），1.3.0 正式版固定稳定内核 v0.5.2（`daaf1b26`）；1.3.1-rc.1 固定 v0.5.3-rc.1（`16cf78ae`），1.3.1-rc.2 固定 v0.5.3-rc.2（`ca1626b2`），1.3.1 正式版固定稳定内核 v0.5.3（`5c34fddd`）；1.3.2-rc.1 固定 `release/0.5` 的 v0.5.4-rc.1（`83d2c070`）；1.4 开发线固定内核 `release/0.6` 的候选提交 `d5553da4`（v0.6.0-rc.2，含共存的 `mesh_coexist`、运行时 `mesh_set_relay`、嵌入引擎自动地址接线、双向自定义路径与组网路径探测）；1.4.0-rc.1 固定内核预发布版 v0.6.0-rc.2（`d5553da4`，打 tag 前须先有该内核 tag），1.4.0 正式版固定稳定内核 v0.6.0（`f5280456`），1.4.1 固定稳定内核 v0.6.1（`d948a268`））。闸门保留为常量，不再由构建变量或编译条件打开：每个启动入口仍然经过它，关闭时的行为通过带取值的助手测试
（Rust 的 `gate_for`、`refuse_outbounds(false, …)`、`prepared_start(…, false)`、`mesh_command_gated(…, false, …)`，Swift 的
`available(enabled:)`、`gatedProfileValue(_:enabled:)` 等）。组网入口是否显示由引擎回答（`capabilities.mesh`），不是由闸门决定：

- `client-core`：`mesh::ENABLED` 与 `mesh::V04_ENABLED` 恒为 `true`。入口仍由 `mesh::supported()` 决定（引擎能否构建仅组网配置）。
  闸门关闭时（测试里传 `false`）：`mesh_*` 控制命令被拒绝，保存或加入网络返回 `mesh.disabled`，配置不带组网出站；退出和移除网络不受限制。
- Apple：`MeshSupport.enabled` 与 `MeshSupport.v04Enabled` 恒为 `true`；入口由 `MeshSupport.available`（闸门且引擎回答 `capabilities.mesh`）决定。
- 1.3 的功能（自定义路径编辑、选路策略、内核 0.5）没有编译闸门，不得为它们加编译或构建开关：1.3 手机端保留自定义路径编辑。是否显示由内核在
  运行时声明：运行时编辑控件只在引擎说它运行该命令时出现（见「运行时编辑命令的能力」）。
- `.github/scripts/mesh-release-gate.sh` 在 `release.yml`、`play-bundle.yml` 与 `ci.yml` 中运行，检查的是新的不变量：
  闸门常量必须是打开的写法（`pub const ENABLED: bool = true;`、`pub const V04_ENABLED: bool = ENABLED;`、Swift 的 `enabled = true`、`v04Enabled = enabled`）；
  源码不得再用构建变量或编译条件（`option_env!("ANIXOPS_MESH…_PREVIEW")`、`#if MESH_PREVIEW`）开关闸门，也不得出现 1.3 的编译闸门符号；
  运行环境或发布构建读取的文件（其余 workflow、composite action、`.github/scripts`、`.cargo`、各 `build.rs`、Apple 工程与 Package、Android 构建脚本）
  不得设置旧的预览开关（`MESH_PREVIEW`、`MESH04_PREVIEW`），也不得出现 `MESH05_PREVIEW`（1.3 没有编译闸门）。CI 不再有「打开预览」的测试步骤：常规测试步骤已经跑在打开的闸门上。
- 发布门关闭时（现在只在测试里以带取值的助手出现），客户端拒绝启动包含 `"type":"mesh"` 出站的配置（含用户手写或导入的配置），因为内核默认编入组网且没有运行时开关。
  检测口径与内核构建出站的位置一致，共三处：顶层 `outbound`；`routing.outbounds` 的每个条目（对象或数组形式）；以及前两者的内联
  `via` 对象（递归）。拒绝不删除（规则可能引用该 tag），错误码固定为 `error.mesh_gated`，各端自行用本地语言措辞，不含配置内容。
  每个启动入口都调用同一道门：client-core 的 `Engine::start` 与 `MeshOnly::start`（安卓、Linux、Windows 原生）、Windows 桌面端的
  `DesktopTun::start_with`（TUN 模式与仅组网）、Apple 扩展的 `launchTunnel` 与 `beginMeshOnly`；被拒绝的重启先停掉旧引擎，不留旧连接；
  按需连接把它当作不可重试的失败。门检查的调用点由 `mesh-release-gate.sh` 断言存在。Windows 桌面的系统代理模式（本地代理）同样拒绝
  （`start_embedded`），与 TUN 模式一致。内联 `via` 的递归最多跟 64 层，更深的按「含组网」处理（内核本来就拒绝超过 4 层的链）。
- 内核层的第二道门（内核固定在 v0.3.1-rc.1（`ef52978586ce43e8c5a7376f987eb435650d9019`，release/0.3），core#424、#425）：内核的信封字段
  `allow_mesh`（布尔，缺省 `false`）为 `false` 或缺省时，`RuntimeConfig::from_json` 以 `config_rejected`、固定消息
  `mesh outbounds are not allowed by this config` 拒绝任何位置的组网出站，该运行实例 `capabilities.mesh` 为 `false`，所有
  `mesh_*` 命令返回 `unsupported`。两层都保留，不得以「内核已有开关」为由删掉客户端门：客户端门先拒绝，保证各端错误码都是
  `error.mesh_gated`、文案一致；`allow_mesh` 覆盖客户端解析与内核解析的差异（审计 #351 L-f）、将来的新入口和新的出站构建位置。
  交给引擎的每一份最终信封都带 `"allow_mesh": <发布门是否打开>`（client-core 为 `mesh::ENABLED`，Apple 为 `MeshSupport.enabled`），
  用户手写或导入的配置里的 `allow_mesh` 一律被覆盖，不存在写死 `true` 的位置：client-core 的 `mesh::with_allow_mesh`
  （文本与字节形式，`Engine::start`、`MeshOnly::start`、`through_temporary_proxy`、Windows 桌面的 `DesktopTun::start_with` 与本地代理的
  `start_embedded`）；Apple 的 `EmbeddedRuntimeConfig.withAllowMesh()`，由 `EngineBudget.encoded` 统一调用，扩展里每一次交给引擎的编码都经过它。
  带取值的变体（Rust 的 `prepared_start`、`allow_mesh_text`、`start_gated`、`through_proxy_gated`，Swift 的 `settingAllowMesh`、`MeshSupport.available(enabled:)`）
  不公开（Rust 最多 `pub(crate)`，Swift 为 internal，测试用 `@testable import`），调用方只能走绑定发布门的包装；测试用它们验证门打开时 `true` 确实到达引擎信封。
  信封无法解析而含 `mesh` 时，发布门关闭则拒绝，但按「配置无效」报（无错误码的普通英文），不报 `error.mesh_gated`。client-core 与 Windows 中
  内核自己的 `MESH_NOT_ALLOWED` 拒绝映射为同一条 `error.mesh_gated` 文案（`map_kernel_refusal`）；Apple 不映射：C ABI 的
  `networkcore_ios_runtime_init` 只返回 `CONFIG_REJECTED` 而不带消息，漏过客户端门的配置在 Apple 上显示为通用的「配置被拒绝」。
  只做校验的 `from_json`（保存 DNS、规则、数据列表、设备名、重定向，Windows 的「检查配置」）经 `mesh::check_envelope`，同样写入 `allow_mesh`。
  不支持共存的本地代理引擎（Linux 守护进程与 Windows 服务把组网放在并存的引擎上，不走这条捷径，见「Linux 共存」「Windows 共存」）返回 `capabilities.mesh: false`，`mesh_*` 由 `Backend::runtime_control` 或引擎返回
  `unsupported`；已加入网络的 `mesh_status` 由 `mesh_only::paused_status` 返回带 `paused_local_proxy` 的占位快照。
  没有运行引擎时，`Backend::mesh_supported` 以 `mesh::supported()` 为准。支持共存的宿主按共存扩展应答判断组网入口是否可用。
  `mesh-release-gate.sh` 断言各启动文件里这些调用都在预期的函数内（不计注释行），锁定两处写入点的取值（`set_allow_mesh(config, ENABLED)`、
  Swift 的 `settingAllowMesh(MeshSupport.enabled)`），并在非测试源码里拦截把 `allow_mesh` 写成 `true` 的字面写法（同一行出现 `allow_mesh`、`allowMesh` 或 `AllowMesh` 与单词 `true`，含带参数的助手、
  `Value::Bool(true)`、下标赋值与转义的 JSON 文本）。拦不住的是变量传值、`!false`、常量、宏、折行的 `insert`、改名的 serde 字段；所以脚本另外按整个仓库
  统计各写入助手（`allow_mesh_text`、`prepared_start`、`check_envelope`、`withAllowMesh` 等）在非测试代码里的调用次数，要求与清单**恰好相等**，新增启动路径必须同时改脚本。
  测试代码的边界以脚本为准：Rust 跳过每个 `#[cfg(test)]` 条目（`mod`、`use`、`fn`、`impl`），从该条目起到与它配对的右花括号（无花括号的到分号）为止，
  花括号在字符串和注释之外计数，之后的生产代码照常扫描；`#![cfg(test)]` 的文件整个跳过。Swift、Kotlin、TypeScript 不按条目区分，只排除路径中含
  `test`、`tests`、`Tests`、`androidTest` 的目录。行尾 `//` 注释在字符串字面量之外才剥离（只认单行的 `"..."`，TypeScript 另认 `'...'`；原始字符串与跨行字符串不处理）。
- 组网是否可用由引擎回答，不由特性集版本推断：内核固定后 `networkcore_ios_feature_set_version` 为 8，且不随 `mesh` feature 变化。Apple 的
  `MeshSupport.available` 为 `enabled`（发布门）且引擎对 `{"cmd":"capabilities"}` 回答 `capabilities.mesh` 为 `true`；应用在启动时
  （`EngineCapabilities.install`）装上探测：在应用进程内以带发布门 `allow_mesh` 的最小配置建一个不启动的运行时，在后台线程问，成功的回答才缓存，失败（无应答或不是应答）不缓存，之后的读取隔 5 秒再问；不在主线程等引擎。
  client-core 与引擎同进程，`mesh::supported()` 用同一份配置解析探测（带发布门 `allow_mesh` 的仅组网配置能否被引擎构建）。
- 发布门关闭时，Apple 扩展的控制通道拒绝除 `mesh_engine_stop` 以外的所有 `mesh_*` 命令，请求含 `mesh_` 而无法解析时同样拒绝，答
  `error.mesh_gated`；client-core 的窗口请求在 `activity_request` 中同样拒绝所有 `mesh_*`。
- 闸门已在客户端 1.2.0 打开（2026-11-25 的计划：内核完整且通过审计后同时打开 1.1 与 1.2 两道）。

客户端 1.2 的界面另有一道闸门（`V04_ENABLED` / `v04Enabled`，在 1.1 闸门之内），同样自 1.2.0 起恒为打开：

- 关闭时（测试里的 `strip_v04`、`mesh_command_gated(…, false)`）`mesh_status` 的回答在交给界面前去掉内核 0.4 的字段（`regions`、`links`、`regionRequests`、`externalBridge`，
  `self` 的 `region`、`regionBasis`、`regionState`、`regionRequest`、`regionSuggestion`、`backbone`、`hostMode`，
  成员的 `region`、`vms`、`externalBridge`、`bridgesExternal`，子网的 `region`、`kind`、`hostGroup`、`bridge`、`name`），界面按 0.3 降级；
  `mesh_set_relay`、`mesh_set_host_mode`、`mesh_advertise`、`mesh_withdraw`、`mesh_request_region`、`mesh_withdraw_region_request`
  被拒绝（`unsupported`）。

## 隧道网卡上的组网地址

引擎自己取得的虚拟地址（`legacy` 网络的 `node.address` 留空，1.4.0）由内核在 `mesh_status` 里给出，客户端把它放到系统隧道网卡上：
内核答复里有 `tunnel.addresses`（`"10.144.0.9/24"` 形式，带所选网络的前缀长度，只含已运行并已装上地址的网络，固定地址不在其中），
`tunnel.routesVersion` 在 `routes`、`addresses` 或 `dns` 变化时加一，`self.address`、`self.addressV6`（裸地址）同步变化。

规则只在共享层写一次，`view.interface_addresses`（`crates/client-view/src/interface_addresses.rs`）：

- 期望集合 `wanted` 由 `tunnel.addresses`、`fixed` 与各已加入网络（`network.state` 为 `joined`、`joining`、`partial`）的 `self.address`、`self.addressV6` 合并；同一个 IP 只算一条，内核给出的前缀压过裸地址。排序，IPv4 在前，规范写法（IPv6 压缩、小写）。
- 只收私有地址白名单内的地址（10/8、172.16/12、192.168/16、100.64/10、fc00::/7）；未指定、环回、链路本地、198.18/15、公网地址，以及前缀比所在白名单范围更宽、长度不可读的条目丢弃，原因编号记入 `ignored`（`not_private`、`prefix_too_wide`、`unreadable`）。IPv4 与 IPv6 同一规则。
- `mode`：`as_given` 保留内核给出的前缀（系统 VPN：iOS 与 macOS 的隧道设置、Android 的 VpnService），裸地址为主机长度；`host` 一律取主机长度（Windows 与 Linux 的网卡，不产生直连路由，路由由引擎另给）。
- `add`、`remove` 是 `wanted` 与 `applied` 的差；`applied` 里读不出的条目不计。应答没有 `tunnel`（引擎没起、`unsupported`、轮询失败）时 `ready` 为 `false`，`wanted`、`add`、`remove` 全空：不加也不删，一次失败的轮询不会撤掉地址。`version` 是 `routesVersion`（没有为 `null`）。

客户端侧：

- `mesh::Tunnel.addresses` 是 `tunnel.addresses` 经上述规则（`as_given`）整理后的集合；`TunnelInterface::mesh` 把它接在代理自己的地址之后，所以地址变化本身就是网卡变化，Android 的路由监视（`watch_mesh_routes`）按已有的比较重新打开隧道，不需要新的循环。轮询比较 `routesVersion` 与 `addresses` 集合，只有地址变化的快照也能发现。
- 范围：自行添加的网络现在可以留空虚拟地址（发布开关，本仓库的构建都打开内核的 `profile-auto-address`：根 `Cargo.toml` 的 `engine-embedded` 与 `outbound-mesh`，iOS 与 macOS 的运行时库由 `build-ios-runtime-xcframework.sh` 传入同一特性），引擎选的地址只在只开组网的模式里放到系统网卡：Windows 与 Linux 的组网网卡（`host` 模式，固定地址同样放在这两处）；Android 的组网 VPN 与 Apple 的组网隧道（`as_given` 模式，只放自动地址，固定地址不放）。完整代理隧道（代理加组网同时开）不新增地址处理，引擎仍替该网络取得地址并在虚拟网络内应答，但系统网卡上没有它（后续项，见 `d1-cond4-host-reapply-plan.md`）。是否列出 `mesh_auto_address` 由引擎的能力名单决定，窗口与表单只读该答案（`auto_address_accepted`），不再探测内核的配置校验。
- iOS 与 macOS（Swift 镜像 `MeshInterfaceAddresses.swift`，`as_given`）：只开组网的隧道把 `tunnel.addresses`（只含自动地址，固定地址不放）接在代理自己的地址之后，写入 `NEPacketTunnelNetworkSettings`；`MeshTunnel` 带 `addresses`，地址变化即隧道变化，由已有的路由监视（`watchMeshRoutes`，2 秒一次、两次应用至少隔 1 秒）重新提交设置，撤回时回到只有代理地址。与系统代理并存的隧道不放这些地址（`MeshScope.snapshot` 清空它们，只有地址变化不触发重设）。`mesh_state_dir` 为扩展自己的 Application Support 下的 `mesh-state`（权限 0700，不进备份），只在只开组网的启动写入，并且只在引擎的 `capabilities.mesh_features` 列出 `mesh_auto_address` 时写入（扩展启动前用不含组网的配置探测一次引擎能力，`MeshSupport.listsAutoAddress`，与 Rust 的能力闸门一致）；本仓库的运行时库以 `profile-auto-address` 构建，列出该能力；没有该特性的构建不列，键不写、配置不会被拒绝。`routesVersion` 与共享层一致，只认非负整数。Apple 的验证只在夜间运行。
- `backend::mesh::start_envelope(envelope, mesh_state_dir)` 只在引擎的 `capabilities.mesh_features` 列出 `mesh_auto_address` 时，把应用私有的绝对路径写入运行配置的 `mesh_state_dir`（引擎保存自己选的地址）；其他情况不写。配置里自带的该键在所有启动路径（代理与 VPN 启动、只开组网启动）和出口探测的引擎配置里一律删除（`prepared_start` 与 `allow_mesh_text` 共用同一处删除），只有 `start_envelope` 写入。没有 `profile-auto-address` 的内核构建的运行配置不认识的键会整体失败，所以这是能力闸门，不是开关；本仓库的构建现在都列出该能力。各平台提供的目录见各自平台的条目，未提供的传 `None`。
- Windows 的只开组网启动传服务数据目录下的 `mesh-state`（该数据目录只对 SYSTEM 与 Administrators 开放，内核在 Windows 上不检查目录权限，保护靠这份访问控制；该目录只在以服务方式运行时才设为这份受限访问控制，非服务方式打开（开发或测试）时数据目录不经此设置，`mesh-state` 也就没有这份限制）；Linux 传守护进程数据目录（默认 `/var/lib/anixops-net`）下的 `mesh-state`：守护进程把数据目录设为仅属主可进入（0700），引擎在其中创建的 `mesh-state` 属主就是运行引擎的用户，满足引擎对属主与权限位的检查；Android 与 Apple 见各自条目。
- Android 的接入：只开组网的 VPN 由 `watch_mesh_routes` 每 2 秒读一次引擎的 `tunnel`，地址、路由或 DNS 变化即按新的集合重开 VPN（新描述符换到运行中的引擎上）；一次读取没有 `tunnel` 段（`mesh_status` 失败或引擎未答）时跳过本轮，不重开 VPN，路由与已装的自动地址原样保留，只有答复里有 `tunnel` 而地址为空时才撤回地址。Android 上两者不对等：自动地址上网卡，固定地址不上；完整代理隧道不新增地址处理（后续项，见 `d1-cond4-host-reapply-plan.md`）。
- Android 在只开组网的启动路径上提供目录：`Platform::mesh_state_dir`（`meshStateDir`，应用的 `noBackupFilesDir/mesh-state`，不进入备份，由引擎创建为仅应用可访问）在 `Client::open_mesh_only` 里每次启动读一次，作为参数交给 `Backend::start_mesh_only`，再传给 `MeshOnly::start` 与 `start_envelope`；没有进程级的目录来源。读取失败或不是绝对路径时记一条警告，引擎不带目录启动。代理与 VPN 启动路径暂传 `None`。

## 共用的界面逻辑

成员、子网、路径和入口分区的取舍规则只写一次，在 `crates/client-view/src/mesh.rs`，以 `view.mesh_*` 命令提供：

| 命令 | 参数 | 答复 |
|---|---|---|
| `view.mesh_entry` | `status` | 概览与侧栏入口：名称、状态、在线数 / 总数、加密模式标记、是否有提示 |
| `view.mesh_members` | `status`、`groupBy`（`region` \| `role` \| `none`）、`filter`、`sort`、`query` | 分组后的成员行，含折叠、所含数量、最差状态和标记 |
| `view.mesh_subnets` | `status`、`query` | 子网行与标注；含 `kind`、`display`、`label`、`hostGroup`（`gateway`、`hasBackup`）、`bridge`、`vms`；界面不以成员 `id` 持久保存任何设置 |
| `view.mesh_form` | `current`、可选的 `initial`（两者只含 `peers` 多行文本、`address`、`standard` 和 `listen`）、`secretEntered` 布尔值 | 返回 `changed`、相对预填值的改动字段名数组 `fields`（按 `peers`、`address`、`standard`、`listen`、`secret` 排列，添加时为空数组）、解析后的 `peers` 数组、首个无效对端 `invalidPeer` 和需要写入的端口字符串 `listen`。无对应值时为 `null`。不传密钥。按预填值判断实际改动，忽略对端默认值的写法及地址首尾空白。端口留空或数值与预填值相同时不写入 |
| `view.address_plan` | `address`、`range`（两栏的文本）、可省的 `standard`（所选加密模式，`true` 为标准，未选择时省略）；`autoAddress`（本机引擎是否列出 `mesh_auto_address`，即是否接受空地址）由本机服务填入，窗口不发送 | `{ mode, address, range, problem, hintId, autoAddress }`（`autoAddress` 是应答依据的标志，窗口据此决定是否显示网段栏）：`mode` 为 `auto`（地址留空）或 `fixed`；`hintId` 是地址输入框说明的词条（`mesh.add.address_hint`，引擎不接受空地址时为 `mesh.add.address_hint_required`）；`problem` 为 `null`、`address_missing`（地址留空而引擎不接受空地址）、`address`、`range`（须是私有地址范围内、主机位为零、/8 至 /30、前缀不带前导零的 IPv4 网段）、`range_with_address` 或 `auto_needs_standard`（内核只对 `legacy` 网络分配）；有问题时 `address` 与 `range` 为 `null`。写入配置：自动时不写 `node.address`，网段写 `node.auto_network` |
| `view.address_acquiring` | `status` | 快照 `self.addressAcquisition` 为 `acquiring` 时返回 `{ id, reasonId, action }`（`mesh.joining.assigning_address`、`mesh.acquire.<原因>` 或 `null`、`network_settings` 或 `null`），否则 `null` |
| `view.interface_addresses` | `status`（`mesh_status` 应答）、`networks`（其余网络各自的应答，可省略）、`fixed`（用户配置里的固定地址，可省略）、`applied`（主机认为网卡现带的地址，可省略）、`mode`（`as_given` 或 `host`，缺省与其他取值都按 `as_given`） | `{ wanted, add, remove, version, ready, ignored }`，规则见「隧道网卡上的组网地址」，样例在 `fixtures/interface_addresses.json` |
| `view.mesh_peer_lines` | `peers` | 对端数组对应的多行文本，无法表示时返回 `null`。IPv6 作用域须为十进制无符号 32 位整数，保留原文 |
| `view.mesh_paths` | `status` | 默认选路、跨区链路、自定义路径；`deviceManaged`、`notSaved`（`network.savedHere` 为 false）与 `note`（`managed` \| `not_saved` \| `null`，设备管理优先）：`note` 非空时页面只读，并显示 `mesh.paths.<note>` 那一句 |
| `view.mesh_notices` | `status` | 页面提示条，按 `mesh-ui.md`「提示」表的顺序 |
| `view.mesh_region` | `status`、`capabilities` | 地区面板：本地区与归属依据、变更申请、迁区建议、可选目标地区（含延迟）、能否申请与撤回、骨干，以及运行时编辑命令的能力标志（`canEditPaths` 等，见「运行时编辑命令的能力」） |
| `view.mesh_latency_tone` | `latencyMs`、`unreachable`（可省略，默认 false） | `fast`（< 120 ms）、`medium`（< 250 ms）、`slow`；没有测量值时，不可达是 `timeout`，否则是 `none`（未测量，如中继成员，内核不测，写「—」） |
| `view.mesh_direct` | `member`（快照里的一个成员）、`status`（整个快照，读 `self.nat.type`），两者都可省略 | `{ direct, nat }`：`direct` 为 `null`（成员没有 `direct`、`direct` 不是对象、没有 `state` 或 `state` 不认识）或 `{ state, failures?, reason }`；`state` 取 `connected`、`connected_listener`、`connected_punch`、`trying`、`backoff`（带 `failures` ≥ 1）、`backoff_wait`、`disabled`、`not_attempted`，也是文案键 `mesh.direct.<state>` 的后缀；`reason` 为 `null` 或有句子的原因（`mesh.direct.reason.<reason>`），只在 `backoff`、`backoff_wait`、`disabled`、`not_attempted` 时给出；`nat` 为 `open`、`cone`、`symmetric`、`unknown`（文案 `mesh.nat.<nat>`）或 `null`。规则见 `mesh-ui.md`「直连与中转」，样例在 `fixtures/mesh_direct.json` |
| `view.mesh_mark_saved` | `status`、`savedNames`（本机已保存的网络名数组） | 原快照，`network.savedHere` 写为 `network.id` 是否在 `savedNames` 里；没有 `network` 或 `network.id` 不是文字时原样返回。只写 `savedHere`，`canEdit`、`deviceManaged` 由读配置文件的 `client-core` 另行加；样例同在 `fixtures/mesh_direct.json` |

macOS 的组网页在 `apps/ios/Sources/NetworkCoreMac/MacMeshPage.swift`：侧栏「组网」可展开，子页概览、成员、子网、路径、本机（`MacMeshSection`，
本机只在 `MeshSupport.showsV04` 为真时出现）各为一页，共用 `MeshPage` 的 `fixed` 参数选页；概览由 `MacMeshOverview` 画，数据只来自 `MeshModel` 与共用层的
`view.mesh_members`、`view.mesh_notices`。iOS 仍是带分段与状态页头的同一页。

历史（1.0.4 的 Tauri 界面，已随 #367 删除；原生 Windows / Linux 窗口的组网页以各自实现为准）：Windows、Linux 的组网页曾在共用界面里：
侧栏「组网」在「代理」之后，引擎回答 `mesh_status` 时显示；页面顶部是网络选择、状态条与加入开关，分段「成员 · 子网 · 路径 · 本机」，
成员表右侧是详情栏；「更多」菜单有「添加网络」和「移除网络」（按名称确认）。桌面是完整节点，添加网络时 `node.role` 为 `full`，
`node.listen` 为所填监听端口（默认 11010）的 TCP 与 UDP（当前原生界面见「默认监听」）。Linux 窗口经 `client-core` 取得这些命令；Windows 窗口在后台服务接上前不显示入口。

样例在 `crates/client-view/fixtures/cases.json`，Rust、Kotlin、C# 的测试读同一份文件。Apple 端用 Swift 实现同样的规则，
测试读同一份样例。

## 默认监听

桌面用户自行添加的网络（标准或前向保密）默认使用完整节点。监听端口可达时，其他成员可主动发起直连。完整节点仍可主动拨号或打洞，实际路径由选路策略和用户设置决定。手机（iOS、Android）继续以接入端加入，内核拒绝接入节点监听。经共享层保存或启动已加入的网络时（Windows、Linux、Android），没有 `routing.policy` 的配置写入 `latency`，与页面显示的默认值一致（内核自身默认 `hops`）。macOS 与 iOS 自行生成配置，尚未写入，仍按 `hops` 运行。

- 添加网络的表单（Windows `MeshNetworkForm`、Linux `NetworkForm`）不再写 `node.role: "access"`，由内核按平台缺省（桌面为 `full`）；此前显式写 `access` 的配置带监听端口会被内核整份拒绝，所以 Linux 的监听端口字段也从未生效。
- `client-core` 的 `mesh::default_listen`（经 `save_network`、`set_joined`、`with_listen_defaults` 调用）：平台不是 Android、iOS（`LISTENS_BY_DEFAULT`），配置没有 `node.listen` 键，且 `node.role` 缺省或为 `full` 时，写入 `[{transport: tcp, port: P}, {transport: udp, port: P}]`。P 从 11010 起递增，跳过其他已加入网络已占用的端口，并用 TCP、UDP 各试绑定一次，跳过已被本机其他程序占用的端口；选定后写回保存的网络文件，之后不再改变。显式的 `listen: []` 表示不监听，原样保留；同处写明 `role: "full"`（不让内核的平台缺省值决定），并对没有 `node.relay` 键的完整节点写入 `relay: false`（桌面默认不替他人中转，显式值保留）；`role: access` 且没有 `listen` 的旧配置（旧版表单写入，不是用户的选择）把角色改写为 `full`，补齐缺省的中转和监听设置并写回，重复执行不再改动；`access` 带 `listen` 键的配置与其他角色不动，手机平台不迁移。
- macOS 自行添加的网络遵循相同规则。应用只链接嵌入式运行时，桥接层与共享层使用同一组配置样例核对结果。加载或保存已加入的网络时，对用户自行添加、`kind` 为 legacy 或 managed 的网络写明 `role: "full"`，迁移没有 `listen` 键的旧 `access` 配置（#685），写入 `relay: false`（用户在「为其他成员转发」里打开后保存为 `node.relay: true`，不再改动），并从 11010 起选择首个 TCP、UDP 均可绑定的端口（避开其他已加入网络的端口）写回保存的网络。已有监听、显式中转设置及自定义路径和选路策略均保留；手机不监听、不转发。默认监听不写入 `node.waypoint_relay`，保留符合条件的完整节点自动分配虚拟地址的资格。
- macOS 的应用与分组隧道扩展均启用沙盒及 `network.server`、`network.client`。扩展在向虚拟接口写入数据包前拦截发往组网监听端口的 TCP 和 UDP 包，覆盖仅组网和代理共用隧道两种情况。会话内新增的监听端口在下发配置前纳入保护，保护持续至会话结束。
  此限制只覆盖本扩展的虚拟接口。扩展不修改系统防火墙，无法通过分组隧道接口约束回环及其他虚拟接口上的入站连接。严格限定物理接口还需内核在创建监听套接字时绑定接口，并随网络切换更新。外部可达性受系统防火墙及上游网络限制。
- macOS 应用在启动隧道前将迁移后保存的监听端口同步到 VPN 配置。扩展启动时，只有无法使用的自动分配端口可以更换，显式监听设置原样保留。
  扩展记住更换后的端口，供无人值守重连使用。应用连接扩展后读取实际端口，并更新保存的网络和已安装的 VPN 配置。
- 监听端口冲突未能解决时，内核以 `port_in_use`（`network.failure`，`detail` 为端口）拒绝启动，页面显示现有的提示条。
- Windows 防火墙：不在安装器里加规则。服务在组网运行期间经内核的 `mesh_host` 添加「只放行监听端口」的入站规则和「拦截组网网卡入站」的规则（见上文「Windows 防火墙」），一条整程序的静态放行规则会把代理监听与控制端口一并向局域网开放。
