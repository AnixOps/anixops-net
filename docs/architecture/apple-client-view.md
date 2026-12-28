# 苹果端接入共享层 client-view 的设计

状态：设计已审定（1.4 T9a，只有文档，没有代码）。核对基准：main `1153add`。落地由 T9b 分几个 PR 完成，见「迁移步骤」。

T9b-1 进展（2026-12-16）：`crates/client-view-ffi`（net #758）与 Apple 打包、`NetworkCoreView` 目标、`ClientViewFixtureTests`、`check-extension-isolation.sh` 已按本页实现；按用户决定 D4，1.4.0 先用 Swift 镜像，本接入不在 rc 关键路径上。§2.3 的链接试验、§2.6 的体积实测和 §7 第 4 条（并入 `NetworkCoreMeshC`）要等 Apple 夜间作业的结果，写回本页；在那之前本页的数字仍是估算。

背景：[架构 §5「共享层优先」](../architecture.md)规定，自 1.4.x 起客户端逻辑只在 Rust 共享层写一次，平台只写界面，
Apple 端「从组网开始接入共享层，不改变 Packet Tunnel 的进程边界」。本页回答怎么接：iOS 应用与原生 macOS 应用
（`NetworkCoreMac`，同在 `apps/ios`）怎样调用 `crates/client-view`，先迁组网页，再删手写移植。

## 1. 现状

### 1.1 其他平台怎么调 `view.*`

`client-view` 的入口只有一个：`client_view::invoke(command, &args)`，命令名以 `view.` 开头，入参和答复都是 JSON，
无状态，不碰磁盘和网络。`Client::invoke`（`crates/client-core/src/client.rs`）先问它，不认识的才交给核心自己的命令。
`crates/client-view/fixtures/cases.json`（199 条样例，其中 65 条是 `view.mesh_*`）是唯一的契约，Rust 的测试跑全部，
并检查每个命令都有样例。

| 平台 | 通路 | 谁调 |
|---|---|---|
| Linux | 窗口经本地套接字（`client-ipc`）问守护进程，守护进程里是 `client-core` | `apps/linux-native/src/mesh/*.rs` |
| Windows | 窗口经命名管道（`client-ipc`）问服务，服务里是 `client-core`；C# 的 `AskAsync("view.mesh_members", args)` | `AnixOps.Net.Presentation/Mesh*.cs`，测试读 `cases.json` |
| Android | JNI：`NativeCore.nativeInvoke(command, argsJson)`（`apps/android-native/rust`）进同进程的 `client-core`；答复是信封 `{"ok": ...}` 或 `{"error": "..."}`（`Envelope.kt`） | `Core.kt`（`call("view.mesh_entry", …)`） |

三者共同点：命令名与 JSON 相同；`view.*` 不需要客户端状态；窗口自己用答复里的 id 和值拼界面文字。
Windows 与 Linux 是经服务调用，Android 是进程内调用；Apple 没有后台服务，只能是进程内调用，和 Android 同型。

### 1.2 Apple 应用的结构

- `apps/ios/project.yml`（XcodeGen，生成的工程不提交）：`NetworkCoreApp`（iOS 应用）、`NetworkCoreMac`（原生 macOS 应用，
  源码在 `Sources/NetworkCoreMac`，共用 `NetworkCoreAppHost`）、扩展 `NetworkCorePacketTunnel`（iOS）、
  `NetworkCoreMacTunnel`（macOS 系统扩展）、`NetworkCoreWidget`。
- `Package.swift` 的 Swift 包 `NetworkCoreIOS`：目标 `NetworkCoreBridge`（扩展和应用都链接）、`NetworkCoreApp`、
  `NetworkCoreBridgeTests`。`swift test`、`swift build` 在 CI 的 `swift` 作业（`macos-26`）里跑，作业不装 Rust，不依赖任何 xcframework。
- Apple 不使用 `client-core`：Swift 自己保存状态、生成引擎配置；引擎是内核的静态库
  `NetworkCoreRuntime.xcframework`（`engine-embedded` 与 `node-import`，`.github/scripts/build-ios-runtime-xcframework.sh`）。
  扩展用它跑隧道；应用只用它做订阅导入、延迟测试等，不跑隧道（`project.yml` 注释）。
- 已有一条窄通路（net #696，T9b-1 起并入 `AnixOpsView`，下文为并入前的状况）：`crates/client-view/src/mesh_connection.rs` 单文件、无依赖，由 `build-ios-runtime-xcframework.sh`
  直接用 `rustc` 编成 `libnetworkcore_mesh.a`，以模块 `NetworkCoreMeshC`（头文件 `crates/client-view/include/mesh_connection.h`）
  供两端 App 判断组网时能否连接。它只适用于不依赖其他 crate 的单个函数，`view.*` 需要 serde 与整个 crate，不能照此扩展。
- CI：`apple-ios-runtime` 作业按 5 个目标（`aarch64-apple-ios`、`aarch64-apple-ios-sim`、`x86_64-apple-ios`、两个 darwin）并行
  编译 `libengine_embedded.a`，`ios-xcode-build` 与 `apple-release-compile` 下载后打包（`NETWORKCORE_RUNTIME_PREBUILT_DIR`），
  这两个作业不编译 Rust。该静态库在 main 的一次运行（run 49002147035）里：iOS 设备 187 MB、macOS 单架构 190 MB（`.a` 归档大小，不是链接后的体积）。
- 内存：iOS 扩展有系统内存上限（`docs/manual-intervention.md` 记为约 50 MB），扩展自己读 `phys_footprint` 与 `os_proc_available_memory`
  并写进诊断指标（`PacketTunnelProvider.memoryFootprint`、`anixops_extension_memory_available_bytes`）。

### 1.3 要替换的手写代码

| 手写代码 | 规模 | 对应的共享层 |
|---|---|---|
| `Sources/NetworkCoreBridge/MeshView.swift`（`MeshView`：`entry`、`members`、`subnets`、`paths`、`region`、`notices`、`latencyTone`，另有 `markSaved`、`stripV04`、`duplicateNetworks`、`hasUnmanagedAddress`） | 1081 行 | `view.mesh_*`（七个命令）与 `client-core` 的 `mark_saved`、`strip_v04`（后两者在 `client-core`，不在 `client-view`） |
| `Sources/NetworkCoreBridge/MeshDirect.swift`（直连与中转：`members[].direct`、`self.nat.type`） | 96 行 | 共享层**没有**。Windows（`MeshDirect.cs`）、Linux（`mesh/detail.rs`）也各写了一份（Android 已改用 `view.mesh_direct`，手写副本已删除） |
| `Tests/…/MeshViewTests.swift`、`MeshDirectTests.swift` | 382 + 86 行 | `cases.json` 与 Rust 单元测试 |
| 调用方：`NetworkCoreAppHost/MeshModel.swift`、`MeshViews.swift`、`MeshDirectRows.swift`、`MeshPathSheet.swift`；`NetworkCoreMac/MacMeshOverview.swift`、`MacMeshPaths.swift`、`MacMeshTables.swift` | 7 个文件 | 只改调用方式，界面不动 |

文字与颜色不在共享层（答复只带 id 和值），所以 `MeshModel` 里的文案映射、`MeshObject`（按键读 JSON）保留。

## 2. 方案

### 2.1 总览

```text
Swift 界面（NetworkCoreAppHost / NetworkCoreMac）
  └─ NetworkCoreView（新的 Swift 目标，只有应用链接）   ClientView.invoke("view.mesh_members", args)
       └─ C ABI（3 个函数）──▶ crates/client-view-ffi（新）──▶ client_view::invoke
                                                              └─ 仅依赖 client-view（serde_json、url）

Packet Tunnel 扩展 / macOS 系统扩展 / Widget：不依赖 NetworkCoreView，不链接新库
```

不使用 `client-core`：Apple 不走客户端服务层，也没必要——`view.*` 不要客户端状态，`client-core` 会把 `engine-embedded`
再拉进应用，与扩展用的运行时重复。

### 2.2 C ABI 与 JSON 契约

新增 crate `crates/client-view-ffi`（只依赖 `client-view`），导出三个符号，头文件 `anixops_view.h` 随 crate 提交：

```c
uint32_t anixops_view_abi_version(void);
char *anixops_view_invoke(const char *command, const char *args_json);  // 返回信封；用完交给 free
void anixops_view_free(char *answer);
```

- 契约与 Windows、Android 相同，不新增命令名：`command` 是 `view.xxx`；`args_json` 是命令的参数对象（空串或 `null` 按 `{}`）；
  答复是 UTF-8 的 `{"ok": 答案}` 或 `{"error": "原因"}`，与 `apps/android-native/rust` 的信封一致。命令的增删只改 `client-view` 和 `cases.json`，
  FFI 一行不用动。
- 不暴露 `init`/`shutdown`、不持有全局状态、不回调、不起线程：Android 的 `nativeInit` 在这里没有对应物。
- `abi_version` 只在三个函数的签名或信封形状变化时加一；Swift 首次调用前核对，不一致则按 §2.7 的传输错误处理。
  应用和库同一次构建、同一个 commit，所以不会出现版本错配，核对只是防止打包错误。
- 参数和答复的 JSON 形状仍是现在 Swift 在用的 `[String: Any]`（`JSONSerialization`），`MeshObject` 不变。
  `view.mesh_region` 的 `capabilities` 直接传扩展给的原始 JSON，不再先解成 `TunnelMeshStatus.Capabilities` 再转回。
- 编译约束：该 crate 不得设 `panic = "abort"`（要靠 `catch_unwind` 把 panic 变成错误信封）；Rust 一侧不记录参数
  （快照里有设备名与地址）；不引入 `client-view` 以外的依赖，新增直接依赖须在 `docs/dependency-register.md` 登记（预计没有）。
- 例外（子网扫描，见 `docs/mesh-ui.md`「子网内的设备」）：同一入口另接 `scan.start`、`scan.status`、`scan.answer`（`src/scan.rs`，依赖
  `subnet-scan`）。扫描要用应用进程的套接字，因此这几个命令保留状态（进行中的扫描与最近一次引擎状态）并起线程；导出符号与信封不变。

### 2.3 打包：动态框架，只嵌入应用

应用已经链接内核的 Rust 静态库 `libengine_embedded.a`。再链接第二个 Rust 静态库，会带来第二份 Rust 标准库，
两份归档里的 `#[no_mangle]` 符号（如分配器和 panic 入口）有重复定义的风险。因此默认方案是：

- 把 `client-view-ffi` 编成 `cdylib`，打成 `AnixOpsView.framework`（动态库自带标准库，与引擎静态库互不可见），
  做成 `AnixOpsView.xcframework`（iOS 设备、iOS 模拟器、macOS 通用三个切片），由 `.github/scripts/build-client-view-xcframework.sh` 生成，
  不提交（与 `NetworkCoreRuntime.xcframework` 同）。
- 编译在 `apple-ios-runtime` 的每个目标腿里多一步 `cargo build -p client-view-ffi --release --target <triple>`：它不需要内核检出，
  只有两个依赖，不占用内核的缓存键，耗时远小于引擎。打包仍在 Xcode 作业里做，那两个作业依旧不编译 Rust。
  发布用的 profile 沿用脚本里的 `CARGO_PROFILE_RELEASE_LTO=thin`、`CODEGEN_UNITS=1`，并加 `opt-level = "s"`（只对这个 crate，通过环境变量，不改工作区 profile）。
- 备选：若 T9b-1 的试验证明两个静态库同时链接没有重复符号，就改用静态库，省去一份标准库和框架签名；
  判据是 CI 里 iOS 与 macOS 应用的 Xcode 构建和链接成功，且 `nm` 无重复定义。试验的结果写回本页，不靠推测定案。

### 2.4 Swift 一侧

- 新的 Swift 目标 `NetworkCoreView`（包产品，应用目标链接）：`ClientView.invoke(_ command: String, _ args: [String: Any]) throws -> Any`
  与对应的 `async` 版本，内部把参数序列化、调 C 函数、`defer { anixops_view_free }`、解信封。包内依赖二进制目标
  `AnixOpsViewRust`（`path: "Generated/AnixOpsView.xcframework"`），SwiftPM 与 Xcode 都能解析。
- `NetworkCoreBridge` **不得**依赖 `NetworkCoreView`：扩展、Widget 都链接 `NetworkCoreBridge`，依赖一出现，库就进了扩展。
  现在 `MeshView.swift` 放在 `NetworkCoreBridge` 里，随它删除后，扩展里也少一份不用的代码。
- `Package.swift` 改动要同步 `.github/scripts/verify-ios-package-manifest.sh` 里「目标名固定」的检查与
  `docs/architecture/ios-package-swift-*-contract.md` 两份合同文档（新增目标 `NetworkCoreView`、`NetworkCoreViewTests`、二进制目标）。
- `NetworkCoreApp` 与 `NetworkCoreMac` 的 `project.yml` 依赖加 `NetworkCoreView`；三个扩展目标不加。

### 2.5 对扩展的影响：内存为零，CI 如何证明

结论：对 Packet Tunnel 扩展（iOS）、macOS 系统扩展、Widget 的内存影响为零，因为库不进它们的进程映像：

1. 结构上：新库只由应用目标依赖；`NetworkCoreBridge`、`NetworkCoreShared` 与各扩展目录不引用 `NetworkCoreView`，iOS 与 macOS 的扩展是独立进程，
   应用的动态库不会被扩展加载。扩展的运行内存（`phys_footprint`）只由扩展自己的映像决定。
2. 由 CI 证明（T9b-1 起，三道检查，任何一道失败即整个 Apple 作业失败，不设跳过）：
   - 静态：新脚本 `.github/scripts/check-extension-isolation.sh`（在 `swift` 作业里跑，几秒）解析 `project.yml`，断言 `NetworkCorePacketTunnel`、
     `NetworkCoreMacTunnel`、`NetworkCoreWidget` 的依赖里没有 `NetworkCoreView`、`AnixOpsView`，并断言 `Sources/NetworkCorePacketTunnel`、
     `Sources/NetworkCoreMacTunnel`、`Sources/NetworkCoreWidget`、`Sources/NetworkCoreShared`、`Sources/NetworkCoreBridge` 里没有
     `import NetworkCoreView` 和 `anixops_view_`。
   - 产物：`ios-xcode-build`（以及 `apple-release-compile`）构建后，对每个扩展包执行 `otool -L`（链接的库里没有 `AnixOpsView`），
     检查扩展包的 `Frameworks/` 不含 `AnixOpsView.framework`、符号表里没有 `anixops_view_`；对应用包断言恰好含一份。
   - 体积：脚本把每个扩展主程序的字节数写进日志，并与同一作业对基线提交（`origin/main` 的上一次成功运行的日志值）比较，不得变大；
     删除 `MeshView.swift` 后它应当变小。比较值来源与读取方式在 T9b-1 的 PR 里写明，缺基线时只记录不失败，并在 PR 里标注。
3. 运行期内存的现有遥测（`anixops_extension_memory_available_bytes`、`DeveloperReport` 的内存行）不变，不需要新增。

### 2.6 体积

| 项 | 估算 | 依据 |
|---|---|---|
| `client-view` 本身 | 约 0.3–0.6 MB / 每个架构 | 约 4,200 行 Rust，依赖 `serde_json`、`url`（含 IDNA 表）；`opt-level = "s"` 加 thin LTO |
| 动态库自带的 Rust 标准库 | 约 0.3–0.5 MB / 每个架构 | 只用到字符串、集合、`catch_unwind`，其余被 `-dead_strip` 去掉 |
| iOS 应用（arm64） | 约 +1 MB | 以上相加 |
| macOS 应用（通用二进制，两个架构） | 约 +2 MB | 以上乘二 |
| 被删除的 Swift | 约 −0.2 MB（`MeshView.swift` 1081 行、`MeshDirect.swift` 96 行） | 经验值 |

这些是估算，未实测：本页写作时不能在本机构建。**怎么量**：T9b-1 的 `build-client-view-xcframework.sh` 打印每个切片的 `ls -l` 与 `size -m`；
`ios-xcode-build` 对应用包主程序、`AnixOpsView.framework` 和扩展主程序各打印字节数，并把「应用主程序 + 框架」与基线提交的值相减，
这个差值是实测的体积影响，写进 T9b-1 的 PR 描述。对照：`libengine_embedded.a` 的归档大小是 187 MB，说明归档大小不能当作链接后体积，两者不可混用。

预算：`.github/artifact-budget.toml` 目前不覆盖 iOS 与 macOS 应用（CI 只做 Debug 与 Release 编译，不打包 IPA 或 DMG，见该文件头注释）。
本设计不改预算、不放宽任何门槛。若 T9b-1 实测差值大于 3 MB，先回到 §2.3 备选方案（静态库）再评估，而不是接受。
将来 Apple 产物进入预算文件时，基线取 T9b-1 实测之后的值。

### 2.7 线程与异步

- C ABI 是纯函数：无全局可变状态、无内部线程、可重入，任意线程可同时调用，不需要锁。
- 单次调用是 CPU 计算，成员几百条的快照在毫秒量级，主要开销是 Swift 一侧两次 `JSONSerialization`（序列化参数、解析答复）。
- 约定：派生数据由 `MeshModel` 在快照或筛选条件变化时算一次，存进属性；SwiftUI 的 `body` 里不调用 `ClientView`。
  `MeshModel.refresh` 本来就是每 2 秒一次的异步轮询，它在后台执行器上调用，再回主线程赋值（沿用现有的「相等不重复赋值」检查，避免无谓刷新）。
  搜索框输入触发的重算用「最新请求获胜」：调用带代数，过期结果丢弃，不排队。
- `ClientView.invoke` 提供同步版（非隔离、线程安全，给测试和小数据用）和 `async` 版（离开主线程执行）。
- CI 里加一个负载测试：成员 500 条的快照连续调用 `view.mesh_members` 若干次，把耗时写进日志；先只记录不设阈值，
  待有了 CI 上的实测再定阈值，不凭想象写数。

### 2.8 错误处理

| 情况 | 来源 | 处理 |
|---|---|---|
| 命令被共享层拒绝（`{"error": …}`，如未知命令、未知排序列） | Rust | `ClientViewError.refused(command, message)`。这是程序错误，不是用户错误：调试构建 `assertionFailure`，发布构建保留上一次有效的派生数据，并经 `AppLogStore` 记一行（只含命令名和原因，不含参数） |
| 返回空指针、非 UTF-8、信封不合法、`abi_version` 不符 | 传输 | `ClientViewError.transport`，处理同上 |
| Rust 内部 panic | Rust | `catch_unwind` 转成 `{"error": "internal error"}`，不跨 C 边界展开 |
| 参数不是合法 JSON、`command` 为空 | 调用方 | 同「被拒绝」 |

不做的事：不在失败时回退到手写移植（那样等于继续维护两份），不伪造答复，不把英文原因直接显示给用户。
需要用户可见提示时（例如组网页「无法显示」），文案走字符串目录（`crates/client-strings`），那是一处界面改动，随 T9b-2 的 PR 单独说明。

## 3. 测试

1. Rust（`rust-linux`，Linux 上跑）：`client-view-ffi` 的测试把 `cases.json` 全部样例逐条经 `anixops_view_invoke`（不是 Rust 的 `invoke`）走一遍，
   验证 C 路径与 Rust 路径答复一致；另测空指针、非 UTF-8、空参数、`anixops_view_free(NULL)`、命令被拒绝、panic 变成错误信封
   （测试用的 panic 命令只在 `cfg(test)` 下存在）、信封与 `apps/android-native/rust` 的 `answer`/`read_answer` 同形。
2. Swift（`swift` 作业，`macos-26`）：作业新增步骤——装 Rust、构建 macOS 切片、生成 `Generated/AnixOpsView.xcframework`，再 `swift test`。
   新测试 `ClientViewFixtureTests` 读 `crates/client-view/fixtures/cases.json`（沿用 `#filePath` 回溯仓库根的做法），
   对**所有** `view.*` 样例（不止组网）调 `ClientView.invoke`，用现有的「两侧都过 `JSONSerialization` 再比较」归一化（`MeshViewTests.normalised`）
   比较答复，含 `refused` 样例；另断言「应用实际调用的命令都有样例」（调用清单是 Swift 里的一个常量，加命令必须加样例）。
3. 删除手写移植时的测试规则：`MeshViewTests` 里只依赖移植实现的断言随 `MeshView.swift` 一起删，不算删测试；其中**不在 `cases.json` 里**的断言
   （例如 `duplicateNetworks` 一组）先逐条核对 Rust 单元测试是否已有同样断言，没有的先补进 `cases.json` 或 Rust 测试，再删 Swift 版。
   T9b-2 的 PR 描述列出这份对照表。
4. 回归：Apple 的 UI 测试与截图比对（合并后层）不变，组网页截图应与基线一致，证明显示没变；PR 写 `界面变化：无`。
5. 夹具改动已会触发 Apple 作业（`classify-changes.test.sh` 对 `crates/client-view/fixtures/cases.json` 的映射含 `apple`）；
   新 crate 的路径要登记到同一张映射里，`classify-changes.test.sh` 同步加用例。

## 4. 迁移步骤（T9b）

每步一个 PR，互相叠放，每个 PR 控制在 800 行以内（纯删除除外）。

0. **共享层补齐（可与 1 并行）**：Apple 手写而共享层没有的规则先写进 `client-view`，先改规格再改代码。
   - `view.mesh_direct`：`members[].direct` 与 `self.nat.type` 的状态、原因、NAT 分类（规格是 `docs/mesh-ui.md`「直连与中转」），带样例。
     Windows、Android、Linux 的各自手写副本留给各自平台的迁移，不在本步改。
   - `mark_saved`：现在在 `client-core`（读目录）。Apple 的保存名单来自 Swift，需要一个纯函数形态 `view.mesh_mark_saved`（`status`、`savedNames`），
     `client-core` 的版本改为调用它。
   - `strip_v04`：Swift 的 `MeshSupport.showsV04` 在所有构建里为真，`stripV04` 是死路径；T9b-2 核对后直接删，不移植。
1. **接入骨架（T9b-1）**：`crates/client-view-ffi`、头文件、`build-client-view-xcframework.sh`、`apple-ios-runtime` 里的目标腿、
   `NetworkCoreView` 目标与 `ClientViewFixtureTests`、`check-extension-isolation.sh` 与产物检查、`verify-ios-package-manifest.sh` 与合同文档、
   `docs/MAINTAINERS.md` 行。先做 §2.3 的链接试验并把结果写回本页。此 PR 还没有界面使用它，体积差值在这里实测。
2. **组网页切换（T9b-2）**：`MeshModel`、`MeshViews`、`MacMesh*` 改调 `ClientView`，派生数据存进模型；删除 `MeshView.swift` 与 `MeshViewTests`；
   `.github/code-limits.toml` 里 `MeshViews.swift` 的 `baseline` 只许缩小，随行数下降同步改小。
3. **直连页切换并清理（T9b-3）**：`MeshDirectRows` 改用 `view.mesh_direct`，删除 `MeshDirect.swift` 与 `MeshDirectTests`（保留 UI 用的 `Word`/`Reason`/`Nat`
   文案映射，枚举改由答复的 id 决定）；更新 `docs/architecture/mesh-client.md` 末句（「Apple 端用 Swift 实现同样的规则」）、
   `docs/architecture.md` §5 表中 Apple 一行、`docs/compat-register.md` 里指向 `MeshView.swift`（`names` 缺失）的条目。
4. 之后（不在 T9b）：其他页面按同一方式迁移，Apple 自己的状态以 JSON 传给对应的 `view.*`。

这个顺序里没有一步把手写移植和共享层长期并存：T9b-2 切换与删除在同一个 PR，T9b-3 同理。

## 5. 风险

| 风险 | 影响 | 应对 |
|---|---|---|
| 两个 Rust 库在应用里同时存在 | 重复符号或运行时冲突 | 默认动态框架隔离；T9b-1 先试验，并保留静态备选 |
| 动态框架的签名、嵌入与公证（macOS 的库验证、iOS 的嵌入签名） | 打包失败，只在发布路径暴露 | `apple-release-compile` 的 Release 编译覆盖嵌入与签名步骤；发布前走 `docs/manual-intervention.md` 的真机核对，T9b-1 在该文件加一项 |
| App Store 隐私清单：框架里的 Rust 标准库引用了文件时间戳等「必须说明理由」的 API 符号 | 上传时被拒或警告 | 给 `AnixOpsView.framework` 单独附 `PrivacyInfo.xcprivacy`，只声明实际引用的类别，与应用已有清单一致；先查应用与引擎库现有声明（`ios-privacy-manifest-source-contract.md`） |
| `swift` 作业要装 Rust、新增编译 | 作业变慢 | 只编译 `client-view-ffi` 一个宿主切片，依赖少；用与 `apple-ios-runtime` 同形的缓存；不放宽 45 分钟超时 |
| 体积增加超出估算 | 应用变大 | §2.6 实测后决定；超过 3 MB 回到静态方案 |
| 共享层里缺的规则（直连、已保存标记）被遗漏 | 迁移后页面行为变化 | 步骤 0 先补；T9b-2 的对照表与不变的截图基线把关 |
| 扩展误引用新库 | 扩展内存增加 | §2.5 的三道 CI 检查，失败即阻塞，不设例外 |
| Swift 侧每次调用两次 JSON 转换，成员很多时卡主线程 | 页面卡顿 | §2.7：后台计算、结果缓存、「最新获胜」；负载测试先记录后定阈值 |
| `client-view` 的答复被改动，Apple 与其他平台同时受影响 | 行为变化 | 本来就是共享层的目的；改判断须同步 `cases.json`，四个平台的测试读同一份 |

## 6. 文档与模块登记

- `docs/MAINTAINERS.md`：本设计引入新模块 `crates/client-view-ffi/**`，在 T9b-1 的 PR 里新增一行（用途：Apple 应用对 `client-view` 的 C ABI；
  对外接口：三个 C 函数与信封；允许依赖：`client-view`；CI 作业：`rust-linux`、`rust-deps`、`apple-ios-runtime`、`swift`、`ios-xcode-build`、
  `apple-release-compile`；评审重点：ABI 稳定、panic 不越界、不依赖 `client-core`）。同时修改 `apps/ios/**` 一行的「允许依赖」（原为「不依赖 `crates/*`」）。
  本 PR 只是设计，没有新增模块，所以此处不改表，只在本节写明。
- `.github/scripts/check-module-deps.py` 的方向规则：`apps/ios` 引用 `crates/client-view-ffi` 属于「共享层」方向，
  需要在其配置里登记，在 T9b-1 一并处理。
- 规格先行：`view.mesh_direct` 等新增命令先改 `docs/architecture/mesh-client.md` 的命令表与 `docs/mesh-ui.md`，再改代码。

## 7. 裁定（2026-12-13，方案审计）

1. 默认动态框架；最终采用动态框架还是静态库，以 T9b-1 的链接试验结果决定，结果写回 §2.3。
2. `view.mesh_direct` 作为共享层补齐（步骤 0）。Windows、Android 的手写副本在 T7、T8 中迁移并删除，Linux 的副本随 Linux 组网页下一次改动迁移；不得长期保留第二份判断。
3. 体积门槛 3 MB：实测应用增长超过 3 MB 即回到静态方案再评估，不接受超出。
4. 已有的 `NetworkCoreMeshC`（§1.2）在 T9b-1 并入新库：`anixops_mesh_connection` 只由 `client-view-ffi` 导出，Swift 经 `ClientView.meshConnection` 调用，
   删去 `NetworkCoreMesh.xcframework` 与构建脚本里单独的 `rustc` 步骤（避免静态库与动态框架导出同名符号），App 里只保留一份 `client-view`。并入前后由同一组样例核对结果一致。
