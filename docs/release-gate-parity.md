# 功能对等闸门

状态：2026-12 起生效。范围：五个平台，Windows（WinUI 3）、Linux（GTK 4／libadwaita）、iOS 和 macOS（SwiftUI）、Android（Jetpack Compose）。
Windows 和 Linux 先行（上线时间早，规则见下文）；iOS、macOS、Android 的入口、检查器和发布规则在同一份清单里，规则与桌面一致，
差别只写在「三个移动／苹果平台」一节。（本文件名沿用，不改链接。）

## 为什么有这道闸门

1.2.0-rc.1 的原生桌面包丢掉了上一个正式版 1.0.4（Tauri）的大部分功能：规则、扩展、设置三页只显示占位文字，
活动页是原型，TUN 开关也不见了。功能补齐之前先把闸门立起来：**1.0.4 有的功能，之后每个 rc 和正式版的发布包里都必须有，
缺一项就不能发布，占位页面不能进入 rc 或正式包。**

## 清单

[`docs/parity/features.json`](parity/features.json) 是机器可读的唯一依据。清单包含 1.0.4 盘点的 91 项（H1…G5）、1.2.0 起要求的 D1–D4（命令行工具、MCP、网关模式、应用内更新）、1.3.1 的 M1（组网自定义路径排序）及 1.4.0 的 M2（组网编辑网络）、M3（自行添加网络的自动地址与内网域名）、M4（正在取得虚拟地址提示条）、M5（本地代理模式下组网保持运行），以及 1.5.0 的 A19（链路时延：网关、DNS、当前节点分段与各探测结果）、A20（连接的路由判定）和 M6（组网受管接入；iOS、macOS 尚未实现，记为 `fail`），共 103 项。

| 字段 | 含义 |
| --- | --- |
| `id`、`title`、`core_commands` | 功能编号、名称、必须到达的核心命令 |
| `windows`／`linux`／`ios`／`macos`／`android`.`since` | 该平台最早有此功能的正式版，1.0.4 的项都是 `1.0.4`；`since` 不大于被发布版本的入口都必须通过 |
| `entries[].locator` | 运行时检查中，Windows 使用 UIA `AutomationId`，Linux 使用 `crates/client-strings/catalogue.json` 中的英文无障碍名称对应的文案 id，iOS／macOS 使用 `accessibilityIdentifier`，Android 使用 `testTag` 或 `desc:<文字>` 匹配 contentDescription。静态检查使用包内的字面量。 |
| `entries[].kind`、`page`、`open`、`needs` | 控件类型、所在页面、到达该控件要先按的入口、需要先准备的数据（直连出口、节点、订阅、带策略组的订阅 `groups`、已连接 `connected`、TUN 模式下已连接 `tun`；iOS／macOS 另有 `disconnected`（以未连接的上次会话启动）、`exit_ip_card`（启动时把出口 IP 卡片排进首页布局）和 `mesh_page`（启动时打开组网页，演示数据里有可编辑的网络）和 `mesh_edit`（macOS 启动时直接打开演示网络的编辑窗口）） |
| `entries[].enabled` | `conditional` 表示该控件在没有数据时可以是禁用的，其余必须可用 |
| `entries[].ack` | 核心收到命令的断言：`watch`（按下后某个读数变成核心回报的状态）、`toggle`（开关翻转，重启窗口后状态仍在，再翻回），`none` 须写明原因 |
| `entries[].status` | 检查器上次在 main 上确认的结果：`pass`、`unverified`（盘点认为已实现，检查器尚未确认）、`fail` |
| `applicable: false` | 仅桌面。该平台在该功能对应的基线版本没有此入口，须写明原因。 |
| `exceptions[]` | iOS／macOS／Android：该平台因平台限制、产品决定或不适用而不提供的功能，须写 `id`、`category`、`reason`、`source`（本仓库文档，见 [平台例外](platform-parity.md#平台例外)），可用 `scope` 只豁免某个入口；入口与例外不能同名。Windows／Linux 只接受用户做出的产品决定：`category` 为 `product-decision`，并写 `user_decision`（`date` 与 `record`，即用户在哪里、何时决定）；这样的例外可以取代从未通过的入口，不能取代已通过的入口（清单守卫检查） |
| `platform_exceptions[]` | 不在 1.0.4 清单里的平台入口（小组件、菜单栏等）和「待用户决定」项（`decision: pending-user`），只登记和提示，不阻断 |
| `placeholders`、`known_placeholder_sites` | 占位页面的文案 id、句子、控件 id，以及现有源码里还在使用的位置 |

桌面（Windows、Linux）的清单里没有任何豁免字段，入口只能因为检查器确认它可用而离开闸门。iOS、macOS、Android 的例外必须有原因和文档出处，
清单检查核对出处文件存在、编号写在 [平台例外](platform-parity.md#平台例外) 里；一个平台已经有入口之后，不能再为它新增例外来逃避检查
（守卫拒绝），删入口同样被拒绝。

## 检查什么

对**打包后的应用**逐项检查，不是对构建目录：

1. **入口存在**：按 `locator` 找到控件，控件有名称。
2. **可用**：未禁用（`conditional` 除外），键盘可聚焦或支持 UIA／AT-SPI 的调用、取值、选择等模式；快捷键项核对 `AcceleratorKey`
   或无障碍描述；URL 协议项核对注册表或 `.desktop` 文件。
3. **核心收到命令**：开关和连接按钮按 `ack` 断言，状态来自核心，不是界面自己改的。
4. **没有占位**：窗口里任何控件的名称或 id 是占位文案，该页所有入口都失败；包内文件（UTF-8 与 UTF-16）出现占位 id 或句子即失败。
5. 检查器无法驱动的入口用 `verify: static` 核对 `locator` 字面量是否在包里，见下文「检查不到的」。

检查器：

- Windows：`apps/windows-native/tests/AnixOps.Net.App.UiTests/ParityGateTests.cs`，通过 UI Automation 驱动，复用 `AppSession`、
  `SecondWindow`、`SubscriptionServer` 和 `ServiceProcess`。设置 `ANIXOPS_NET_PARITY_REPORT` 才运行；`ANIXOPS_NET_INSTALLED=1` 时
  对已安装的 MSI 和它注册的服务，否则对构建出的应用和自带的服务。
- Linux：`.github/scripts/parity-gate-linux.py`，借用 `linux-native-a11y.py` 的 AT-SPI 工具函数，启动真实的 `anixops-netd` 和窗口。
- iOS／macOS：XCUITest `ParityGateTests`（`apps/ios/UITests/NetworkCoreApp`、`NetworkCoreMac`，共用 `UITests/Shared/ParityGate.swift`），
  对演示数据（`-AnixOpsDemo YES`）逐项找到 `accessibilityIdentifier`，核对存在、启用、可点、有名称；`ack` 为 `toggle` 时按下后状态翻转并翻回，
  为 `watch` 时按下后目标元素读出预期状态。报告作为测试附件 `parity-report.json` 导出（`parity_gate.py collect`）。URL 协议项由
  `parity_gate.py scan` 读 `Info.plist` 的 `CFBundleURLTypes`，只在运行时才出现的项（`verify: static`）只核对字面量在 App 里。
  计划通过环境变量 `TEST_RUNNER_ANIXOPS_PARITY_PLAN` 交给测试（`parity_gate.py plan` 生成），测试不读写文件。
- Android：设备测试 `apps/android-native/app/src/androidTest/.../ParityGateTest.kt`，在现有的模拟器冒烟任务里单独跑一次；按 `testTag` 找控件，
  核对启用、可操作、有名称，`ack` 同上，`anixops://` 由包管理器解析。计划打进测试包的 assets（CI 生成，不入库），报告以 base64 分块打印到 logcat
  （标签 `AnixOpsParity`），由 `parity_gate.py collect` 取回。模拟器上是真实的内核；运行器按 `needs` 预置数据（直连出口、节点、订阅、策略组、已连接，用设备本机 127.0.0.1 上的固定数据，与桌面运行器相同；节点详情对话框从节点行的菜单打开），不能预置的 `needs`（如 `tun`）是明确失败。
- 判定：`.github/scripts/parity_gate.py`。检查器只写报告（JSON），由它读报告并决定是否阻断，同时输出 Markdown 摘要。

## 什么时候阻断

| 场景 | 规则 |
| --- | --- |
| 发布（`release.yml`，tag、`release-tag.yml` 派发、手动触发；rc 与正式版相同） | 打包后的 MSI／ZIP／deb／tarball 经检查，**任何**必需入口缺失或包内有占位，对应打包任务失败；不上传、不证明、不发布 |
| 创建 tag 前（`release-tag.yml` 的验证步骤） | 清单里该平台必需入口的 `status` 不全是 `pass`，或文案目录里还有占位 id，验证失败，不创建 tag。只检查该 tag 实际发布的平台：五个平台（Windows、Linux、iOS、macOS、Android）按同一规则由 `release-platforms.py resolve` 的 `gated_platforms` 决定，策略扣留的平台不检查，全部被扣留则验证失败；有例外的功能不要求入口，没有例外的必须全部 `pass`。「待用户决定」项只作为警告打印 |
| 拉取请求（`ci.yml`） | 只阻断回退：main 的清单里为 `pass` 的入口不得不再通过；占位文案不得新增位置；清单不得删项、放宽或把 `pass` 改回别的值。Android 的检查在模拟器任务里随拉取请求运行；iOS、macOS 的检查是合并后的 Apple 任务（`apple-ios-parity`、`apple-mac-parity`，与其他 Apple UI 测试同一层：只在夜间运行（`ci.yml` 的 `workflow_dispatch`，`nightly=true`）和发布验证里运行，拉取请求、合并队列和普通 push 都不运行） |
| 拉取请求改动 `release.yml` 或清单，且带 `ci:release` 标签 | 额外对打包产物运行同一检查，按拉取请求规则只阻断回退（见下）；没有该标签的 PR 不打包、不跑这一检查，由合并后的运行补上 |
| main 的 push、每天的 `schedule`（`release.yml`） | 对打包产物运行同一检查，用拉取请求（回退）模式：对比推送前的提交（schedule 对比 head 的父提交），已通过的入口不得回退；尚未对等不算失败；不上传、不证明、不发布。失败自动开 `release-validation-failure` issue |

拉取请求里入口已经通过而清单仍写 `fail`，摘要会提示改成 `pass`，不阻断。这样新功能合并后，闸门随之收紧。

## 三个移动／苹果平台（iOS、macOS、Android）

- **规则与桌面相同**：入口存在、可用、核心收到命令；占位页面和 `pass` 只来自 CI 报告；拉取请求只阻断回退。另外，这三个平台的清单里写 `pass` 的入口，
  同一次报告里必须真的通过，否则阻断（不能抢在报告前手写 `pass`）。
- **状态**：`fail` 是尚未实现（正在并行的 PR 里补）；`unverified` 是盘点认为已有、检查器还没确认。检查器第一次跑出的结果会让大部分入口读到「找不到控件」，
  因为应用里还没有这些标识：给控件补 `accessibilityIdentifier`／`testTag`（用清单里的 `locator`）是实现各功能的 PR 的一部分，补完后由报告把 `status` 改成 `pass`。
- **导航**：入口的 `mode`（`proxy`／`debug`，默认 `proxy`）和 `route` 告诉检查器去哪个页面。iOS／macOS 的 `route` 是启动参数 `-AnixOpsSection`
  的值（macOS 可写 `页面:子页`，`settings` 表示用 ⌘, 打开设置窗口）；Android 的 `route` 是底部导航文案的字符串资源名（如 `nav_requests`）。
  `open` 与桌面相同，是到达控件前要先按的入口。
- **系统搜索框**：iOS／macOS 用系统的 `.searchable`（`proxies.search`、`connections.search`、`requests.filter`），SwiftUI 不能给它设 `accessibilityIdentifier`。这些入口在清单里写 `"search": "system"`（`parity_gate.py plan` 原样交给运行器），XCUITest 运行器按类型在该页找搜索框（`app.searchFields`，取第一个），不再按 `locator` 找；存在、可用、可点、有名称的检查与其他字段相同。Android 的搜索框是普通控件，仍按 `testTag`。`search` 只能写 `"system"`，只能出现在 iOS／macOS 的入口上，`parity_gate.py` 的静态校验会拒绝其他取值和其他平台。前提：一个页面只有一个系统搜索框（运行器取 `app.searchFields` 的第一个）；同一页再加第二个搜索框前，要先给运行器加按名称区分的办法，并在此更新。
- **没有标识的入口控件**：iOS／macOS 的 `open` 步骤按 `accessibilityIdentifier` 找，控件没有标识时 XCUITest 退回按无障碍名称匹配，可以写控件的可见名称（如 `高级`）；`select:<标识>=<文字>` 选中标识对应列表里包含该文字的行；一旦应用里补上标识，应改成标识。Android 的 `open` 只认 `testTag` 和 `desc:`。
- **例外**：见 [平台例外](platform-parity.md#平台例外)。要把一个入口改成例外，必须在评审里说明原因并写文档出处，守卫不允许在平台已有入口之后新增例外。
- **已知限制**：iOS／macOS 检查运行在演示数据上，`ack` 验证的是界面状态的变化，不是真实核心的回执；Android 在真实核心上跑，运行器按 `needs` 预置节点、订阅和策略组。
  这两点收紧之前，`needs` 里要数据的入口可能因为缺数据而失败，报告会写明。

## 哪些平台要过闸门

五个平台都可以被某个 tag 扣留（2026-12-08 起），但没有被扣留的平台每个 tag 都要完整过闸门，包括 iOS、macOS、Android：发布它们的 tag（例如 1.3.0）照常逐项检查。哪些平台随某个 tag 发布，只由 `.github/release-platforms.json`（扣留策略，校验脚本 `.github/scripts/release-platforms.py`，见 `docs/manual-intervention.md`）决定，闸门不另设开关：

- 策略为该 tag 扣留的平台（`withhold`）不构建、不上传、不出现在发布说明的下载行里，因此也不要求它过闸门。扣留 `android` 时 `release.yml` 跳过 Android 的打包与签名并且不附带 APK，也不做 versionCode 检查（`version.py android-code`）；扣留 `ios`、`macos` 时 `release.yml` 无事可跳（Apple 构建在私有仓库 anx），由 anx 的构建工作流拒绝这类 tag。候选提交扣留的平台不得少于受保护 main 的策略。
- 策略没有扣留的桌面平台一定会构建，必须通过闸门：`release.yml` 的包级检查（打包产物与安装后的窗口）不通过则打包任务失败，不会被证明或发布；`release-tag.yml` 的打 tag 前清单检查读取同一份策略（`release-platforms.py resolve`，合入受保护的 main 策略），对未扣留的平台逐项检查清单与占位文案，不通过则不打 tag。
- 没有任何输入、环境变量或标签可以跳过闸门；绕开它的唯一办法是在策略里扣留该平台，而这要改动受审的 `release-platforms.json`，扣留的平台不会发布。推送 tag 触发的发布与手动触发读取同一份策略。
- 闸门模式按事件决定（`release.yml` 的 `ENFORCE`，即 `release-policy` 的 `validation` 输出不是 `true`）：tag 推送、`release-tag.yml` 派发和手动触发用发布模式，必需入口缺一项就失败；`pull_request`、main 的 push 和 `schedule` 只是验证打包本身，不上传到 Release、不证明、不发布，所以用拉取请求（回退）模式（main 上因此不会因为尚未对等的状态永久变红，而回退照样失败）。这不是绕过：发布路径从不运行在这些事件上，当前尚未对等的桌面状态在发布模式下必然失败，这是正确的。`ci:release` 标签只让 PR 多跑打包和闸门，不能跳过任何检查。

**用户决定（2026-12-08，决定卡 cmsg_01SYEwEh8DZtPhYUGNWtEqqm6sHTAeHLG9RGiV2qzsJA74，选项「桌面单独发 1.2.1」）**：客户端 1.2.1 只发布 Windows 与 Linux，扣留 iOS、macOS、Android（移动端停留在 1.2.0）；发布 tag 的对等闸门只检查该 tag 实际发布的平台，移动平台在任何发布它们的 tag 上仍完整检查。对应策略条目是 `release-platforms.json` 的 `v1.2.1`。

## 拉取请求的基线

回退以「基线」为准：基线是目标分支（PR 的 base）上已提交的 `docs/parity/features.json` 的状态。目标分支还没有清单时（例如叠在尚未合入的 #500 之上），基线就是本 PR 的清单本身：清单里写 `pass` 的入口，检查器必须真的验证通过；删掉入口、改坏控件或把名字改了，该入口检查不到，闸门阻断。清单里写 `pass` 却检查不到，不能靠改状态通过，只能修实现或修定位（locator）。

`tun` 是网关开关这类依赖「已连接且处于 TUN 模式、有权限改转发设置」的入口用的步骤（`settings.gateway`、`Settings.Gateway`）：Linux 检查器用 `sudo` 以 root 启动该组的守护进程（与 systemd 单元一样；窗口仍是运行器用户，做法同 CI 的「The TUN switch while connected, against the daemon as root」一步），开直连出口、连接、打开 TUN 模式，并等守护进程的 `gateway_status` 报 `available`；Windows 检查器对运行器上提权的服务做同样的事（Wintun 适配器由服务创建，与 `OverviewTests` 的 TUN 开关测试一致）。等不到 `available` 时该组失败并写明原因，不跳过；组结束后断开连接、关掉 TUN 模式（Linux 还删除 `anxtun*`/`anxblock*` 设备），不影响后面的组。

定位依赖数据的入口要在 `needs` 里声明：例如策略组按钮只在使用中的订阅带策略组时才出现，`proxies.groups` 写了 `needs: ["groups"]`，检查器先导入带策略组的订阅再找按钮。

`status` 的 `pass` 只能依据 CI 的检查报告设置：先让检查器在 CI 里真的找到并验证该入口（报告里该入口为 `pass`），再把清单改成 `pass`；不得凭盘点、凭实现里「应该有」或凭另一个脚本（例如 `linux-native-a11y.py`）验证过就写 `pass`。写 `pass` 之前还要确认检查器按清单里的 `page`、`open`、`needs` 真能走到这个入口，走不到就补步骤，补不了就保持 `unverified`。

节点详情对话框里的控件（复制链接、名称、服务器、端口、保存、删除节点）在 `needs` 里写 `["nodes", "node_dialog"]`：Linux 检查器导入节点后，用节点「Test」那一行的详情按钮（与 `linux-native-a11y.py` 同一做法）打开对话框，等名称框读出「Test」，之后只在该对话框内查找这些控件。Linux 检查器自上而下找同时含名称框（文本读出「Test」）和保存按钮的最小节点，不再用 `get_parent()` 向上爬，失败时把无障碍树打到日志。Windows 检查器的 `needs` 另支持 `no_core`（应用连一个无人监听的管道，用于只在没有服务时才显示的 `Overview.Detail`）；`Overview.DownloadTotal` / `Overview.UploadTotal` 要 `connected` 才出现。Windows 的节点对话框（`NodeDialog.xaml`，自动化 id `Node.*`）尚无对应步骤，相关入口保持 `unverified`。Windows 检查器同样支持 `groups`（导入带策略组的订阅），`Proxies.Groups` 的 `needs` 写 `["groups"]`；`status` 仍待 CI 报告确认后再改。

控制台编码：`parity_gate.py` 在入口处把标准输出和标准错误重设为 UTF-8，避免 Windows 运行器的 cp1252 控制台在打印中文占位文案时崩溃；报告与摘要一律以 UTF-8 写入。

## 当前结果

闸门的预期结果是失败：Windows 和 Linux 都有大量入口缺失，规则、扩展、设置三页仍是占位页，活动页是演示数据原型；iOS、macOS、Android 的入口刚刚登记，
全部是 `unverified` 或 `fail`，在应用里补上标识和报告确认之前，发布这三个平台的 tag 会在创建 tag 前被拒绝。
桌面版 1.2.0 按维护者决定推迟到对等之后；补功能的每个 PR 把对应入口的 `status` 改成 `pass`，闸门随之收紧。

## 检查不到的

以下无法由 CI 自动断言，清单里仍把入口列为必需，缺失会阻断发布：

- 运行时才出现的内容（P16 旧订阅提示、R5 导入警告、A1 最近错误、A4 单条关闭按钮）：只核对字面量在包里，不能证明它在对应条件下显示。
- 首次启动页和确认页（G1、G2、G3）：需要全新状态才出现，检查器只核对字面量。
- M1（自定义路径排序）需要组网路径数据。包检查核对 Linux 三个排序按钮的控件名和 macOS 三个排序列的单元格标识前缀。
  Linux 界面断言会点击「路径」并核对升降序，macOS 的清单检查会核对三个原生排序列及排序状态的绑定与应用。
  两个平台的六个新入口须在对等闸门的 CI 报告确认后更新为 `pass`，打标前的发布检查要求该状态。
- 多数命令按钮（保存、删除、导出、重放等）：只检查入口存在、可用、可达，没有逐个断言核心收到命令；只有 `ack` 不是 `none` 的入口断言。
- H13（HTTPS 解密开关）：开启前要先确认条款，不能无人值守开启，`ack` 为 `none`。
- 1.0.4 在核心里没有处理函数的项（E7 局域网共享、E11 证书安装、S15 驱动安装）：清单照列，需要维护者决定是补实现还是改清单；
  改清单必须在评审中明确，守卫会拒绝删项和放宽，改规则需同时修改 `parity_gate.py`。

## 新增入口

补功能时往清单加项，或把已有项的 `status` 改成 `pass`；两者都是评审可见的清单改动。守卫拒绝删项、放宽 `required`、
降低 `since`、把 `pass` 改回别的值，也不允许占位文案出现在新的源码位置。入口的 `locator` 是实现与清单之间的约定，
改名要在同一个 PR 里同时改实现和清单（新增新名字的项，旧项由维护者在评审中决定去留）。
