# 架构总览：客户端、内核、MITM 与 ANX

核对基准：anixops-net `6a860a6`、networkcore_anixops `cb7f768`、mitm_anixops `d6edc0c`（2026-11-23）。

AnixOps Net 由四部分组成，各在一个仓库里：

| 部分 | 仓库 | 公开 | 是什么 |
|---|---|---|---|
| 客户端 | `AnixOps/anixops-net`（本仓库） | 是，Apache-2.0 | 各平台原生界面，加上共用的 Rust 客户端服务层（`crates/`） |
| 内核 | [`AnixOps/networkcore_anixops`](https://github.com/AnixOps/networkcore_anixops) | 是，Apache-2.0 | 嵌入式引擎（协议栈、路由、DNS、抓包、HTTPS 解密、脚本）、订阅导入、平台适配、CLI 和服务端节点内核 |
| MITM 策略库 | [`AnixOps/mitm_anixops`](https://github.com/AnixOps/mitm_anixops) | 是 | 独立的 C ABI 库：哪些主机解密、URL / 请求头 / 响应体改写规则。内核以 git 子模块引入 |
| ANX | `AnixOps/anx` | 否，闭源 | 自研私有协议：客户端出站和服务端节点进程。公开代码不依赖它 |

依赖方向只有一条：**客户端 → 内核 → MITM 策略库**；ANX 从外面挂进内核，公开仓库都不引用它。

## 1. 仓库与构建依赖

```mermaid
flowchart LR
    subgraph NET["anixops-net（公开）"]
        UI["各平台界面<br/>SwiftUI · Compose · WinUI 3 · GTK 4"]
        CC["客户端服务层 crates/<br/>client-core · client-service · client-ipc<br/>desktop-mitm · desktop-dns · anx-license …"]
    end

    subgraph CORE["networkcore_anixops（公开）"]
        EE["engine-embedded<br/>嵌入式引擎 + C ABI"]
        NI["node-import<br/>订阅与分享链接导入"]
        MP["mitm-policy + mitm-anixops-sys<br/>MITM 策略的 Rust 封装"]
        SR["script-runtime<br/>JS 脚本运行时"]
        OUT["公开协议出站 crates"]
        PW["platform-windows<br/>TUN 与系统适配"]
        NR["node-runtime + anixcore<br/>服务端节点内核"]
    end

    subgraph MITM["mitm_anixops（公开，C 库）"]
        MC["策略核心<br/>主机匹配 · URL / 头 / 体改写"]
    end

    subgraph ANX["anx（闭源）"]
        AE["ANX 版运行时库<br/>公开引擎 + ANX 出站"]
        AN["anx-node<br/>ANX 服务端节点"]
    end

    CC -- "Cargo git 依赖，固定 rev" --> EE
    CC --> NI
    CC --> PW
    UI -- "iOS / macOS：C ABI（XCFramework）" --> EE
    EE --> OUT
    EE --> MP
    EE --> SR
    MP -- "git 子模块 third_party/mitm_anixops" --> MC
    AE -- "register_extra_outbound" --> EE
    AN --> NR
    AE -.->|"发布时 checkout 本仓库，只替换运行时库"| NET
```

- 客户端在根 `Cargo.toml` 的 `[workspace.dependencies]` 里用同一个 `rev` 固定内核（`config-core`、`control-domain`、
  `engine-embedded`、`inbound-mixed`、`node-import`、`platform-windows`）。内核改动先在内核仓库合并，再在这里升级 `rev`。
- 内核的 `engine-embedded` 按 feature 选入各协议出站、`mitm-policy` 和 `script-runtime`；`mitm-policy` 经
  `mitm-anixops-sys` 链接 MITM 策略库。策略库默认构建不带第三方依赖，TLS、证书和系统信任由内核一侧提供。
- 本仓库不依赖 anx（见 [AGENT.md](../AGENT.md)）。ANX 的唯一挂入点是内核的公开接口
  `engine_embedded::protocols::register_extra_outbound`：闭源仓库里的 ANX 版运行时库在加载时登记 ANX 出站，
  其余 C ABI 与公开版完全相同。
- CI 里 Apple 端的运行时库按目标并行编译：“iOS runtime (<target>)” 五个任务各编译一个目标并上传 `libengine_embedded.a`，
  “iOS and macOS Xcode build” 与 “iOS and macOS Release compile” 下载后用 `NETWORKCORE_RUNTIME_PREBUILT_DIR` 打包运行时 XCFramework，
  不再各自串行编译五个目标（Rust 缓存未命中时每个任务原需约 26 分钟，见 run 47646194170）。
  同一脚本随后调用 `build-client-view-xcframework.sh package <切片>` 生成仅供 iOS 和 macOS App 链接的 `AnixOpsView.xcframework`（`NETWORKCORE_RUNTIME_PREBUILT_DIR` 里有各目标的 `libanixops_view_ffi.dylib` 就直接打包，没有就从源码构建）；因此任何调用该脚本打包运行时的流程（含下游发布流程）都会得到全部框架，不需要另外的生成步骤。`anixops_mesh_connection` 只由该框架导出。

## 2. 各平台运行时

界面只管显示和交互，状态、订阅、规则和引擎都在一份 Rust 核心里（`crates/client-core`）。各平台到引擎的路径如下：

```mermaid
flowchart TB
    subgraph APPLE["iOS / macOS"]
        SW["SwiftUI App<br/>apps/ios"]
        PT["Packet Tunnel / System Extension"]
        SW -- "NetworkExtension 配置与消息" --> PT
    end

    subgraph ANDROID["Android"]
        CP["Compose App<br/>apps/android-native"]
        JNI["JNI 桥<br/>apps/android-native/rust"]
        CP --> JNI
    end

    subgraph WIN["Windows"]
        WU["WinUI 3 窗口（C#）<br/>apps/windows-native"]
        WS["系统服务 AnixOpsNetCore<br/>apps/windows-service"]
        WU -- "命名管道 · client-ipc 帧" --> WS
    end

    subgraph LINUX["Linux"]
        GT["GTK 4 窗口<br/>apps/linux-native"]
        LD["系统守护进程<br/>apps/linux-daemon"]
        GT -- "Unix socket · client-ipc 帧" --> LD
    end

    CORE2["client-core<br/>状态 · 订阅 · 规则 · DNS · MITM 配置 · ANX 授权"]
    ENG["engine-embedded（内核）"]

    PT -- "C ABI：networkcore_ios_*" --> ENG
    JNI --> CORE2
    WS -- "client-service" --> CORE2
    LD -- "client-service" --> CORE2
    CORE2 --> ENG
```

- Apple 端没有走 `client-core`：Swift 自己保存状态和生成引擎配置，Packet Tunnel 直接调用引擎的 C ABI
  （`networkcore_ios_runtime_*`），订阅导入用 `node-import` 的 C ABI。
- 安卓、Windows、Linux 共用 `client-core`。Windows 与 Linux 的原生窗口不含引擎，只经 `client-ipc`（带长度前缀的 JSON 帧）
  跟后台服务通信，帧格式由 `crates/client-ipc/fixtures` 固定，C# 和 Rust 两端的测试都读这些样例。
- 原生桌面界面的计划和进度见 [desktop-native.md](architecture/desktop-native.md)，安卓见
  [android-native-compose.md](architecture/android-native-compose.md)；Apple 接入共享层 `client-view` 的设计见
  [apple-client-view.md](architecture/apple-client-view.md)。

## 3. HTTPS 解密（MITM）与脚本

```mermaid
flowchart LR
    CFG["客户端：本机根证书 + 用户导入的插件<br/>Apple：Swift · 其他平台：desktop-mitm"]
    subgraph ENGINE["engine-embedded"]
        CAP["连接与抓包"]
        TLS["TLS 终止与签发站点证书"]
        DEC["解压 gzip / deflate / br / zstd"]
    end
    POL["mitm-policy → mitm_anixops<br/>是否解密 · URL 改写 · 头改写 · 体改写"]
    JS["script-runtime<br/>请求 / 响应脚本"]
    INS["客户端检查器<br/>请求列表 · 预览 · 导出"]

    CFG -- "引擎配置的 mitm 段" --> ENGINE
    CAP --> TLS
    TLS -- "按主机询问" --> POL
    TLS --> DEC
    DEC -- "按规则改写" --> POL
    DEC -- "按规则运行脚本" --> JS
    CAP -- "抓到的请求与响应" --> INS
```

- 根证书由客户端在本机生成和保存，用户在系统里信任后才解密；不内置任何插件、脚本或分流规则（见
  [no-presets.md](no-presets.md)）。
- 引擎负责连接、TLS 和解压；改写规则的匹配和执行在 MITM 策略库里；脚本在 `script-runtime` 里运行。
  抓到的内容经引擎的抓包接口交给各平台的检查器显示（[body-preview.md](body-preview.md)、[debug-mode.md](debug-mode.md)）。

## 4. ANX 版的构建与授权

客户端分开源版和 ANX 版两种发行。两者界面代码完全相同，差别只在运行时库：

```mermaid
flowchart LR
    SRC["anixops-net 源码<br/>（同一个 commit）"]
    OPEN["开源版<br/>本仓库 Release"]
    PRIV["闭源仓库的发布 workflow<br/>checkout 本仓库 → 换运行时库"]
    ANXB["ANX 版<br/>由服务商面板分发；iOS 经 TestFlight"]
    PANEL["服务商面板"]
    LIC["anx-license<br/>每个面板一把设备密钥"]
    NODE["anx-node（服务端）"]

    SRC --> OPEN
    SRC --> PRIV --> ANXB
    PANEL -- "订阅响应：授权 CA → 设备授权" --> LIC
    LIC -- "授权文件" --> ANXB
    ANXB -- "ANX 连接（携带授权）" --> NODE
```

- 闭源仓库的发布 workflow 原样 checkout 本仓库，检查自己锁定的内核 commit 与本仓库固定的 `rev` 一致，再把运行时库
  换成带 ANX 出站的版本。公开仓库里没有 ANX 的任何代码。
- ANX 授权逻辑在公开的 `crates/anx-license`：只有在面板的订阅响应声明了授权 CA 之后，客户端才向该面板出示设备公钥，
  每个面板各用一把密钥。授权由节点验证，客户端只用它显示状态。
- 服务端的 `anx-node` 是独立进程，基于内核的服务端节点运行时；节点管理程序只能经 gRPC 管理接口、配置文件和命令行驱动它，
  不能链接它。

## 5. 共享层优先（自 1.4.x 起）

2026-12-09 用户决定：自客户端 1.4.x 起，新增的客户端逻辑（状态、校验、显示格式化，先从组网做起）只在 Rust 共享层写一次，即 `crates/client-core` 与 `crates/client-view`；各平台只写界面。

- Windows 的 Presentation 层和 Android 里手写复制的模型，随后续版本逐步迁到 `client-view` / `client-core`。
- Apple 从组网开始接入共享层，不改变 Packet Tunnel 的进程边界。
- 1.3.x 是长期稳定线，只接受零行为变化的清理。
- 自研组网协议随客户端 2.0.0 与内核 1.0.0 上线；1.4.x 承载共享层重构和协议准备，协议准备默认关闭。

现状（以代码为准）：

| 平台 | 与 `client-view` 的关系 |
|---|---|
| Linux | 主要页面（概览、代理、分组、连接、检查、扩展、应用链接、订阅、组网）直接调用 `client-view`。 |
| Windows | 部分接入：`Checkup`、`Extensions`、`AppLinks`、`Requests`、组网等 Presentation 类型对应 `view.*` 命令；其余模型仍是手写。 |
| Android | 部分接入：组网、抓包、代理的模型对应 `view.*` 命令；其余模型仍是手写。 |
| Apple | 部分接入。两端 App 通过 `NetworkCoreView` 的 `ClientView.meshConnection` 调用 `client-view` 的组网连接决策，符号由 `AnixOpsView.xcframework` 导出（不再单独编译静态库）。其余组网视图规则仍由 Swift 实现（`apps/ios/Sources/NetworkCoreBridge/MeshView.swift`）并使用 `crates/client-view/fixtures/cases.json` 核对。完整接入方案（C ABI、只进应用不进扩展）见 [apple-client-view.md](architecture/apple-client-view.md)。 |

链路时延与连接明细：引擎启动后，`client-core` 立即发送 `set_connection_details`（进程与路由判定；WireGuard 配置拒绝，忽略）。
页面用 `path_latency` 命令取链路时延。内核的探测最多阻塞约一秒，所以嵌入式引擎与本地代理放在 `RwLock` 里：读包、控制请求和探测
只取读锁，只有停止取写锁。客户端在持有后台锁时只取引擎句柄，放开后再探测；持读锁时不得再取读锁或写锁。停止会等进行中的探测结束，
返回时端口已经释放。引擎应答里的进程路径、进程号、来源、远端地址、地区和路由判定只给窗口，不给 AI 工具。
