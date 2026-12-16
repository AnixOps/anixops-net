# 兼容与过渡代码登记表

本表登记仓库里现存的兼容、遗留（legacy）和过渡代码：为旧版本数据、旧版本的核心或扩展、旧内核引擎或迁移期而存在的实现。每一项写明位置、存在原因和移除条件，防止兼容代码无期限累积。模块边界与评审责任见 [MAINTAINERS.md](MAINTAINERS.md)。

## 规则

1. 新增兼容或过渡代码（旧格式读取、旧路径回落、针对旧版本核心或内核的版本判断、迁移步骤、`#[deprecated]`、构建垫片）必须在同一个 PR 里在本表新增一行，写明位置、原因和移除条件。
2. 移除条件写成可判断的事实：某个客户端或内核版本、某个日期、或某类旧数据与旧对端不再存在。没有依据时写「待定」，并在 PR 描述里说明为什么现在定不了；「待定」项每个小版本发布前复查一次。
3. 移除条件满足后，删除代码、测试和本表对应行，在 `changelog.d/` 写 `removed` 片段（见 `changelog.d/README.md`）。清理冗余代码前先按 `AGENT.md` 核对调用关系。
4. 条件已满足而代码仍在的行，状态写「已逾期」，不得悄悄延期；要延期先改本表的条件并说明原因。
5. 本表只登记有代码或文档依据的条件；「依据」一列给出来源。

## 登记

| 路径 | 为什么存在 | 移除条件 | 状态 | 依据 |
| --- | --- | --- | --- | --- |
| `crates/client-core/src/backend/mesh_proxy.rs`、`impl_control.rs` | 旧本地代理缺少共存能力时沿用原有 `unsupported` 应答，禁用组合操作 | 最低支持的桌面内核和宿主均实现扩展能力查询后移除旧应答分支，保留显式不支持及异常应答检查 | 在用 | [桌面代理与组网共存设计](architecture/mesh-client.md) |
| `crates/client-core/src/backend/legacy_windows.rs`；`apps/windows-service/src/lib.rs`（`legacy_dir`、`legacy_windows::migrate`） | 旧 Windows Tauri 客户端（1.0.4 为最后一版）把状态存在 `%ProgramData%\AnixOps\NetworkCore`；服务首次启动时只读地把订阅、节点选择、规则、DNS、解密根搬到新存储，已有新存储时不做任何事 | 待定（文档只要求原生预览版发布后、正式切换前做一次真机核对，没有写移除条件） | 待定 | 文件头注释；`docs/architecture/desktop-native.md` 1b-2；`docs/manual-intervention.md`「Windows 旧版数据搬运的真机核对」；`docs/debug-mode.md`（Tauri 客户端已删除） |
| `apps/windows-native/src/AnixOps.Net.Presentation/Mesh.cs`、同目录的 `MeshForms.cs` 和 `MeshControl.cs`、`apps/linux-native/src/mesh/edit.rs`（`canEdit`） | 缺少编辑标志时隐藏入口。编辑表单未明确返回 `fieldEdits: true` 时不打开编辑窗口，提示更新本机服务。服务未返回监听字段时隐藏端口栏，提交时省略该字段。Windows 连接的服务不支持 `view.mesh_form` 或未返回改动字段列表时，依赖该命令的表单禁止提交，提示检查服务并允许重试 | 支持的最低服务版本始终返回编辑标志、`fieldEdits: true` 和监听字段并支持按字段校验和保存 | 保留 | [组网命令](architecture/mesh-client.md) |
| `crates/client-core/src/backend/mesh/status.rs`（`auto_address_accepted`、`kernel_accepts`、`address_missing`）以及 `client-view` 的 `mesh_address.rs`（`autoAddress`、`hintId`）、目录 `mesh.add.address_hint_required` | 本机内核的发布路径在互通用例 I22 通过前仍拒绝空虚拟地址：用内核自己的网络配置校验探测它是否接受空地址的 `legacy` 网络（只校验，不启动，不经发布闸门的写入路径），不接受时空地址继续报 `address_missing`，添加与编辑表单也不提供留空（`view.address_plan` 的 `address_missing`、必填说明）；接受后自动地址随内核升级自动生效，不需要再发版 | 内核发布路径接受自动地址（核心仓库 `MeshConfig::validate` 不再拒绝空地址）并升级本仓库固定的内核版本后，删除探测、`autoAddress` 参数与「必填」说明词条，空地址对 `legacy` 网络不再算缺失；Apple 端 `MeshNetworks.swift`、`TunnelMeshOutcome.swift` 中镜像 `address_missing` 的代码同时调整 | 保留 | 内核 `docs/architecture/mesh-module.md`（`node.address`）、`docs/mesh-interop.md` I22 |
| `crates/client-core/src/backend/mesh.rs`（`is_legacy_plain`、`SEALED_FILE` 的读取回落） | Android 上旧版本把组网网络列表存成明文文件；新版本读取一次、用钥匙库密钥封存并删除明文 | 待定（没有写旧版本范围） | 待定 | `mesh.rs` 注释 |
| `crates/client-core/src/backend/mesh.rs`（`default_listen`、`with_listen_defaults`） | 默认监听端口出现之前保存的网络，加入时补上端口并写回；旧形式的网络按完整节点处理，迁移可重复执行 | 待定 | 待定 | `mesh.rs` 注释与测试 `a_saved_network_from_the_old_form_becomes_a_full_node_and_the_migration_is_idempotent` |
| `crates/desktop-dns/src/lib.rs`（`DnsPreset::Split`、`adopt_legacy_split`、`LEGACY_SPLIT_*`）；`crates/client-core/src/backend/mod.rs` 的调用 | 公开版去掉了「国内外分流」预设；保存过它的状态首次读取时转成内容相同的「自定义」DNS | 待定（文档说明首次启动转换，没有写何时不再读取旧状态） | 待定 | `desktop-dns/src/lib.rs` 注释；`docs/no-presets.md` |
| `crates/anx-license/src/lib.rs`（`migrate`）；`apps/ios/Sources/NetworkCoreBridge/AnxLicense.swift`（`Legacy`、`fromKeychainValue`） | 2026-11-19 之前所有来源共用一个设备密钥、许可证和状态；之后每个来源一把密钥，旧状态归给最新来源，没有来源的直接删除 | 待定（注释写明是 2026-11-19 前的客户端，没有写截止） | 待定 | 两处文档注释 |
| `crates/client-core/src/backend/tun.rs`（`OwnDevice` 的 `plan`/`record`、`TunEngine::plan_routes`/`record_routes`）；`engine/mesh_only_host.rs`（Linux 的 `finish_routes`、`DnsWork::apply`、`RouteWork.routes`）；`Backend::apply_mesh_routes`/`finish_mesh_routes` | Linux 守护进程的路由与名称写入改由共存适配器控制器接管（`mesh_adapter_drive`），旧的逐设备计划不再被调用；Windows 服务也已改走控制器（T11），`RouteWork.dns`/`DnsWork`/`apply_routes`/`apply_mesh_routes`/`finish_mesh_dns` 现在两个平台都不再调用，仅因删除需连带改测试而暂留 | 删除这些路径、`DnsWork`、`apply_routes`、`apply_mesh_routes` 与相关测试（两个平台都已不调用）| 待办（C3d，T11 后可做） | `docs/architecture/mesh-client.md` 的共存说明 |
| `crates/client-core/src/backend/mesh_adapter_drive.rs`（`Drive::apply` 的 `extra_block`、`DriveHost::block`/`unblock`） | 内核的 `AdapterController::update` 在候选变更失败时回滚到上一个已确认的方案（例如首个方案失败时回到空方案），该方案不路由候选的范围，而控制器此时保持 `Ready` 且不加阻断，流向这些范围的流量会走默认路由；客户端在守护进程一侧自己加阻断，直到下一次变更成功 | 内核 `AdapterController` 在回滚后阻断未被覆盖的候选范围（after core AdapterController blocks uncovered candidate ranges on rollback）后，删除客户端自己的阻断及其测试 | 待办 | `docs/architecture/mesh-client.md`「Linux 共存」的失败一节 |
| `crates/desktop-mitm/src/mappings.rs`（`Stored::migrate`） | 旧版映射文件只有 `hosts`，读取时转成域名列表 | 待定 | 待定 | `mappings.rs` 注释 |
| `crates/desktop-mitm/src/capture.rs`（`remove_legacy_open_dir`） | 早期版本把打开的响应体写到 `<temp>/anixops-net-bodies`，权限宽松；新版本在属于本用户时清空并删除 | 待定 | 待定 | `capture.rs` 注释 |
| `crates/client-health/src/crash.rs`（导出诊断时再脱敏一次） | 旧版本写的崩溃报告可能未脱敏，导出时再脱敏一次 | 待定 | 待定 | `crash.rs` 注释 |
| `apps/ios/Sources/NetworkCoreBridge/MeshListen.swift` | macOS 旧表单固定写入接入端角色，已加入的网络在没有显式监听时迁移为完整节点 | 所有支持的升级来源及可恢复的隧道配置均不再含旧表单写入的接入端配置 | 保留 | [默认监听](architecture/mesh-client.md#默认监听) |
| `apps/ios/Sources/NetworkCoreBridge/MeshListen.swift`（默认监听逻辑：选端口、`relay:false`、`portIsFree`） | Apple 尚未接入共享层，Swift 重写了 `client-core` 的 `default_listen`，两边由夹具 `crates/client-core/fixtures/mesh-listen.json` 对齐 | Apple 接入共享层（client-view）后移除 | 保留 | `crates/client-core/src/backend/mesh_listen_tests.rs`、`MeshListenTests.swift` |
| `apps/ios/Sources/NetworkCoreBridge/MeshKeyStore.swift`（`legacy`、`deleteLegacy`） | core#406 之前的版本把组网私钥存在共享钥匙串；新版本首次读取时迁入专用访问组并删除共享副本，面板登记的公钥保持有效 | 待定 | 待定 | `MeshKeyStore.swift` 注释；`docs/architecture/mesh-client.md` |
| `apps/ios/Sources/NetworkCoreBridge/MeshNetworks.swift`（组网表单比较、校验与按字段合并 `applying(to:from:)`）；`apps/ios/Sources/NetworkCoreAppHost/MeshModel.swift`（`editAccessError` 的托管、所有者与未加密判断，`editNetwork` 的保存前检查） | 通过 `MeshViewTests` 使用共享样例约束 Swift 表单行为；`MeshEditTransactionTests` 约束先改运行实例、再写盘、失败回滚的顺序 | T9 接入共享层并通过同一套样例后移除重复逻辑 | `release/1.3` 切出后 | `docs/MAINTAINERS.md`；`crates/client-view/fixtures/cases.json` |
| `apps/ios/Sources/NetworkCoreBridge/SubscriptionGroup.swift`（`migrating`）；`apps/ios/Sources/NetworkCoreAppHost/TunnelController.swift` 的调用 | 订阅分组出现之前保存的节点库，迁移成唯一且启用的分组 | 待定 | 待定 | `SubscriptionGroup.swift` 注释 |
| `apps/ios/Sources/NetworkCoreAppHost/TunnelController.swift` 及同目录 `TunnelController+Subscriptions.swift`、`TunnelController+Profile.swift`、`TunnelController+Status.swift`（旧引擎与旧扩展回落：旧引擎改用重启隧道、旧扩展用运行状态里的旧版组网读取、旧版本保存的非 HTTPS 分组等） | App 与网络扩展、引擎可能不是同一版本：新命令旧端不认识时退回旧做法 | 待定（随引擎与扩展版本同时升级的约束没有写成条件） | 待定 | `TunnelController*.swift` 注释（多处「an older engine / extension」） |
| `crates/client-view/src/mesh.rs`（`network.deviceManaged` 缺失按 `false`）；`apps/ios/Sources/NetworkCoreBridge/MeshView.swift`（`names` 缺失）；`apps/windows-native/src/AnixOps.Net.App/Pages/MeshPage.xaml.cs`（旧服务按状态推断可用操作）；`apps/windows-native/src/AnixOps.Net.App/MainWindow.xaml.cs`（旧核心不认识的命令） | 兼容旧内核引擎与旧核心服务：字段缺失时按旧行为处理，命令失败时用文字说明 | 待定；文档记录 `deviceManaged` 缺失对应内核 0.4、0.5 的旧引擎，新内核总是给出 | 待定 | `docs/architecture/mesh-client.md`；各处注释 |
| `apps/ios/Sources/NetworkCoreBridge/MeshCoexistence.swift`（`MeshProxyCoexistence` 的能力与状态应答、`MeshAdapterLedger` 的候选与回滚判断） | Apple 尚未接入共享层，Swift 重写了 `client-core` `backend/mesh_proxy.rs`、`mesh_only.rs`（`with_local_proxy_feature`）的 `mesh_local_proxy` 与 `mesh_adapter` 应答形态，供 macOS 「仅系统代理」与组网共存（1.4，`architecture/mesh-client.md`） | T9b-2 完成后（Apple 经共享层取得这些应答） | T9b-2 | `MeshCoexistenceTests` 对照共享层的应答字段 |
| `apps/ios/Sources/NetworkCorePacketTunnel/PacketTunnelProvider.swift`（`watchMeshRoutes` 的封口）；`apps/ios/Sources/NetworkCoreBridge/MeshCoexistence.swift`（`MeshInboundGuard.seal`） | macOS 「仅系统代理」下组网设置被拒时，封口靠系统仍接受只含路由的设置（范围留在隧道内，由防护丢弃）；系统连路由都拒绝时，扩展自己无法拦住往该范围的包，它们走普通出口。内核侧的暂存加入与候选确认前拦截尚未接入 | 内核提供暂存加入与候选确认前拦截接口且 Apple 接入（1.4.0 发布前关闭；未关闭则 `docs/system-proxy.md` 的该句改回「目标」） | T11（kalijerry） | `docs/architecture/mesh-client.md`「桌面代理与组网共存」；`docs/system-proxy.md` |
| `apps/windows-native/src/AnixOps.Net.Presentation/CoreCompat.cs`；`apps/linux-native/src/core_compat.rs`；`apps/windows-native/tests/AnixOps.Net.Presentation.Tests/CoreCompatTests.cs`；`crates/client-cli/src/channel.rs`、`exit.rs`（旧核心不认识命令行角色） | 窗口和核心是分开的程序，可能版本不一致（旧安装的服务或守护进程在窗口更新后仍在运行）；版本不一致时明确提示，而不是让开关无效；命令行工具遇到旧核心时报协议错误 | 待定（这是长期的版本不一致保护，不是一次性迁移；若改为窗口与核心同时升级则可移除） | 长期，待定 | 各文件头注释 |
| `.github/scripts/windres_compat.rs`、`.github/scripts/rc_compat.rs` 及 `ci.yml` 中的 windres 垫片步骤 | Windows GNU 目标构建需要的 `windres`、`rc` 垫片 | 待定 | 待定 | `ci.yml` 步骤名「windres compatibility shim」；`.github/scripts/classify-changes.test.sh`（列出 `rc_compat.rs`） |
| `.github/scripts/build-ios-runtime-xcframework.sh`（组网连接决策静态库） | Apple 客户端先引入 `client-view` 的组网连接决策，通过单文件编译沿用现有内核运行时打包流程 | iOS、macOS 的所有打包路径改用共享客户端库提供的组网连接决策 C ABI | 过渡 | `docs/architecture.md`「共享层优先」 |
| `crates/client-core/src/backend/mesh/bidirectional.rs`（`carry_flags`） | 路径条目省略 `bidirectional` 时沿用已保存的同目标取值：Apple、Android 尚未显示「双向」选项，它们重建路径列表时不会把双向路径改成单向 | Apple 与 Android 都显式发送 `bidirectional` 之后移除，省略即视为单向 | 过渡 | `docs/architecture/mesh-client.md`「双向路径与双向途经点」 |

## 非代码的兼容约定（供移除时对照）

- Android 原生应用沿用 Tauri 应用的包名 `io.anixops.net.android` 和数据目录 `files/anixops-net`，签名相同时可直接覆盖安装并保留数据（`apps/android-native/README.md`）。条件待定。
