# 苹果端接入配置同步的设计

状态：设计（代码完成了第 9 节的第 2 步 `client-sync-host`、第 3 步 `client-sync-ffi` 和第 4 步 `AnixOpsSync` 打包；除节点编辑外的记录都已映射，尚无应用链接；体积待夜间运行打印后回填，链接未实测）。记录、合并、加密、WebDAV 流程与各项约定以
[cloud-sync.md](cloud-sync.md) 为准，本页只回答 iOS 与原生 macOS 应用怎样接上。C ABI 的打包方式沿用
[apple-client-view.md](apple-client-view.md)。

## 1. 现状

| 同步内容 | Apple 现在的保存处 | 与记录的差距 |
| --- | --- | --- |
| 订阅 | 钥匙串 `subscription-groups`（`SubscriptionGroups`），当前组另写一份 `node-library` 给扩展 | `name` 与 `updateIntervalHours` 总有值（默认域名、24），分不出用户设的和默认或服务器给的；没有“尚未下载”的概念 |
| 粘贴的节点 | 只存解析出的节点，**原文不保存**；单个 `ss://`、`vless://`、WireGuard 节点只在隧道配置里，不进订阅组 | `pasted-source` 以原文为标识，现有数据生成不出记录 |
| 节点编辑 | 直接改、删组里的节点（删除时连同经它 `via` 的节点） | 没有覆盖层：生成不出 `node-edit`，更新订阅即丢失 |
| 我的规则 | `local-rules.json`（`LocalRules`）：`rules` 与 `subscriptions` 两个数组，逐项有 `enabled` | 桌面是一段有序文本，规则列表可以排在任意两条规则之间，停用的规则是 `#~` 开头的注释行 |
| DNS | `dns-settings.json`（`DnsSettings`），结构化；非空即生效 | 桌面是三段文本加单独的预设（`system`、`encrypted`、`custom`） |
| 开关 | `UserDefaults`：`networkcore.block-quic`、`settings.autoUpdateSubscriptions`、`proxies.autoFastest` | 含义与默认值一致 |

节点标识两边都出自内核的 `CoreSubscriptionService`（Apple 经 `node-import`），同一内核版本下应当一致，但没有测试保证；
旧版本导入后没更新过的组可能仍是旧标识。

## 2. 分层

```text
Swift 界面 ── NetworkCoreSync（新 Swift 目标，只有两个 App 链接）
                │  读快照、应用改动、钥匙串
                ▼  C ABI（拉取模型）
crates/client-sync-ffi（新，动态框架 AnixOpsSync）
                ▼
crates/client-sync-host（新）：记录映射、校验、命令、状态与调度
                ▼
client-sync-webdav（Engine） ── client-sync
扩展、系统扩展、Widget：不链接
```

- 不链接 `client-core`：它依赖 `engine-embedded`，会给应用带进第二个引擎。不扩展 `AnixOpsView`：它按无状态纯函数设计。
- `sync_service`（命令、状态、调度）和记录映射里与平台无关的部分（字段表、设置名、规则键与合并排序、订阅值的校验）在
  `client-sync-host`，`client-core` 依赖它；**不得**在 Apple 一侧再写一份。`anixops-netd` 离体积上限只剩约 120 KB。
- 还留在 `client-core`：节点编辑记录的校验与应用（依赖 `node-edits`，它引用内核的 `control-domain`），设置记录的解析与
  自定义 DNS 的应用（与写配置、引擎检查写在一起）。用到它们的 PR（第 9、10 步）把纯逻辑移出。
- `LocalStore` 由 `client-sync-ffi` 用 Rust 实现：状态、账户、副本、基线和时钟的文件由 Rust 读写；只有配置读写和
  钥匙串向 Swift 要。
- Swift 不计算记录标识、规则键、顺序，也不判断某条记录是否已应用。

## 3. C ABI（拉取模型）

仿 `phone-link-ffi`：Rust 从不回调 Swift。出入都是 UTF-8 JSON，返回 `{"ok": …}` 或 `{"error": …}`，用完释放；
panic 转成错误信封，不得设 `panic = "abort"`。

| 函数（前缀 `anixops_sync_`） | 作用 |
| --- | --- |
| `abi_version` | 接口版本 |
| `open(config)` | 给出数据目录和本机文件密钥，返回句柄；起一个工作线程 |
| `command(handle, name, args)` | `sync_*` 命令，名称、参数、状态与 `sync.<代码>` 同桌面。阻塞，不得在主线程或取请求的线程上调用 |
| `next_request(handle, timeout_ms)` | 取下一个宿主请求，超时返回 `null` |
| `reply(handle, id, reply)` | 回复请求 |
| `local_changed(handle)` | 本机配置变了（代替桌面的每 5 秒比较；之后仍是安静 10 秒、最迟 60 秒再同步） |
| `stop(handle)`、`free(text)` | 停止：所有等待中的请求按宿主错误结束，之后句柄失效 |

请求只有五类：`snapshot`（读配置）、`check`（应用要收下哪些规则）、`apply`（应用改动）、`secret.load` / `secret.store` / `secret.delete`
（按名字存取数据密钥和 WebDAV 密码）。Swift 回复不了时回错误，本次操作失败，下一轮再做。
没有回复的请求会让工作线程一直等，所以应用退到后台或系统收回后台时间时调用 `stop`。

## 4. 快照与应用

**快照**是本机配置的原样描述，不含记录概念：

```json
{"revision": 41,
 "sources": [{"id": "…", "url": "https://…", "name": null, "intervalHours": null}],
 "pastedSources": [{"id": "…", "content": "…", "name": null, "replaces": []}],
 "rules": {"kinds": ["DOMAIN-SUFFIX"],
           "list": [{"kind": "DOMAIN-SUFFIX", "value": "example.com", "policy": "PROXY",
                     "noResolve": false, "enabled": true, "text": null}]},
 "dns": {"preset": "system", "settings": {}, "texts": null},
 "switches": {"blockQuic": false, "autoUpdate": true, "autoSelectFastest": false},
 "plugins": ["https://…"],
 "notLoaded": [], "unsaved": []}
```

完整字段见 `crates/client-sync-ffi/include/anixops_sync.h`。节点编辑的 `edits`、`downloaded` 随第 9 步剩下的部分加入。

- 读不出的部分写进 `notLoaded`（记录类型名），绝不写成空：订阅组未读出（`subscriptionsRead` 为假、设备重启后还没输入过密码时）时
  标 `source`、`pasted-source`、`node-edit`；规则或 DNS 文件解析失败时标 `rule` 或 `setting`。现在启动时的
  `try? load` 会把读失败变成空值，快照不能用那份内存值。
- 省略某个部分即读不出。规则和 DNS 文件从未保存过或丢失是空，同时在 `unsaved` 里列出类型名。Rust 读基线时忘掉
  这些类型的记录（`setting` 只忘 DNS 两项），下一次应用把它们补回来，缺失不算删除；读基线之后才丢失的，本轮按
  读不出处理。

**应用**：Rust 把记录换算成对本机的操作（增删改订阅、某组的全部节点编辑、完整的有序规则列表、DNS、开关），带上
快照的 `revision`。Swift 在主执行器上核对 `revision`，不一致（用户在中间改过）就回错误、什么也不改；一致则写入。
所有改动同步内容的入口都要让 `revision` 增加（现在 `renameSubscription`、`setUpdateInterval`、`updateLocalRules`、
`applyDns` 等并不经同一个队列，不能靠 `profileWrites` 当 `freeze`）。

写完 Rust 再要一次快照，像 `client-core` 的 `reflected` 那样逐项比较，得出已应用标识；写钥匙串或文件失败的部分
自然不在其中。写隧道配置、重连在写入之后照现有路径做；它失败不撤销已保存的配置。桌面的“引擎启动失败则回滚、
一小时内不再试”在 Apple 上没有对应时机（引擎在扩展里启动），改为应用前用现有的逐项校验拦下。

## 5. 记录映射与要补的数据

| 记录 | 生成与应用 | 要补的 |
| --- | --- | --- |
| `source` | 地址逐字保存记录里的字符串（用户输入的也不在生成记录时改写）；`name`、`intervalHours` 只发用户设过的 | 订阅组增加 `userName`、`userIntervalHours`、“尚未下载”。存量数据：名称等于域名、间隔为 24 视为未设 |
| `pasted-source` | `content`、`name` | 导入时保存原文。存量粘贴组没有原文，留在本机；单节点不同步 |
| `node-edit` | 与 `node-edits` 同义：改名、服务器、端口，或 `removed`；连带删除的 `via` 节点各记一条 | 订阅组保存服务器给的节点加一层编辑（含停放项），生效节点由两者得出。存量的直接改动留在本机，下次更新照旧丢弃 |
| `rule` | 一条一记录；规则列表生成 `RULE-SET,<地址>,<策略>` | 见下 |
| `setting` | 五项同桌面 | 见下 |
| `plugin` | 只有地址 `url`；应用时只按地址记下一个关闭、没有内容的扩展，本机下载并审阅后才能打开（[设计](cloud-sync.md)） | 尚未排入下面的步骤；未接入前记录原样带着走 |

**订阅**：

- 应用来的订阅建成没有节点的组，立即到期下载（手动更新的组也下载第一次），不抢当前组。下载前的节点编辑照记录
  保存，下载后再生效；节点删除按桌面规则等下载后检查。
- 开着同步时更新订阅，节点编辑移到停放项而不是删除，否则会作为删除同步出去。
- `http://` 订阅可以从其他设备同步来，Apple 因 ATS 下载不了：照常保存记录，界面说明。
- 名称按 `subscription_meta::clean_name`（64 个 Unicode 标量）校验；Swift 现在按字形簇截断，超出的名称会被其他端拒收。

**规则**：

- `rules` 与 `subscriptions` 合成一个有序列表：存量按“规则在前、订阅在后”。规则列表能排在规则之间，所以订阅项
  应用后可能进入 `rules` 数组（种类 `RULE-SET`），界面要能显示；列表的自定名称不同步。
- 匹配键由 `desktop_dns::rules::parse` 得出。Apple 的录入会改写大小写等，应用来的规则必须保存记录的原文 `text`，
  生成时语义没变就发回原文，否则会被看成删一条加一条。
- 本机引擎不接受的类型不应用；不在基线里，因此也不会生成删除。`bypassLAN`、数据列表、设备名不同步。
- 停用：停用状态随规则同步（记录加 `enabled: false`，启用时不写该字段）。桌面和 Android 已支持：`enabled` 是受管字段，
  停用的规则写成 `#~` 开头的注释行（见 [cloud-sync.md](cloud-sync.md)「`client-core` 的映射」）。
  停用的规则**不得**从快照里去掉，那等于在所有设备上删除它。

**DNS 与设置**：

- Apple 增加 `preset` 字段。没有记录且本机 DNS 非空时记为 `custom`；收到 `system` 则保留本机文本但不生效。
  `encrypted` 由 Rust 给出对应配置。
- `dns-custom` 的三段文本与结构互转放在 Rust（`desktop_dns::custom`）。保存收到的原文 `texts`，结构没改就原样发回，
  保住注释与排版，也避免反复改写。Fake-IP 仍是本机设置。
- 两边能力不同：Apple 只有一个后备服务器（桌面最多 4 个）；服务器名桌面限 32 个字母、数字、`-`、`_`，Apple 允许
  `.` 且到 128。收到表达不了的值不应用；Apple 一侧的校验收紧到桌面的规则，存量超出的标 `setting` 记录 `dns-custom`
  为读不出。`LocalSet` 只能按类型标记，所以这时整个 `setting` 类跳过；实现时应提示用户改名。

## 6. 钥匙串与文件

- 钥匙串用新服务名，`AfterFirstUnlockThisDeviceOnly`（后台刷新时设备可能锁着）、不经 iCloud 同步。**显式指定 App
  自己的访问组**（`<前缀><Bundle ID>`，同 `PhoneLinkStore`）：默认组是与扩展、Widget 共享的 `networkcore.shared`。
  macOS 用数据保护钥匙串。
- 只有 `errSecItemNotFound` 算没有，其他状态都是错误；不重建、不删除。
- 数据目录在 App 的 Application Support 下（不放 App Group），整个排除备份。副本和基线含订阅地址与节点原文，
  用钥匙串里的本机文件密钥加密（XChaCha20-Poly1305）。密钥在而文件不在（重装）即按新设备加入；文件在而密钥丢了按
  没有副本和基线处理。
- 写文件用临时文件、fsync、改名、fsync 目录，满足 `LocalStore` 对保存的要求。

## 7. 体积、进程与证书

- 只进两个 App。Argon2id 默认要 64 MiB（文件里的参数最高接受 128 MiB），不能进扩展。
  `check-extension-isolation.sh` 增加 `NetworkCoreSync`、`AnixOpsSync`、`anixops_sync_`。
- 新框架自带 Rust 标准库、`reqwest`、TLS 和加密代码，预计数 MB，很可能超过 `AnixOpsView` 用的 3 MB 门槛。
  打包 PR 里实测，见待定问题 1。
- iOS 没有读取用户或 MDM 根证书的接口，`with_roots` 在这里帮不上；`rustls-native-certs` 在 iOS 上读不到系统库。
  建议只在本 crate 的 HTTP 客户端上用系统校验（SecTrust，评估 `rustls-platform-verifier`，须登记依赖），见待定问题 2。
  macOS 现有做法可用。
- iOS 只在前台和系统给的后台刷新时间里同步，不承诺及时。

## 8. CI 验证

- Linux（PR 与合并队列）：`client-sync-ffi` 经 C 函数测试，假宿主回复请求、`MemoryStorage` 代替服务器（仅测试构建）；
  覆盖停止时释放等待、拒绝应用、panic、`notLoaded`。映射样例放 `crates/client-sync-host/fixtures`：快照 → 记录、
  记录 → 操作，含与桌面映射的往返；规则和 DNS 原样往返；同一订阅内容在桌面解析与 `node-import` 下节点标识一致。
- macOS（夜间与发版，PR 不跑）：Swift 读同一批样例、应用到临时目录和假钥匙串；链接、扩展隔离、体积打印。
  建议每晚只合一个涉及 Apple 的 PR，夜间失败好定位。
- `classify-changes.sh`：`client-sync`、`client-sync-webdav`、`client-sync-host`、`client-sync-ffi`、`desktop-dns`、
  `subscription-meta` 的改动要触发 Apple 作业（现在 `crates/*` 默认不触发），`classify-changes.test.sh` 加用例。
- 新 crate 在 `docs/MAINTAINERS.md` 登记行与允许依赖。

## 9. PR 顺序

1. 本文档。
2. 抽出 `client-sync-host`（纯移动，`client-core` 行为与测试不变）。
3. `client-sync-ffi` 与 Linux 测试（下述只含开关的范围之后已扩大，见第 9、10 步）。副本与基线的加密文件（§6 的文件部分）已在这里实现；快照和应用只有开关
   `block-quic`、`auto-update-subscriptions`、`auto-select-fastest`（不需要新的 Apple 数据模型），其余记录不在
   `managed` 里，原样带着走；第 9、10 步逐类加入。请求与回复的 JSON 见 `crates/client-sync-ffi/include/anixops_sync.h`。
4. `AnixOpsSync` 打包、隔离检查、体积实测：`build-sync-xcframework.sh`，夜间与发版的 “iOS and macOS Release compile”
   作业最后一步打包三个切片，各切片框架二进制的字节数写进日志和运行摘要（“AnixOpsSync framework size”）。不改
   `Package.swift`、`project.yml` 和发版流程：第一个链接它的步骤把打包加进 `build-ios-runtime-xcframework.sh`（需要时在
   `apple-ios-runtime` 预编译），并在产物检查里要求两个 App 各含一份。
5. 系统证书校验。
6. 钥匙串与加密文件。
7. Apple 数据模型：节点编辑覆盖层与停放。
8. 订阅的用户名称与间隔、尚未下载、粘贴原文。
9. 订阅与节点编辑的快照和应用（先有节点标识一致性样例）。订阅、粘贴链接和插件地址的 Rust 一侧已完成；节点编辑
   未映射（记录原样带着走），随它把校验与应用移出 `client-core`。
10. 规则（桌面与 Android 的停用状态已完成）、DNS 预设与原文、开关：Rust 一侧已完成。Swift 一侧（数据模型、
    快照与应用）随第 7、8、11 步。规则列表超过其他端上限（1000 条、20 个规则订阅）或有一条其他端读不出时，
    本机整类不同步；界面要说明。
11. 两个应用启动服务（默认关，没有入口）。应用须在开关所在的偏好存储里保存“配置已初始化”标记（同步关闭时随配置写入，
    `sync_status` 为已开启时缺失了也不补写）；标记缺失时快照把 `setting` 记入 `notLoaded`，偏好被重置后不会把默认值
    当作用户的选择推送出去。某部分从读不出变为可读时调用 `local_changed`。
12. 界面、隐私说明、`network-behavior.md`、功能对等清单，与其他平台一起上。

## 10. 待定问题

1. **应用体积上限。** 增长多少可以接受？超出时的选择：与 `AnixOpsView` 合成一个只进 App 的框架以共用标准库；
   或试静态链接（同 apple-client-view §2.3 的链接试验）。
2. **iOS 的私有或自签证书是否首发必须。** 不必须则首发只用内置 Web 根，PR 5 推后；界面对 `Certificate` 错误给出说明。
