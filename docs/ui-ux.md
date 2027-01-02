# 客户端界面规范

所有平台（Windows、Linux、macOS、iOS）的界面都遵守 AnixOps Design 的规范。颜色、字体、间距以
[AnixOps/anixops-design](https://github.com/AnixOps/anixops-design) 的 tokens 为准；按钮的层级和摆放以它的
[`guidelines/actions.md`](https://github.com/AnixOps/AnixOps-design/blob/main/guidelines/actions.md)（操作与层级，条文带编号，例如 A1、S3、D1）为准。本页只说明规范里的每一级在客户端里用哪个组件，以及提交界面改动前要自查什么。
规范本身只在 anixops-design 修改，这里不重复条文。
界面文字、文档、代码和测试数据的用词遵守 [`guidelines/terminology.md`](https://github.com/AnixOps/AnixOps-design/blob/main/guidelines/terminology.md)
（中性用语，T1–T8），CI 的 “Neutral terminology” 步骤检查。
界面文案的语体遵守 [`guidelines/voice-and-tone.md`](https://github.com/AnixOps/AnixOps-design/blob/main/guidelines/voice-and-tone.md)
的「Formal register」（W1–W7）：正式、简洁的书面用语，见下文「界面文案」，CI 的 “UI lint” 步骤（U7、U8、U25–U28）检查。

## 一句话原则

一个界面里一眼能看出：哪个是主操作，每个按钮会影响什么范围，哪些操作有破坏性。重要程度不同、作用范围不同的按钮不摆在同一组里。

## 强调级别对应的组件

| 级别 | 含义 | Windows / Linux | Apple 平台（SwiftUI） |
|---|---|---|---|
| E1 主操作 | 这个界面就是为它存在，每个界面最多一个 | WinUI `AccentButtonStyle`（macOS 风格的强调按钮）、GTK `suggested-action` | `.borderedProminent`，概览里是连接开关 |
| E2 次操作 | 主操作之外有用的选择 | 原生默认按钮 | `.bordered` |
| E3 轻操作 | 常用但次要：刷新、复制、打开、“全部 ›” | 原生链接或图标按钮 | `.link`、`.plain`、`.borderless` |
| E4 破坏性 | 删除数据、断开连接、移除系统组件 | 原生菜单项或对话框，删除前确认 | `Menu` 里的 `Button(role: .destructive)` 加确认 |

即时生效的设置用 WinUI ToggleSwitch、GTK Switch 或 SwiftUI Toggle。互斥模式用原生分段控件或单选项；macOS 的设置窗口例外，一选一用弹出按钮（`Picker` 的 `.menu` 样式，macos-structure X6）。

组网的「添加网络」和「编辑网络」均按表单提交。iOS 和 macOS 使用原生分段控件，Windows 使用原生单选组，Linux 使用同组单选行，Android 使用原生单选分段控件。添加时不预选，编辑时按原配置选中。自查时核对标题中的网络名、标准模式说明、无改动时的保存状态、错误后的输入保留及窄窗滚动范围。

macOS 上 SwiftUI 的 Toggle 默认是复选框，即时生效的开关一律用 .toggleStyle(.switch)；复选框只用于随按钮提交的表单选项或多选列表。

macOS 上设置类页面（带开关、键值行的页面）用分组表单样式（`Form` + `.formStyle(.grouped)`），分割线、行高和分区间距统一；不要把开关行和键值行混在 `List` 里。

macOS 的设置是独立窗口，不在主窗口侧栏里（AnixOps Design `guidelines/macos-structure.md` X6）：`Settings { MacSettingsView() }` 场景，`⌘,` 和应用菜单的“设置…”用系统默认行为打开，命令面板的“设置…”和其他入口一律用 `@Environment(\.openSettings)`，不再有“前往设置页”的状态。窗口顶部是图标加文字的标签栏，宽度固定 620 pt、高度跟内容走，每个标签一个 `.formStyle(.grouped)` 的 `Form`；多选一用弹出按钮（`Picker` 的 `.menu` 样式），不用分段控件；开关用原生 `Toggle` 的 `.switch` 样式，不加 tint。原来的二级页（通知、隐私、高级）现在是标签，不再推页面；需要二级编辑的（Wi‑Fi 规则）用 sheet。

| 标签 | 内容 |
|---|---|
| 通用（`gearshape`） | 使用方式、启动（登录时打开）、软件更新、关于（版本、用户协议、隐私政策） |
| 连接（`network`） | 自动重连；Wi‑Fi 规则（“编辑…”打开 sheet）；VPN 配置（更多菜单中的“移除 VPN 配置”需确认） |
| 外观（`paintbrush`） | 外观：跟随系统、浅色、深色 |
| 通知（`bell`） | 插件脚本、连接意外断开、订阅自动更新失败 |
| 隐私（`hand.raised`） | 崩溃报告、向订阅服务商报告连接质量；调试模式另有“流量统计”（sheet） |
| 高级（`slider.horizontal.3`） | 接管方式、网关模式、屏蔽 QUIC、命令行、外部工具访问、指标 |

## 桌面端的控件和字体

Windows 使用 WinUI 3，Linux 使用 GTK 4／libadwaita。以 macOS 客户端的布局、信息层级和品牌色为视觉参考，
各平台沿用原生选择器、菜单、对话框、焦点管理和系统字体。品牌色来自共用的 AnixOps Design tokens。

### Windows / Linux 的 macOS 风格（用户决定 2026-12-06）

此前「开关、复选框、单选、滑块、分段控件使用平台默认外观」（alignment.md G2）的规则，现在只适用于 Apple（iOS、macOS）和 Android。
Windows 和 Linux 采用 macOS 风格：控件仍是原生控件（同一个类，键盘、UI Automation、焦点框、高对比度语义不变），
只有外观由样式和模板、主题资源改成 macOS 的样子。设计 v2 已获批准（`desktop-native/mac-look/v2`，所有尺寸为 1x px）。

- 窗口标题按钮保留系统的（Windows 的最小化、最大化、关闭，保留 Snap Layouts），不画红黄绿圆点。字体用系统字体（Segoe UI Variable），不打包字体。
- 令牌只定义一处：`design_tokens.py` 的 `MAC_*` 表生成 `BrandTokens.xaml` 的 `Mac*` 资源（浅、深、`HighContrast` 三套画刷，尺寸，圆角，内边距）；强调色、文字色是品牌令牌。样式文件只引用资源，不写数值或颜色。
- Windows 的样式在 `apps/windows-native/src/AnixOps.Net.App/Theme/`：`MacStyle.xaml`（全局：胶囊开关 38 × 22、旋钮 18，开 = 强调色，没有「开 / 关」文字；推送按钮 24 高、6 圆角；强调按钮；28 × 28 无边框工具按钮；文本框 24 高；胶囊搜索框 28 高；弹出按钮；分段控件；分组表单 10 圆角；工具栏 52、标题 15 半粗体加 11 的副标题；状态栏 24；检查器 300）、`MacSidebar.xaml`（只合并进 NavigationView：圆角 8 的强调色选中胶囊、白字白图标、无选中条、小号灰色分组标题）、`MacTable.xaml`（只合并进表格的 ListView：行高 26、选中胶囊、无斑马纹、列标题 11）。系统的 `DefaultButtonStyle`、`AccentButtonStyle` 键和隐式样式指向这里的样式，没有迁移的页面自动得到新外观。
- 高对比度：Mac* 画刷换成系统颜色，侧栏和表格的字典没有高对比度条目，沿用系统的。需要「减少透明度」时 Mica 回退为纯色。
- **主窗口最小尺寸（Windows，`ui-ux#window-minimum`）**：900 × 560 有效像素（1x），与 macOS 主窗口的最小 900 × 560 相同；数值在 `AnixOps.Net.Presentation/WindowLimits.cs`，应用用 `WindowMinimum.cs` 子类化主窗口、回答 `WM_GETMINMAXINFO`（`ptMinTrackSize` = 数值 × 窗口当前 DPI / 96，随窗口换显示器重新取值；外框尺寸，与 `MoveAndResize` 的口径一致），不用 `OverlappedPresenter.PreferredMinimumWidth`，因为它的单位和多显示器 DPI 行为没有在测试里证实过。推导：侧栏在内容区宽度达到 900 时展开（`ExpandedModeThresholdWidth`，宽 220），窗口外框 900 的客户区略窄于此（减去不可见的缩放边框），所以最小尺寸下侧栏可能是 48 宽的图标栏，稍宽的窗口则是展开的侧栏；页面要在两种形态下都排得下，按较窄的展开形态算：页面左右各 32 的边距之后列表区约 600，正好是组网页 `BarNarrow`（筛选按钮由图标变文字）的边界。取 900 而不是更小，是为了不让窗口小到侧栏折成汉堡菜单。560 高：32 的标题栏、页面工具栏和几行内容，之后一律滚动（页面内容区的纵向 `ScrollViewer`）。设置窗口不可调大小（`IsResizable = false`，640 宽），不需要最小值。在最小宽度下页面不得裁掉控件（G13）：组网的详情在列表不足 480 宽时盖在列表上；规则页「我的规则」的检查器在页面窄于 860 时放到表格下面（`RulesPage.Layout.cs`），规则集表的状态列是比例列而不是固定 220；请求页表格的主机列与路径列是比例列（主机 56–112），固定列加间距之后不再把路径列的最小宽度顶出可视区；组网的分组标题的标题文字与成员的圆点同一 x（16 + 展开按钮的 28 宽固定位 + 6），有无展开按钮的行圆点和名称都在同一位置。
- 已知的取舍：ComboBox 只换尺寸、圆角、填充和边框，下拉按钮的 ⌃⌄ 块需要复制整个系统模板，不做；侧栏不画内嵌圆角面板（NavigationView 的内容区在同一控件里），只有项是内嵌胶囊；分组标题用 label-2（不用 #8E8E93，对比度不够 4.5:1）；表格里次要文字用行的前景色（选中行里是白色），不做半透明；窗口标题栏保持系统的 32 高，页面自带 52 高的工具栏。
- 门禁：ui_lint 的 U19–U23 阻断（上文）；U1、U2、U3、U11、U12 照旧读这三个文件；截图几何检查（G3、G4、G5、G6、G7、G8、G9、G11，Windows 与 Linux 另有 G12，Windows 另有 `ui_controls.py` 的 G13、G14）、`ui_contrast.py`、`windows:UiTests` 照旧。Windows 的 `ui-ux#mac-style-windows` 是部分自动、部分自查的项；Linux 的样式与门禁见 `linux-style#*`（UL1、UL2、L1–L3）。
- 已迁移：外壳（侧栏、连接开关、状态栏）、概览、代理。请求页、组网页、设置、对话框尚未迁移，它们通过全局样式自动得到按钮、开关和文本框的新外观；迁移时一并换成工具栏、表格和分组表单。

## 作用范围对应的位置

| 范围 | 影响什么 | 桌面端 | macOS |
|---|---|---|---|
| S1 应用 | 整个客户端：连接、导入、代理模式 | 侧栏底部的连接开关、概览的主卡 | 侧栏底部的连接开关、侧栏工具栏的导入、菜单栏 |
| S2 页面 | 这一页的全部内容：搜索、全部测速 | `PageTools`（标题旁） | 页面自己的 `.toolbar` |
| S3 分区 | 一张卡片或一个列表 | `Card` 的 `actions`、`Panel` 的 `action` | 卡片标题行右侧 |
| S4 行 | 一条记录 | 行尾 | 行尾 |

- 页面工具栏只放这一页的操作。导入、连接这类应用级操作在每一页都待在固定位置，不进页面工具栏。
- 一行最多显示一个带文字的操作和一个图标操作，其余收进“更多”菜单（`MoreMenu` / `Menu`）。
- 菜单里日常项在前，分隔线之后才是破坏性项，红色，放最后。

## 只显示当前适用的操作

按状态决定显示哪个按钮，不把安装、启动、停止并排摆出来。例如一个可安装的组件：未安装时只有“安装”，已停止时只有“启动”，运行中只有“停止”。
正在使用的订阅不再显示“使用”按钮，只显示“使用中”。

## 破坏性操作

- 不和主操作相邻，不做成一组里最显眼的那个。
- 执行前要确认，确认文字写出对象（“确认删除 Example”），确认按钮重复动词，不写“确定”。
- 改动系统的操作（驱动、服务、根证书、系统代理）在卡片说明里写清会改什么。

## 界面语言

- 所有客户端支持简体中文、繁体中文和英文，跟随系统语言。系统语言不是这三种时一律显示英文，不显示中文源文案：
  - 简体中文：`zh`、`zh-CN`、`zh-SG`、`zh-Hans-*`；繁体中文：`zh-TW`、`zh-HK`、`zh-MO`、`zh-Hant-*`（写明了书写体系时以它为准）。
  - iOS / macOS：文案源语言仍是简体中文（`Localizable.xcstrings` 的 `sourceLanguage`），但每个带界面文字的 bundle 的
    `CFBundleDevelopmentRegion` 是 `en`（`apps/ios/project.yml`），系统找不到匹配语言时回退到英文；Info.plist 里的权限说明
    以英文为准，中文在 `InfoPlist.xcstrings`。
  - Android：英文在默认的 `values/`，简体中文在 `values-zh/`，繁体中文在 `values-zh-rTW/`（`LanguageTest`）。
  - Windows 和 Linux 使用 `client-strings` 的 `preferred()` 与 `Strings.Preferred`。
  新平台或新的语言判断照此实现，并加一条“日语系统显示英文”的测试。
- 后端（Windows 桌面后端、`client-core`、内核）的结果和拒绝原因不直接显示英文原文：
  - 结果（`OperationResult`）的 `code`、`params`、`follow` 用于本地化，`message` 用作英文后备和日志。
  - 拒绝原因仍是一个字符串；带代码的写成 `<code>: <English>`（`crates/client-core/src/refusal.rs`，客户端自己的代码是
    `error.<name>`，内核的 `DomainError` 本来就是这个形式，例如 `subscription.core.clash_yaml_unsupported: …`）。认识的代码显示
    本端文案；不认识的只显示“什么失败了”（“连接失败”“操作没有完成”），英文原文放在“详情”里（桌面提示条的折叠详情，
    行内显示时放在括号里），日志和诊断报告保留英文。新增拒绝原因时给它代码，并在各端文案表里补三种语言（测试会检查）。
  - 状态数据中的拒绝原因也用本地化文案显示，详情和日志可以保留英文原文。
  - 规则导入时跳过的内容按内核代码显示类别（跳过了规则、策略组、成员、忽略的选项），内核的英文句子作为明细。
- 一词多义要分开写。“连接”“代理”在英文里各对应几个词：单独的“连接”只用作连接列表（Connections），单独的“代理”只用作页面名（Proxies）。
  动作“连接”、连接开关、模式名“代理”和规则策略“代理”各用独立的文案键，各端使用自己的本地化资源。
- 开关的无障碍名称写它控制的对象（“连接”），不随状态改成“断开”；开和关只由开关状态表达。

## 界面文案

所有平台、三种语言的界面文字（标签、按钮、标题、提示、脚注、空状态、Toast、错误、对话框、同意和权限说明）都用正式、简洁的书面语，
条文在 AnixOps Design 的 `voice-and-tone.md`（W1–W7），这里只列客户端最常遇到的改法：

| 不写 | 写成 |
|---|---|
| 「你」「您」、"you / your"（W1） | 写对象或动作：「只打开可信来源的插件」/ "Turn on only plugins from trusted sources" |
| 语气词和口语：吧、呢、啊、了、一下、别、还没有、稍后再说、别人（W2） | 「暂无」「尚未」「勿」「不」「稍后」「他人」「其他」 |
| 英文缩写和口头词：can't、isn't、it's、just、simply（W2） | "cannot"、"is not"，或换个说法；失败写 "Import failed: …" 而不是 "Couldn't import" |
| 感叹号（W3） | 句号，或不加标点 |
| 解释原因、原理和步骤；「因为」「这样」「以便」「为了」、"because"、"so that"（W4、W5） | 只写这个控件做什么、会改变什么；原理和步骤写进文档 |
| 一条文字三句以上（W6） | 最多两句，尽量一句；标签、按钮、标题、列名不加句号 |

- 必须保留的只有用户做决定需要的信息：数据会不会离开设备、会改动系统的什么（根证书、VPN、驱动、系统代理）、能不能撤销、需要什么权限。
- 错误保留原因和下一步，各一句。用户协议、隐私和权限说明同样改成书面语，但每一项事实、义务和列出的数据都不删。
- 三种语言说同一件事；繁体中文用台湾用语。不用竞品对比措辞，写「兼容常见规则语法」。
- 检查读的是各平台的文案表：`Localizable.xcstrings`、`InfoPlist.xcstrings`（Apple），`i18n-en.ts`、`i18n-zh-hant.ts` 及其中文键（桌面），
  `values*/strings.xml`（Android），`crates/client-strings/catalogue.json`（Windows、Linux 原生）。词表是 `.github/scripts/formal-copy.json`，
  与 AnixOps Design 的 `guidelines/formal-copy.json` 逐字节相同，改词表先改设计仓库再复制过来。
- 长度与分句（U25、U27，安卓、catalogue、Apple）：中文最多 80 字、英文最多 200 个字符，占位符不计；按 。！？.!?；; 切分最多 3 个分句。
  这两条拦的是无节制堆砌，不要求压缩正常句子：不用电报体，英文不用逗号拼接句。
- 改不短的文案逐键登记在 `.github/scripts/ui_lint_parts/copy_limits.py` 的 `EXCEPTIONS`，写明超哪一项和理由（确需保留的实现词，如系统设置里的面板名，登记 U26）；用于改写后不自然或会丢事实的文案
  （法律与同意文本、数据与权限披露、破坏性操作确认、语法说明）。键被删除或已不超限时检查失败，须删掉该条。阈值不因单条文案调高。
- 口语词表和术语表只查界面文案表，不查 README 与发布说明（其中第二人称是常规写法）；这两处的用语由 `neutral_terms.py` 检查。

## 提交前自查

界面改动的 PR 描述里逐条回答：

1. 每个界面（页面、对话框、卡片）里填充色按钮是否最多一个？
2. 同一组按钮是否只相差一级，并且只有一个最强？
3. 每个工具栏、标题行、行尾是否只放同一范围的操作？
4. 有没有哪一行显示了超过一个文字操作加一个图标操作？
5. 破坏性操作是否在菜单里或明显分开，红色，并且按名字确认？
6. 是否只显示了当前状态下适用的操作？
7. 页面标题、分区标题、行内容、提示这四级文字能否一眼分清？
8. 新加的操作是否能只用键盘完成，并且出现在菜单或命令面板里？（K1、K10）
9. 有没有给实时数据（新行、变化的数字）加动画？（M8）

## 实时数据（live-data.md L1–L25）

活动页和请求页按 [`guidelines/live-data.md`](https://github.com/AnixOps/AnixOps-design/blob/main/guidelines/live-data.md) 排版。内核没有的数据不造数、不写“未知”或“N/A”（L25）；做不到的条文列在表后。

链路时延与路由判定详情的控件标识：Windows 为 `Activity.PathLatency`（分段 `Activity.PathLatency.Hop.Device`、`.Gateway`、`.Dns`、`.Node`、`.Target`）、`Connections.Detail`、`Connections.RouteDecision`；Linux 为 widget 名 `activity.path_latency`（分段 `activity.path_latency.hop.*`）、`connections.detail_toggle`、`connections.decision`；Android 为 `activity.path_latency`（分段 `activity.path_latency.hop.*`）、`connections.detail`、`connections.route_decision`。分段名 `*` 为 `device`、`gateway`、`dns`、`node`、`target`；`device`（本机）不测量，只有名称。三个平台都只在页面显示且已连接时每 5 秒询问一次 `path_latency`，不显示或断开时停止。

| 条文 | 组件 | 位置 |
|---|---|---|
| L1 上下文行 | `ActivityContextLine`：网络、配置、出站模式、节点、出口地址 | `LiveViews.swift`，标识 `activity.context` |
| L2、L3 数值可点 | `RequestQuery` 作为筛选种子；点击站点、策略、路线、规则、状态都打开按它筛过的请求页 | `LiveActivity.swift`；macOS `MacAppState.requestSeed`，iOS `ConnectionsView(seed:)` |
| L4 颜色 | `BrandPalette.live*`：上传 chart-3、下载 chart-2、代理 chart-1、直连 success、拒绝 danger、慢和变化 warning、结束 label-3；只用令牌 | `LiveViews.swift` |
| L5 吞吐 | `ThroughputChart` / `ThroughputPanel`：上下镜像曲线，1 分钟、10 分钟、1 小时窗口；刷新间隔常量 `DashboardModel.throughputRefreshSeconds`（1 秒） | `DashboardModel.swift` |
| L6–L9 链路时延 | `LatencyPath` / `LatencyPathView`：网关和 DNS 两跳取内核 `path_latency`（DNS 显示最快的服务器，悬停列出全部服务器与失败原因），节点一跳用实测值；网关点开是带地址、延迟或失败原因和测量时间的浮层，DNS 点开 DNS 设置，节点点开代理页，目标一段无链接；失败的一跳写“无法测量”，节点到目标一段内核不提供，画虚线并写“无法测量” | 标识 `activity.latency.hop.*`；`DashboardModel.pathProbe` 每 5 秒一次 |
| L10、L11 活跃连接 | `ConnectionsSummary`、`RouteBreakdown`：代理、直连、拒绝三类；前三个来源在有进程信息时是应用，否则是站点；流量去向卡增加“按应用” | `activity.card.connections` |
| L12 流量带 | `TrafficRibbon`：今天 / 7 天，代理与直连分段（`TrafficStats.Hour.direct`） | `activity.card.traffic` |
| L2、L3 上次连接 | iOS 概览页断开时，流量卡和主要主机卡显示上一次连接的累计流量与主要站点，标注“上次连接”，只读；站点行仅在应用仍保留断开前的请求列表时可点并打开按该站点筛过的请求页，应用重启后列表已无数据，站点行改为纯文本行（版式相同，无按钮、无置灰、无箭头；数值只在有目标时链接） | `DashboardCards.swift`，标识 `activity.card.lastSession`、`activity.card.lastSessionHosts` |
| L13 规则命中 | `RuleHitSummary`：标明“自规则载入起累计” | `activity.card.ruleHits` |
| L14 事件 | `EventsLine`、`AllEventsView` | `activity.events` |
| L14 固定顺序 | macOS 活动页卡片不重排；iOS 保留“编辑概览” | `MacActivityDashboardPage.swift` |
| L16–L21 请求列表 | macOS 三栏：来源（有进程信息时“按应用 / 按站点”分段，另有“局域网设备”分组）、列表、检查器；iOS 列表与详情，来源仍按站点。macOS 的状态筛选（全部 / 活跃 / 已结束 / 失败）和搜索（`.searchable`，筛选标记是搜索标记）在窗口工具栏里，表格多选（⌘A）、右键菜单与工具栏“更多”一致，行高 28 pt；页脚只写选中数和合计（L20：已选 S 条 · 共 M 条 · 合计 ▲ … ▼ …，过滤隐藏行时写“共 M 条（全部 N 条）”）；时间线条 | `MacRequestsPage.swift`、`ConnectionsView.swift` |
| L22–L25 检查器 | `InspectorIdentity`（应用与 PID，或局域网设备）、`RouteDecisionSection`（命中前评估的规则以 ✕ 行列出，超出部分写“… 另有 N 条”；命中规则与位置；策略组链与选择原因）、`InspectorThroughput`、`InspectorAddresses`、复制为规则、断开 | `RequestInspector.swift` |

### macOS 主窗口：三栏原生（macos-structure X1–X5、X8–X10）

主窗口是 `NavigationSplitView`：侧栏、内容、可选的右侧检查器，外观照 Mail 和访达，侧栏只用单色 SF Symbols，没有彩色图块；表格是默认样式的系统 `Table`，工具栏按钮是系统按钮，检查器是 `Form` + `.formStyle(.grouped)` + `LabeledContent`，字体只用系统文字样式。侧栏列的是对象，不只是页面：

| 侧栏项 | 子项 | 内容区 |
|---|---|---|
| 概览 | | 概览：顶部一行键值列（状态与时长、节点弹出按钮、模式分段控件、吞吐；网络、DNS、出口 IP、连接数），下面上下两张表（策略组按行数定高，最近事件占剩余高度，列宽按表记忆），没有卡片和渐变（X7）；工具栏是测试延迟、更新订阅、查询出口 IP 和更多菜单（恢复默认列）；没有节点时整页是系统空状态（“暂无节点”、“导入节点”按钮），不显示键值列和表；状态列在已连接、无计时时写“安全隧道已建立”，断开时写首次连接被阻止的原因（`offHint`）或“打开开关连接，或按 ⇧⌘C”；底栏是订阅名、已用 / 总量进度条、到期日（过期时写“已过期”，不只靠颜色）、节点数、“更新于 …前”和链接样式的“更新订阅”（与工具栏、命令面板同名），概览不再另设订阅行 |
| 代理 | 每个订阅一行；策略组 | 订阅：节点表；策略组：策略组表（当前节点是纯文本，在检查器的候选列表里打勾切换） |
| 组网 | 概览、成员、子网、路径、本机 | 见 `mesh-ui.md` |
| 规则 | 我的规则、规则集、DNS、规则工具 | 我的规则：我的规则和订阅规则按匹配顺序排成一张表（类型、内容、策略、来源），规则文本在工具栏“编辑规则文本…”打开的 sheet 里编辑；规则集：规则集表（名称、来源、条目、更新于），检查器显示所选规则集的状态，工具栏“立即更新规则集”和“规则测试…”（sheet 内含规则命中），“更多”菜单里是 GeoIP 数据与设备名；DNS：分组表单，服务器、规则和 Hosts 各是一张带 +/− 的列表；规则工具：分组表单，已连接时先是规则测试，然后依次是规则命中统计、GeoIP 与 ASN 数据列表、设备名（与 iOS 页共用同一批分区；规则集页工具栏里的“规则测试…”和“GeoIP 数据与设备名…”sheet 保留，没有移走）；诊断菜单的“出站协议”在没有已知出站协议时整行隐藏，不写“未知协议”（L25） |
| 观察 | 活动、请求 | 见上 |
| 扩展 | 插件、映射、HTTPS 解密 | 插件：`Table`（名称、来源、主机、脚本、启用开关），右侧检查器显示内容、解密主机和各脚本的允许 / 撤销；映射：`Table`（匹配、类型、目标、启用开关），检查器里就地编辑后点“应用”，新建用 sheet；HTTPS 解密：撑满宽度的分组表单（总开关、根证书、解密域名、手机抓包），解密域名的列表在 sheet 里打开，主窗口不推页。工具栏是“导入插件…”或“添加映射…”、更多菜单（恢复默认列）、检查器开关；右键菜单和 `Delete` 键删除前按名称确认（D2、D7），删除后页面顶部给出“已删除“名称””和“撤销”（D8、D4）；各表的列宽、顺序、显示按表记忆（N17） |

调试模式的侧栏是“请求 · 改写 · 出口”，代理和规则的子项在“出口”下面展开（`docs/debug-mode.md`）。`⌘1` … `⌘9` 仍对应一级项；命令面板列出每个订阅和每个规则子页。

- 窗口标题是侧栏所选对象的名称，副标题是“N 个节点 · 更新于 …”；页面操作（测试延迟、更新订阅、更多菜单、检查器开关）和 `.searchable` 筛选在工具栏里，检查器开关是 `sidebar.trailing`，`⌥⌘I` 由菜单栏的“显示详情 / 隐藏详情”提供；测试延迟 `⇧⌘T`、更新订阅 `⌘R`、编辑规则文本… `⌘E` 在菜单栏有同名命令，页面通过 `MacPageCommands` 焦点值提供（X12）。
- 内容区不设最大宽度；只有空状态文字块可以封顶（≤ 520，行尾 `// empty-state`）。主窗口默认 1240 × 800，最小 900 × 560，内容区窄于 740 时检查器先收起。
- 表格行的右键菜单、`Delete` 键与工具栏、检查器一致；删除按 actions.md D2、D7 先确认并写出数量和名称。主窗口不推页：没有 `NavigationLink` 和 `navigationDestination`（U15），`.swipeActions` 只在 iOS（U16）。
- 底部状态栏 28 pt、`.footnote`：已选 N 项，订阅的已用 / 总量和到期日。
- 演示数据：截图 `extensions-plugin-light`（`-AnixOpsSubpage plugin`，演示插件，第一个被选中，检查器打开）、`extensions-mappings-light`、`extensions-decryption-light`；截图 `proxies-light`、`proxies-dark`（第一个订阅，选中一个节点，检查器打开）、`policy-groups-light`、`rules-mine-light`、`rules-sets-light`、`rules-dns-light`、`rules-tools-light` 由 `-AnixOpsSubpage groups|mine|sets|dns|tools` 打开，此时演示订阅带规则和策略组。

macOS 侧栏在代理模式下有“观察”分组（L1），里面是活动和请求；侧栏里没有设置。macOS 的概览页只留状态、节点、模式、网络、DNS、出口地址、策略组和事件，活动卡片只在活动页出现，避免重复。“恢复订阅顺序”只在订阅节点表上提供（更多菜单、菜单栏“显示”、命令面板），策略组表的顺序来自配置，不提供。调试模式的“请求”仍是抓包列表（`MacSection.activity`），连接列表页 `MacSection.requests` 只在代理模式。

### 无障碍标识

特定标识：`activity.context`、`activity.card.throughput|latency|connections|traffic|ruleHits`、`activity.latency.hop.gateway|dns|node|target`、`activity.events`、`requests.sourceColumn`、`requests.scope`、`requests.table`（macOS）/ `requests.list`（iOS）、`requests.row.stripe`、`requests.row.timeline`、`requests.footer`、`requests.inspector`（macOS）/ `requests.detail`（iOS）、`inspector.routeDecision`、`inspector.copyAsRule`、`inspector.disconnect`。通用前缀：分组 `section-`、行 `row-`、图标和状态点 `icon-`、徽标和标签 `badge-`；同一元素同时有特定和通用标识时，外层用特定标识，内层用通用标识。

### 第二阶段已实现，仍有的限制

L8、L15、L23 随内核 `connection_details` 与 `path_latency`（kernel `docs/architecture/connection-details.md`）实现；引擎启动后由隧道扩展发一次 `set_connection_details {"process": true, "route_trace": true}`，只影响之后新建的连接。

| 限制 | 原因 |
|---|---|
| 节点到目标一段 | 内核不提供，画虚线并写“无法测量” |
| macOS 和 iOS 隧道没有应用与 PID | 网络扩展看不到其他进程的套接字；来源列只有“按站点”，检查器不显示身份行 |
| 路由判定的判定轨迹 | 只对开关打开之后新建的连接有；之前的连接只显示命中规则和策略链 |
| 判定轨迹只保留最后 16 条未命中规则 | 更早的写“… 另有 N 条”，被域名索引略过的另写一行 |
| 远端地址与地区 | 经代理且本地未解析的域名没有远端地址；地区只来自已加载的规则集，不在线查询 |
| L13 固定时间窗口的规则命中 | 内核只给载入以来的累计；标签如实写“自规则载入起累计” |
| L12 更长的统计窗口 | 统计按小时保留 7 天；只有今天和 7 天 |

## 深色模式的层级（Apple 端）

anixops-design 的颜色规则 6 和 layout.md「Elevation」：深色页面是纯黑 `#000`，弹层（sheet、对话框）落在 `bg-elevated` `#1C1C1E` 上，层与层靠亮度区分，不靠更重的阴影。

- 每个 `.sheet` 的内容都要加 `.brandSheet()`（`BrandPalette.swift`）：深色下把 `brand.bg` 换成 `bg-elevated`（`#1C1C1E`），`brand.surface`（卡片、输入框）换成叠在它上面的 `fill-1`（`brand.raised`，合成后约 `#2B2B2E`）；浅色不变。不加的话弹层和纯黑窗口融成一片。系统自己的弹层（分享面板）和全屏覆盖（首次启动、扫码）不加。
- `.brandSheet()` 要写在 `.environment(\.brand, brand)` 之前（离视图更近），否则会被外层的页面配色盖回去。
- 禁用的品牌按钮变成中性：`brand.raised` 底、`brand.text3` 字（label-3 用于禁用文字），不是把强调色调淡。
- macOS 的表单 sheet 高度跟内容走，不要写死高度留下空白。
- 新的弹层在 `mac-screenshots.sh` 里加浅色、深色各一张截图（例如 `import-light`、`import-dark`）。

## 动效、键盘、信息密度

三份规范同样只在 anixops-design 修改，条文带编号：
[`motion.md`](https://github.com/AnixOps/AnixOps-design/blob/main/guidelines/motion.md)（M）、
[`keyboard.md`](https://github.com/AnixOps/AnixOps-design/blob/main/guidelines/keyboard.md)（K）、
[`density.md`](https://github.com/AnixOps/AnixOps-design/blob/main/guidelines/density.md)（N）。这里只写客户端的对应关系。

### 每一页的密度档位（N1）

| 档位 | 页面 |
|---|---|
| 宽松：读和做决定的页面 | 概览（iOS、Android、Windows、Linux）、仪表盘、设置、扩展（iOS、Android、Windows、Linux 的改写）、出口、导入、首次启动、订阅详情、组网的路径和本机、Android 的编辑网络表单、macOS 的规则工具（舒适档：它是分组 `Form` 工具表单，不是列表） |
| 紧凑：扫读和比较的页面 | macOS 的概览（键值列加两张表）和扩展（插件表、映射表）、代理（节点表）、规则（我的规则、规则集、DNS；规则工具除外）、活动（请求、连接、日志）、请求详情里的头和正文、组网的成员和子网 |

手机上紧凑档的行仍然不低于 44 pt，多出来的信息放在第二行（N5）。

组网（成员按地区分组、网关和宿主行可展开）的页面说明在 [`mesh-ui.md`](mesh-ui.md)，分组与展开遵守 `density.md` 第 4 节（N28–N34）。

macOS 的节点表是系统 `Table`（`MacSubscriptionPages.swift`），不再画卡片：列为名称（当前节点打勾，最小 120 pt）、类型、地址（最小 160 pt）、延迟（固定约 76 pt），名称不会被地址挤成“…”，悬停显示全名（N9、N12），延迟右对齐、等宽数字、单位写在表头（N10）；没测过留空，测不通显示“超时”“失败”这样的词而不是红色数字（N13、N14）；延迟旁的色点按 `LatencyGrade` 的阈值（120 ms、250 ms）着色。表头点击排序（`KeyPathComparator`），列宽、顺序、显示可调（`columnCustomization`，表头右键菜单，名称列不能隐藏），按表记在 `UserDefaults`（`mac.table.<name>.columns.v2`；改默认列宽时升版本号，旧的存档不再恢复），页面的“更多”菜单、菜单栏和表格空白处右键都有“恢复默认列”（N17），可多选，`⌘A` 全选；选中节点的属性和就地编辑在右侧检查器，检查器里只有“设为当前”一个操作，测试延迟、编辑、体检、复制分享链接和删除在行右键菜单和工具栏“更多”菜单，删除另可用 Delete 键（都先确认）。

Mac 的表格：窗口宽度变化时只有第一列伸缩，其余列保持宽度，仍可拖动调整（`macFirstColumnStretches()`，`NSTableView` 的 `.firstColumnOnlyAutoresizingStyle`；默认的均摊方式会让列宽取决于缩放历史）。

### 快捷键（K3、K9）

macOS 的快捷键只有一张表：`apps/ios/Sources/NetworkCoreBridge/AppShortcut.swift`。菜单从这张表绑定，
“键盘快捷键”窗口（⌘/）也从这张表画出来，所以两处不会不一致。新增快捷键先看 `keyboard.md` 第 3 节的保留表，
再加到这张表里；单元测试会拦住重复的和占用系统快捷键的。Windows 和 Linux 的原生客户端用同一批命令，
`⌘` 换成 `Ctrl`，不使用 `Ctrl+Alt`（K22）。

| 命令 | macOS | Windows、Linux |
|---|---|---|
| 命令面板 | `⌘K` | `Ctrl+K` |
| 键盘快捷键 | `⌘/` | `Ctrl+/` |
| 设置（macOS 打开独立的设置窗口，系统默认行为） | `⌘,` | `Ctrl+,` |
| 前往侧栏第 1–9 页（不含设置） | `⌘1` … `⌘9` | `Ctrl+1` … `Ctrl+9` |
| 导入节点 | `⌘I` | `Ctrl+I` |
| 连接或断开 | `⇧⌘C` | `Ctrl+Shift+C` |
| 打开仪表盘 | `⌥⌘D` | 无 |
| 测试延迟（代理页） | `⇧⌘T` | `Ctrl+Shift+T` |
| 更新订阅（代理页，即“刷新本页”） | `⌘R` | `Ctrl+R` |
| 编辑规则文本…（我的规则页） | `⌘E` | `Ctrl+E` |
| 查询出口 IP（概览） | `⇧⌘E` | 无 |
| 导入插件…（扩展 › 插件） | `⇧⌘I` | 无 |
| 添加映射…（扩展 › 映射） | `⇧⌘N` | 无 |
| 请求：暂停或继续刷新 | `⇧⌘P` | `Ctrl+Shift+P` |
| 请求：显示或隐藏详情 | `⌥⌘I` | `Ctrl+Shift+I` |
| 请求：显示或隐藏来源（macOS） | `⌥⌘L` | 无 |
| 请求：恢复默认列（macOS） | `⌥⌘R` | 无 |
| 请求：清除筛选（macOS 调试模式，菜单栏“筛选”子菜单里与工具栏“筛选”菜单同样的勾选项） | `⇧⌘F` | 无 |

### 命令面板（K10–K16）

`⌘K` 打开，盖在主窗口上。里面有：当前模式的每一页、当前状态下适用的应用级命令（连接或断开、导入节点、
切换代理模式、更新全部订阅、打开仪表盘）、所有订阅的节点（选中即切换）。输入名称的一部分或拼音首字母
（“xg” 找到 “香港”）即可；不输入时先列最近用过的五条，再列页面和命令，节点要输入后才出现。
排序规则在 `CommandPalette.swift`，有单元测试。面板里的名称必须和按钮、菜单上的一致（K11）。

### 动效（M8–M10、M15）

- 请求、连接、日志这些实时列表的新行直接出现，数字直接替换，不加 `withAnimation`（M8、M23）。
- 切页、切标签、选中一行都是即时的（M9、M10）。
- 忙碌指示在等待 300 ms 之后才出现，出现后至少停留 400 ms（M15）。

## 入口不变量

截图对比只能发现“画面变了”，发现不了“该有的东西没了”：调试模式去掉概览时，iOS 的连接开关跟着没了，截图照样通过。
下面几条不随导航改动而变，每个平台都用测试守住，改导航时测试会先失败：

1. **连接开关**：代理模式在概览（首页）上；调试模式没有概览，开关在每一页的固定位置（iPhone、Android 是页面底部的连接条，
   iPad 是详情栏底部，macOS、Windows、Linux 是侧栏底部）。同一个位置只有一个。macOS 的设置窗口是系统偏好设置窗口，不在此列（只管主窗口的每一页）；菜单栏项里仍有连接和断开。
2. **失败要在当前页说出来**：连接失败、VPN 授权被拒、保存设置失败这类提示，在用户正在看的页面上显示，不能只放在概览里。
   概览有自己的提示卡；其他页面用提示条、Snackbar 或侧栏；调试模式在连接条或侧栏里。
3. **开关不能用时说明原因并给出入口**：没有节点时不只显示一个灰掉的开关，而是写明“先导入”并给出导入入口。

| 平台 | 测试 |
|---|---|
| Windows、Linux | `screenshots/render.cjs` 每张截图都检查侧栏底部有且只有一个连接开关；`labels.test.ts` 检查失败原因和侧栏说明 |
| Android | `apps/android-native/app/src/test/java/io/anixops/net/ui/EntryTest.kt`：每个模式的每个页面检查连接开关和失败提示，没节点时首页给出导入按钮 |
| macOS | `apps/ios/UITests/NetworkCoreMac/MacEntryInvariantTests.swift`（XCUITest，CI 用演示数据运行）：两个模式的每一页检查侧栏底部有且只有一个连接开关（概览没有第二个开关），注入的失败提示在每一页都能看到（页面含代理 › 策略组和规则的三个子页）；`testSidebarListsTheObjects` 检查侧栏有订阅、策略组、我的规则、规则集、DNS 各一行 |
| iOS | `apps/ios/UITests/NetworkCoreApp/EntryInvariantTests.swift`（XCUITest，CI 的 iOS 模拟器上用演示数据运行）：每个模式的每个标签检查连接开关（`connect-switch`）和失败提示（`app-notice`）。代理模式的标签是 概览 · 代理 · 组网 · 规则 · 设置（iPad 侧栏同样；组网只在本构建带组网引擎时出现），扩展是规则页的分段「分流 · 扩展」，`testProxyModeTabs` 检查 |

## macOS 无障碍审计门禁

`MacAccessibilityAuditTests` 用截图用的演示数据启动（`-AnixOpsDemo YES`，参数同 `mac-screenshots.sh`），对下面每个页面跑 `XCUIApplication.performAccessibilityAudit`，有任何问题就失败（`#377`）：

- 主窗口：代理模式的 11 页（概览、代理、策略组、我的规则、规则集、DNS、插件、映射、解密、活动、请求）和调试模式的 3 页；
- 组网：概览、成员（无选中、选中行并打开检查器、地址未托管）、子网（同样两种）、路径（无选中、选中自定义路径打开编辑器）、本机（正常、被拒绝）、以及地区、添加网络、编辑网络、添加自定义路径四张表单；
- 设置窗口的 6 个标签（通用、连接、外观、通知、隐私、高级）和调试模式的设置；命令面板、导入表单、模式选择、首次启动的用户协议。
- 已知崩溃（`#419` 的 Settings.body 递归的另一个入口）：main 的 push run 47964347628 里，重启的应用在启动 2.3 秒后栈溢出（`MacSettingsLauncher` 的 `.task { openSettings() }` → showSettingsWindow → makeKeyAndOrderFront → updateScenePhase → 7 × `graphDidChange` ↔ `scenesDidChange` → Settings.body），293 个分片任务里出现 1 次。修法：调试启动器改为主窗口成为 key 后、在下一轮主运行循环里打开设置窗口（每次启动一次，不在场景更新里调用）。审计测试的启动参数不改：试过加 `-ApplePersistenceIgnoreState YES`，规则工具页的第一响应者随之改变，登记的焦点输入框 mismatch 从 1 变 0（PR #573 job 147176284038），登记依据的是现有启动状态，所以只修应用。

规则：

1. **审计类型**：除 `.contrast` 外的全部。对比度由 XCUI 按渲染像素测量，在 vibrancy 和选中态下不可靠，改由颜色令牌的静态对比度检查判定。
2. **只按元素身份过滤，且只过滤 App 自己不拥有的元素**，判断用 `issue.element` 的 identifier、元素类型和祖先；不按问题类型、描述文字或 frame 过滤：
   - 窗口的红绿灯按钮（`_XCUI:CloseWindow`、`_XCUI:MinimizeWindow`、`_XCUI:FullScreenWindow`、`_XCUI:ZoomWindow`）及其内部元素：标题栏由 AppKit 绘制，App 无法给它们加说明；
   - Touch Bar 及其内部元素：系统界面，条目不是 App 提供的；
   - 任何位置的 MenuButton（含工具栏菜单）和菜单式 Picker 的 PopUpButton（AppKit 的 NSPopUpButton）上的“Action is missing”（只过滤 `.action` 这一种问题；同一按钮上缺标签、点击区域或说明是 App 自己的问题，照常失败）：SwiftUI 工具栏的 `Menu` 是 AppKit 菜单工具栏项，其辅助功能元素没有按压动作，审计报“Action is missing”（`mesh-more`、`line.3.horizontal.decrease.circle`，改成 `.menuStyle(.borderlessButton)` 后仍然存在）。这一类（元素类型 menuButton 或 popUpButton；只限 `.action` 一种问题）**先证明可用再过滤**：测试对每个被过滤掉的这类元素点击一次，必须弹出带菜单项的菜单，再按 Esc 关闭；打不开就失败。只在最前面的可操作环境里验证：有 sheet 时只验证 sheet 里的控件（点击 modal sheet 后面的控件会把 sheet 关掉），没有 sheet 时只验证该页所属的窗口（设置页是设置窗口，其余是主窗口；后面窗口里的控件点不到，“not hittable”）；其余的控件在它们自己的页面验证，日志里逐个打印 `AUDIT-MENU-BACKGROUND`。
   - 系统生成的承载容器的“Element has no description”（2026-11-30 经用户决定放行并校验内容）：无标识、无标签的 `Group`，其上一级是 `Cell`（`OutlineRow > Cell > Group`，即每张表和列表的每个单元格）、`Window`（主窗口和设置窗口）、`SplitGroup` 或 `Sheet`（表单的内容视图，2026-11-30 同一规则下加入）；只限这一种问题。放行要同时通过内容校验：容器里至少有一个带标签或带值的后代，单元格所在的表还要暴露列标识；校验不过的照常失败，该元素上的其他问题类型也照常失败。每页的放行个数写在 `AUDIT-ISSUES` 摘要和 `AUDIT-HOSTING` 日志里。
3. 每个页面只在最后失败一次，列出按（问题，元素路径）分组的完整清单；单条问题的处理不截图、不加附件、不再查询 App。
4. **没有元素的问题不过滤**，一律判失败；日志里逐条打印它的描述，用来判断是哪个元素。
   曾经每页都有的没有元素的 “Parent/Child mismatch”，根因是 `.labelsHidden()` 的 switch 样式 `Toggle`（纯 SwiftUI 复现：隐藏标签的 switch 出 1 个；显示标签、空标题加 `.accessibilityLabel`、checkbox 样式都是 0，与位置无关）。App 里一律写 `Toggle("", isOn:)` 加 `.accessibilityLabel(原标签)`，由 ui_lint 的 U18 拦截。
5. 其余的问题都是 App 自己的：给容器加标签或 `.accessibilityElement(children: .contain)`，不加豁免。
6. **没有元素的 “Parent/Child mismatch” 有三个已证实的触发条件**，都在不含产品代码的纯 SwiftUI 复现 App（`apps/ios/Sources/AuditRepro`，由 `AuditReproTests` 在 CI 里每次运行）里复现：
   - 隐藏标签的 switch（`Toggle` 加 `.labelsHidden()`，或标签视图为空）：AX 角色变成 checkbox，每个出 1 个。App 里改写 `Toggle("", isOn:)` 加 `.accessibilityLabel(原标签)`（U18），开关的原生版面因此比隐藏标签的写法每边宽约 5 pt（系统给标签留的间距，64 × 26 对 54 × 24），没有任何干净的写法保持旧尺寸；
   - 持有键盘焦点的文本输入框（`TextField`、`SecureField`；按钮和列表持有焦点不触发）：每个出 1 个；
   - 线性确定进度条 `ProgressView(value:)`：每个出 1 个（`progressLinearNoLabel`）。没有干净的写法：隐藏它（`.accessibilityHidden(true)`）仍是 1，与文字合并（`.accessibilityElement(children: .combine)`）仍是 1，换成 `Gauge` 的 `.linearCapacity` 不出 mismatch，但多一个 “Unknown role” 的元素，而且比原来粗、是绿色。首页的订阅流量条因此按下面的登记表登记，UI 不改。
   证据（CI 运行）：https://github.com/AnixOps/anixops-net/actions/runs/46661105895 、https://github.com/AnixOps/anixops-net/actions/runs/46670826953 。
7. **登记表（2026-12-01 用户决定）**：只登记由最小复现证实的系统缺陷，只登记这一种问题（没有元素的 “Parent/Child mismatch”），个数必须精确。表在 `MacAccessibilityAuditTests.registeredNoElementMismatches`，其余页面一律要求 0；数多了或少了都判失败，信息里写明期望和实际。带元素的 mismatch、其他问题类型永远不登记。

   | 页面 | 个数 | 原因（复现变体） |
   |---|---|---|
   | 代理首页（proxy home） | 1 | 订阅流量的线性 `ProgressView`（`progressLinearNoLabel` = 1） |
   | 命令面板（palette） | 2 | 焦点在搜索框（`textFieldPlainStyleFocused` = 1，`buttonFocused`、`listFocused` = 0），加上它下面首页的流量条（同首页） |
   | 组网地区表单（mesh region sheet） | 1 | 焦点在申请理由输入框（`textFieldRoundedFocusedInSheet` = 1，`secureFieldFocused` = 1） |
   | 组网添加网络表单（mesh network sheet） | 1 | 焦点在名称输入框（同上） |
   | 组网编辑网络表单（mesh edit sheet） | 1 | 焦点在网络密钥输入框（`secureFieldFocused` = 1） |
   | 规则工具（proxy rules:tools） | 1 | 焦点在「域名或 IP」输入框（`textFieldPlainStyleFocused` = 1）：该页出现时输入框用 `@FocusState` 显式取得焦点（原先依赖 AppKit 的初始第一响应者，时序不定，运行 48445648211 的 job 148816438464 实测为 0） |

   `AuditReproTests` 断言登记的缺陷仍然复现：`textFieldPlainStyleFocused` 不再是恰好 1 就以 “系统缺陷已修复，请删除登记” 失败；阴性对照（基线、`toggleEmptyTitle`、`buttonFocused`）必须保持 0，阳性对照（`toggleLabelsHiddenRef`、`progressLinearNoLabel`）必须保持 1。系统缺陷修复后，删掉登记行和对应的复现变体。

新增页面或状态时同时加进 `MacAccessibilityAuditTests` 和 `mac-screenshots.sh`。

## iOS 无障碍审计门禁

`EntryInvariantTests` 里的审计用例（演示数据，`-AnixOpsDemo YES`）共用一个审计函数，有任何问题就失败：

1. **审计类型**：`XCUIAccessibilityAuditType.all.subtracting(.contrast)`。对比度由 `ui_contrast.py` 按颜色令牌判定；App 代码里已做的像素对比度修正保留。
   - **一次调用**：同一次启动、同一屏状态里一次审计 `all.subtracting(.contrast)`，问题处理函数负责失败、过滤和计数。曾在 PR #541 分成 `[.dynamicType]` 和其余类型两次调用，但没有消除 `accessibilityAudit Code=-56 "Audit failed to complete in time"` 超时（单独的 dynamicType 一次就用了 15.6 秒并超时，job 147384698983），还让第二次审计报出没有元素的问题：第一次的处理函数在第二次审计开始前查询了 App（窗口、栏、标识、`debugDescription`），与 PR #538 审计前查询的效果相同（job 146783262811）；自定义路径视口里没有元素的 “Text clipped” 都出现在 dynamicType 之后的第二次审计里（job 147189302697、147431133624）。所以改回一次调用。更早单次审计在托管 macos-26 虚拟机上要 10–17.5 秒，正好在系统 15–18 秒的上限边上，226 个 entry job 里有 5 个以该 Code=-56 失败（job 146796584869、146567156949、146549448078、146119081084、146273617632），三个审计页都出现过，失败发生在任何问题回调之前；视图里没有持续动画。2026-12-08/09 晚间更频繁（main d370e931 上 mesh-audit 连续两次，job 148033544151、148049270482）；四次探针（分支 `claude/project-thread-djaa1y-audit56probe`）没找到应用侧原因：耗时集中在 dynamicType 和 textClipped 两类（各 8–14 秒，并行），拆分调用、先做轻量预热审计、把弹窗下的页面移出无障碍树都没有缩短。**用户 2026-12-09 08:41 决定卡**：只在 Code=-56 且尚未报出任何问题时，同一测试里再审计一次（打印 `AUDIT-RETRY-56`）。**用户 2026-12-09（晚间，伦敦）决定卡改为最多再审两次（共三次）**，仍只针对 -56：探针 5/6（run 48361083670、48370838140）显示审计耗时跟随 runner 速度（快 runner 7–10 秒，慢 runner 13–16 秒，期限约 15 秒），页面标题栏无法移除或滚出无障碍树，而单次再审计在 job 148376102065、148483620463 里在同一台慢 runner 上又超时。任何报出的问题或其他错误照常立即失败，不重试；第三次 -56 失败。超时本身不能调大。再审计前先空等 15 秒（一个期限，不查询 App）：超时被放弃的那次审计仍在 testmanagerd 里运行，立刻开始下一次曾让 testmanagerd 崩溃（job 148790544054，SIGABRT，`AXMAXElementDetectorNode _screenEquivalenceToken` 往 NSDictionary 里放了 nil，即元素检测这一步），整轮测试随之重启。每页打印 `AUDIT-TIMING page=… pass=all attempt=… start=… firstIssue=… end=…`（Unix 秒）作证据。全分辨率截图改到审计之后，命名 `audit-after-<页面>`：审计前的查询和快照会改变审计结果。
2. **导航栏按钮的动态字体问题可以过滤，且只能这一种**：条件是 `issue.element` 为按钮、祖先含 NavigationBar，且问题类型为 `.dynamicType`。导航栏由系统绘制，App 无法缩放其字号。只按元素身份判断（从元素 `debugDescription` 的路径读取祖先，XCUIElement 相等性跨查询不可靠），不按描述文字或 frame。同一按钮上的其他问题、内容区按钮的动态字体问题、没有元素的问题，一律失败。
   **先证明可用再过滤**：对每个被过滤的按钮断言它存在、可点击、标签非空，并逐个打印 `AUDIT-NAVBAR-DYNAMICTYPE <标签>`。
3. **登记的豁免（组网页登记表共 8 条；外部工具访问另见本条末尾的表）**：用户 2026-12-07 12:08（伦敦）在决定卡上批准 iOS 的 dynamicType 登记，条件是每条在同一次运行里有字号证明（iOS 无 `AuditRepro`，它只覆盖 Mac）。用户 2026-12-07 13:07 / 13:09（伦敦）批准「可能不报」的 textClipped 登记：（custom paths viewport，`mesh-path-add-label`，textClipped）；用户 2026-12-07 15:54（伦敦）在决定卡上选「Allow, proof still required」，再批准一条「可能不报」的 dynamicType 登记：（Mesh policy viewport，`mesh-region-status-text`，dynamicType；job 146725131061 未报而同用例 AX3 证明通过（高度 18 → 129），job 146662390681 报）。布局不变时系统审计时报时不报（job 146508520551、146567156949、146628686227 报，146595853556 未报）；报告时必须通过同次运行的完整性证明（单行 widthRatio ≥ 0.85 × 高度比，或换行规则；框在窗口内），证明不过即失败；未报的运行打印 `AUDIT-REGISTERED-NOT-REPORTED` 并通过。**通用规则**（用户 2026-12-07 15:54（伦敦）：「类似的问题都去按这样的方式改」，批准全部同类）：dynamicType 或 textClipped 类的系统审计误报按（页面，元素标识，问题类型）登记；每条登记在某次运行里可以不被报告（`mayBeAbsent` 覆盖该条登记的全部类型），但同一次运行里它的证明必须通过；证明不通过，或登记的元素在该次运行里不存在，运行失败，无论审计是否报告了该问题（失败信息写出页面、元素标识、类型和证明数值）。报告次数多于 1 仍失败。此后新增同类登记照此规则办理，不再每次开决定卡。Mac 的 Parent/Child 精确次数登记表（`AuditRepro`）不适用本规则，保持不变。审计辅助里的 `registrations` 是（页面，元素标识，问题类型）登记表，每条只覆盖自己列出的类型（`dynamicType` 和/或 `textClipped`），其余类型照常失败。`dynamicType` 是系统误报：元素在 AX 字号下确实放大，审计仍报 “Dynamic Type font sizes are partially unsupported / unsupported”；`textClipped`（“may be clipped at larger Dynamic Type sizes”）是同一元素在带标识后的附带启发式。每条都必须有同一次运行里的证明：同一用例先分别以默认字号和 AX3（`UICTContentSizeCategoryAccessibilityXL`）启动并量该元素，AX3 高度不低于默认的 1.5 倍、文字不变、元素存在，才过滤该条的 `dynamicType`；登记了 `textClipped` 的还要证明文字完整绘制：无障碍标签无论是否截断都是完整字符串，不能当证据，只看 frame。未截断的文字随字号等比放大，截断的不会。满足其一即过：（a）单行：宽度比 ≥ 0.85 × 高度比（截断的单行宽度被行宽封顶，跟不上高度）；（b）换行：高度比 ≥ 1.8 × 同一次运行里单行参照文字（`mesh-paths-header`）的高度比，且右边缘在窗口内；并且 frame 整个在窗口内、导航栏之下、标签栏之上（未被裁切）。证明不通过则问题照常失败。只按（页面名，元素标识，类型）精确匹配，不按文字、元素类型。过滤时打印 `AUDIT-DYNAMICTYPE-PROVEN`（含类型、AX3 frame 与标签）。
   | 页面（审计名） | 元素标识 | 元素 | 问题类型 | 原因 / 证明 |
   |---|---|---|---|---|
   | Mesh policy viewport | `mesh-paths-header` | 「自定义路径」分区标题 | dynamicType（可能不报） | 滚动后标题进入策略视口，同一误报；证明为标题高度的默认 / AX3 比值 ≥ 1.5；按 2026-12-07 15:54 的通用规则「可能不报」，证明必须通过 |
   | custom paths viewport | `mesh-paths-header` | 「自定义路径」分区标题 | dynamicType（可能不报） | 同上 |
   | custom paths viewport | `mesh-path-add-label` | 「添加自定义路径」行里的文字（`MeshAddRowLabel`，`.font(.body)`，`lineLimit(nil)` + 纵向 `fixedSize`，无固定字号或字号上限） | dynamicType（可能不报）；textClipped（可能不报） | 合并 main #482（`canEditPaths`）后该行进入视口，报 “unsupported”；证明为高度比 ≥ 1.5（20.3 → 48）。曾另报 “Text clipped”：原文案「添加路径」的文字框是 SwiftUI 给的 67.67 pt，审计预期约 68 pt，10 次运行有 9 次报；布局修改（`.layoutPriority(1)`、`ViewThatFits`、文字自身 `.frame(maxWidth:)`）都改不了被审计的文字节点的框（即字形框）。用户 2026-12-07 选了更长的文案「添加自定义路径」；去掉内层标识的实验（job 146595853556）里 unsupported 照报，所以保留标识与本登记。Text clipped 按用户 2026-12-07 的决定登记为「可能不报」，报告时须通过完整性证明 |
   | Mesh policy viewport | `mesh-region-status-text` | 地区建议文字「至亚太的延迟持续较低，可申请变更至亚太。」（`MeshRegionSheet` 整行按钮里的状态文字，`.subheadline` 文字样式，可随字号缩放） | dynamicType（可能不报） | “partially unsupported” 误报，字体已是文字样式，无可改的根因；证明为该文字高度比 ≥ 1.5，演示文字固定。按用户 2026-12-07 15:54 的决定登记为「可能不报」（job 146725131061 未报、146662390681 报），报告时仍须通过同次运行的证明且只能出现 1 次 |
   | Mesh policy viewport | `mesh-notice-text` | 提示文字「至中国大陆的跨区链路中断：中国大陆的成员与子网暂不可达。」（`MeshNoticeRow` 里的文字，`.subheadline` 文字样式，可随字号缩放；标识作为文字的第一个修饰符直接挂在文字节点上（挂在合成元素或 frame 之后时，审计报的文字节点没有标识）；iOS 上不可选中，只有 Mac 可选中——iOS 的 `.textSelection` 会把文字包进无标签的包装节点并吃掉标识） | dynamicType（可能不报） | 同一误报，无可改的根因；证明为该文字高度比 ≥ 1.5；自定义路径视口也登记（见下一行），因为是否进入该视口取决于滚动位置 |
   | custom paths viewport | `mesh-region-status-text` | 地区建议文字「至亚太的延迟持续较低，可申请变更至亚太。」 | dynamicType（可能不报） | 与策略视口同一误报；审计时页面偶尔滚回上方，策略区文字进入自定义路径视口（main ff9f06c，job 147335112590：标题 y=770、地区建议文字 y=289 被报）；按用户 2026-12-07 15:54 的通用规则登记为「可能不报」，报告时须通过同次运行的 AX3 证明，最多 1 次 |
   | custom paths viewport | `mesh-notice-text` | 提示文字「至中国大陆的跨区链路中断：中国大陆的成员与子网暂不可达。」 | dynamicType（可能不报） | 与策略视口同一误报；审计时页面偶尔滚回上方，策略区文字进入自定义路径视口（main ff9f06c，job 147335112590：标题 y=770、地区建议文字 y=289 被报）；按用户 2026-12-07 15:54 的通用规则登记为「可能不报」，报告时须通过同次运行的 AX3 证明，最多 1 次 |
   | add path sheet | `mesh-path-save` | 添加自定义路径弹窗底部的「保存」按钮（`BrandButtonStyle`，`.headline` 文字样式，可随字号缩放） | dynamicType（可能不报） | 同类误报，按钮文字是文字样式，可随字号缩放；job 147704578576 报，其余运行未报；按用户 2026-12-07 15:54 的通用规则登记为「可能不报」，报告时须通过同次运行的 AX3 证明（按钮高度比 ≥ 1.5），最多 1 次；证明的两次启动（仅调试构建）去掉按钮的 44 pt 最小高度（`-AnixOpsProofNoMinHeight YES`），使测得的高度就是文字的高度，比值须 ≥ 1.5；被审计的启动不变（用户 2026-12-08 19:55 决定卡「Proof launch without the 44pt floor」） |
   - 证据：run 47672899104 的实测高度（默认 / AX1 / AX3 / AX5）：默认选路、跨区链路 40.3 / 53.7 / 68 / 83.3，自定义路径 44 / 57 / 71.3 / 85.7（当时临时加了 prominence），添加自定义路径 20.3 / 33.7 / 48 / 63.3。文字随字号放大，判定为审计误报。更早的用例用了无效的字号名，不作依据。
   - 次数：每条登记都可以不报（0 次通过，打印 `AUDIT-REGISTERED-NOT-REPORTED`），多于 1 次失败；无论报不报，同次运行的证明不通过或元素缺失都失败。
   - 移除条件：审计不再报告该问题。
   - **添加路径弹窗的审计不审计其下页面的顶部区**（用户 2026-12-09 19:52（伦敦）决定「先放宽减少项目一些，尽可能保证通过」，为让审计在系统约 15 秒期限内完成、减少 `Code=-56`）：组网页顶部的状态区和提示区（`statusSection`、`noticesSection`，含 `mesh-region-status-text`、`mesh-notice-text`）由策略视口和自定义路径视口两个审计覆盖；add path sheet 审计的启动带 `-AnixOpsAuditSkipMeshHeader YES`（仅调试构建、仅 iOS，发布构建恒为 false），弹窗下的页面不再绘制这两个区，所以该页不登记这两个元素（本来也没有登记）。依据：探针 5（run 48361083670，job 148521350342）隐藏顶部区后审计由约 10–12 秒降到约 6–9 秒；本分支的添加路径弹窗审计带该标志后约 12 秒降到约 10 秒（job 148656052175 通过）。自定义路径视口的审计保留顶部区：去掉顶部区后页面变短，搜索栏（`.searchable`）静止时只有 9.7 pt 高（frame (16,117,370,9.67)，导航栏 62..141.67，“Hit area is too small”；job 148627224856、148656052175），滚回顶部也一样，所以该审计不使用此标志，两条登记保持。证明启动（`measureProofs`）不变；`mesh-paths-header`、`mesh-path-add-label`、`mesh-path-save` 不在顶部区，登记保持。
   - 「添加自定义路径」弹窗的「取消」不在此表：它是导航栏按钮，走第 2 条的按钮身份过滤。
   - **外部工具访问与确认框的登记**（`PhoneLinkAuditTests.swift` 的 `PhoneLinkElement`，按上面的通用规则，全部「可能不报」）：夜间运行 run 52445386287 的 10 个审计里 9 个在第一个问题处失败（动态字体 8 个、确认框 `Text clipped` 1 个）。被报的都是系统文字样式或系统弹窗的文字，应用内没有 `lineLimit`、固定高度、字号上限或缩放限制，默认字号截图里没有截断，所以没有界面修改，只给文字加了无障碍标识。证明与上面相同：审计前以默认字号和 AX3 各启动一次（与被审计的演示状态相同），元素存在、文字等于登记的全文、高度比 ≥ 1.5；证明不通过则用例失败，无论审计是否报告。AX3 下页面用短拖动滚到该元素。

     | 页面（审计名） | 元素（标识） | 问题类型 | 依据 |
     |---|---|---|---|
     | external tools off / paired（各自含 end of page，共 4 页） | 开关标题「允许已配对的电脑访问」（`settings.mcp.enabled` 里的文字）、「读取状态」「执行操作」（`settings.mcp.read.title` / `act.title`）及两条说明（`read.hint` / `act.hint`） | dynamicType | 执行操作的标题和说明报过；其余同一构造 |
     | 同上 4 页 | 首个分区的两段页脚（`settings.mcp.enabled.footer`、`settings.mcp.status`）、配对分区页脚（`settings.mcp.computers.footer`） | dynamicType | 未报；与被报的访问记录页脚同一构造 |
     | 同上 4 页 | 「权限」「已配对的电脑」分区标题（`settings.mcp.permission.header` / `computers.header`） | dynamicType | 「已配对的电脑」报过 |
     | 同上 4 页 | 内联选择器标题「请求内容」（`settings.mcp.content`，与三个选项行共用标识，故同时匹配全文）和三个选项文字 | dynamicType | 标题报过；选项是同一选择器里的行文字 |
     | 同上 4 页 | 行按钮里的「扫码配对」（`settings.mcp.pair`）和「访问记录」（`settings.mcp.log`） | dynamicType | 未报；同一表单里的行文字 |
     | external tools off（含 end of page） | 空状态「尚未配对电脑」（`settings.mcp.computers.empty`） | dynamicType | off end of page 报 |
     | external tools paired（含 end of page） | 两台电脑行的名称与指纹（`settings.mcp.computer.<id>.name` / `.fingerprint`） | dynamicType | 未报；同一表单里的行文字 |
     | external tools log、external tools empty log | 页脚「仅保存在此手机，最多 200 条。」（`settings.mcp.log.kept`） | dynamicType | log 报；empty log 是同一元素 |
     | external tools empty log | 「暂无访问记录」（`settings.mcp.log.empty`） | dynamicType | 未报；与页脚同一构造 |
     | external tools clear log / removal dialog | 确认对话框标题（`phonelink.clear-log.question`、`phonelink.removal.question`） | dynamicType、textClipped | 与配对框标题同一构造 |
     | external tools pairing dialog | 配对框标题与说明（`pairing.confirm.question` / `.message`） | dynamicType、textClipped | 标题报 textClipped；说明同一构造 |
     | computer action confirmation | 问题标题与操作文字（`computer.confirm.question` / `.action`） | dynamicType、textClipped | 操作文字报过 textClipped |

     与组网页登记的两处不同：（1）开关和行按钮里没有自己标识的文字，按（页面、所在控件的标识、全文、类型）匹配：问题元素是该控件本身，或没有标识的 `StaticText`；证明量控件里的同一段文字。单元格、分区标题和页脚里只有一段文字时，无障碍元素的框是整个单元格，不随字号同比放大（空状态「尚未配对电脑」原是单独一行：52.3 → 78，比值 1.49；`HStack` 加 `.accessibilityElement(children: .contain)` 无效，run 52897984333）。它因此放在配对分区页脚里、说明文字上方，两段文字各有自己的框。（2）对话框的换行证明里，参照的单行文字是外部工具访问页的「读取状态」（`settings.mcp.read.title`），因为卡片里没有单行文字。
     清除记录和移除电脑的确认原是系统提示框，审计对它们报没有元素的问题（清除记录：UILabel 动态字体；移除：Potentially inaccessible text），没有元素的问题不能登记，改为应用内对话框（run 52675477398）。
     审计函数在每页报出全部问题后才结束（审计期间 `continueAfterFailure = true`），不在第一个问题处停止。
     尚未登记、可能在下一次夜间运行被报的：访问记录的日期行与记录行、对话框按钮、确认框的开关与 60 秒说明、「访问记录」行右侧的条数。报出后按同一规则处理（先查界面能否修）。
4. **App 自己拥有的元素不过滤，改根因**（登记表里列出的元素除外）：列表行、面板内的按钮等内容区元素的动态字体、截断、点击区域等问题，修改代码，不加豁免。

## 自动检查

UI/UX 问题不靠人截图指出。下面三层按顺序拦截，前两层是 CI 门槛，第三层每天自动跑。查出的现有问题直接修，不加豁免、不加白名单；规范确实不适用时先改 anixops-design 的规范，再改检查。唯一的例外表是 U25 和 U27 的逐键登记（见「界面文案」）。

### 第一层：代码检查（`ui_lint.py`，所有平台）

CI 的 “UI lint” 步骤运行 `.github/scripts/ui_lint.py`（几秒钟，在路径分类 job 里和其他静态检查并行）。界面代码里的颜色只能来自
生成的令牌文件（`design_tokens.py` 从 `apps/ios/Design/tokens.json` 生成，AnixOps Design 已对每一对令牌算过对比度），所以：

| 规则 | 拦什么 | 改成什么 |
|---|---|---|
| U1 颜色字面量 | `#fff`、`rgb()`、`Color(red:)`、`Color.orange`、`.white`、`Color(0xFF…)`、XAML `"#AARRGGBB"` | 对应的令牌：`brand.*` / `Brand.*`、CSS 变量、`BrandTokens.kt`、`BrandTokens.xaml`、GTK `brand-*.css` |
| U2 派生颜色 | 给颜色 `.opacity()`、`color-mix()`、`.copy(alpha =)` | 浅色底用 `soft` / `successSoft` / `warningSoft` / `dangerSoft`，中性底用 `raised`（fill-1）或 `fill-2/3`，次级文字用 `text2` / `text3`，线用 `border` |
| U3 淡化禁用 | 禁用态把控件整体调淡（`opacity`） | 禁用文字 `text3`（label-3），底色 `raised`（fill-1）；规范 actions.md H10 |
| U4 设置首屏超预算（Apple） | `SettingsView` 首屏的 `Form` 超过 8 个分区或 16 行（AnixOps Design N25）；首屏用了脚本组成表 `SETTINGS_COMPOSITES` 里没有的 `*Section` | 把不常用的项移到「高级」或「隐私与诊断」二级页；新的组成分区在表里登记它占几个分区、几行 |
| U5 用户列表不折叠（Apple） | 表单或列表里对插件、脚本、Wi‑Fi、规则、主机、映射、重定向的 `ForEach` 直接列出全部（N26） | 只列前 5 条（`.prefix(` 或 `shown` / `visible` 这类变量）加「显示全部 N 个 / 收起」，或放到专门的列表页 |
| U6 总开关混在条目里（Apple） | 和用户列表 `ForEach` 同一个 `Section` 里的 `Toggle`（N27） | 总开关单独一个分区，放在列表上方 |
| U7 口语化文案（所有平台的文案表） | 第二人称、语气词和口语词、英文缩写和口头词、感叹号（W1–W3，词表 `formal-copy.json`；占位符 `%@`、`{name}` 先去掉再匹配） | 按上文「界面文案」改写，三种语言一起改 |
| U8 解释性文案（所有平台的文案表） | 解释性连接词（「因为」「这样」「以便」、"because"、"so that"，W5），或一条文字超过两句（W6） | 删掉原因和原理，只留做什么、改变什么（W4） |
| U9 原生开关 | macOS 编译的 Swift 里不在 Form / List / Section / GroupedForm 内、自身和祖先都没有 `.toggleStyle(.switch)` 的 `Toggle`；文件名不含 Dialog / Confirmation / Sheet 的文件里的 checkbox（`.toggleStyle(.checkbox)`、Compose `Checkbox`、XAML `<CheckBox>`、GTK 非单选的 `CheckButton`）（G1） | 即时生效的设置一律用平台开关：Swift 加 `.toggleStyle(.switch)`，Compose `Switch`，WinUI `ToggleSwitch`，GTK `SwitchRow`；只有按按钮提交的对话框、确认框、sheet 才用 checkbox |
| U10 系统控件 | 自定义 `ToggleStyle`、`SwitchDefaults.colors(`、XAML ToggleSwitch / CheckBox / RadioButton / Slider 设置 Template、Foreground、Background、BorderBrush、GTK CSS 里 switch / check / radio / scale 带颜色、背景或边框；在主题之下设置强调色，容器上的也算，它会传给里面所有的开关和按钮：SwiftUI 任意视图上的 `.tint(`、`.accentColor(`，UIKit 的 `tintColor =`，Compose 在 `ui/theme/Theme.kt` 之外的 `MaterialTheme(`、`colorScheme.copy(`、`lightColorScheme(`、`darkColorScheme(`，以及 Button / IconButton / Checkbox / RadioButton / Slider / SegmentedButton 的 `*Defaults.*Colors(`，XAML 在 `Theme/BrandTokens.xaml` 之外的 `SystemAccentColor*`、`AccentFill*`、`ToggleSwitch*`、`AccentButton*` 资源（含 C# 里给 `Resources[...]` 赋值），GTK 在 `brand-light.css`、`brand-dark.css` 之外的 `@define-color accent_*`、`accent_color`、`accent-color`、`.accent` 规则和 Rust 里的 `add_css_class("accent")`（G2） | 删掉样式，用系统控件和系统强调色；强调色只在各平台唯一的主题定义里设一次：Apple 是每个 App 目标（App、Mac、小组件）资源目录里的 `AccentColor` 颜色集（App、小组件的亮、暗两色等于 `brand.primary`；Mac 在默认按钮、侧栏选中、开关上是白字下的填充色，等于 `brand.primaryFill`，白字对比度不低于 4.5:1；`project.yml` 用 `ASSETCATALOG_COMPILER_GLOBAL_ACCENT_COLOR_NAME` 指定），iOS 在 `NetworkCoreAppMain.swift` 根文件给窗口设一次 `tintColor`（`BrandWindowTint`），开关保持系统绿色；Mac 跟随用户在系统设置里选的强调色，选“多色”时显示资源里的品牌色；其余文件的 `tintColor =`、该文件里的第二处，以及任何位置的 `.tint(` 都不允许 Windows：`Theme/MacStyle.xaml`、`MacSidebar.xaml`、`MacTable.xaml` 是系统控件取得模板和颜色的唯一位置，U10 不读这三个文件（用户 2026-12-06 的决定，见「Windows / Linux 的 macOS 风格」），它们和其余 Windows 代码由 U19–U22 管；U10 在 Apple、Android、Linux 照旧 |
| U11 文字样式 | Swift `.system(size:`、`Font.custom(`；Compose `N.sp`、`fontSize =`、`FontFamily(`；XAML 和 C# 字面量 `FontSize`、`FontFamily`；GTK CSS `font-size`、`font-family`（G10） | 平台文字样式和字阶令牌：`BrandFont.*`、`BrandType`、XAML `BrandType*Size`、等宽字体 `BrandMonoFontFamily`；令牌文件本身按路径排除 |
| U12 图标尺寸 | XAML `FontIcon` / `SymbolIcon` 字面量的 `FontSize`、`Width`、`Height`（G9） | 取旁边文字所用字阶的 `BrandType*Size` 资源 |
| U13 macOS 设置窗口 | macOS 应用里没有 `Settings {` 场景；`MacSettingsView.swift` 里有 `.pickerStyle(.segmented)` 、数字的 `.frame(maxWidth:)` 或 `.buttonStyle(.brandPrimary / .brandSecondary)`（macos-structure X2、X6；`.tint(` 归 U10） | 设置做成独立的 `Settings {}` 窗口；多选一用 `.pickerStyle(.menu)`；窗口定宽，内容撑满，不加宽度封顶 |
| U14 macOS 内容宽度封顶 | macOS 主窗口 Swift 里数字的 `.frame(maxWidth:)`；只有行尾带 `// empty-state` 注释、宽度不超过 520 的空状态文字块可以（macos-structure X2） | 表格和表单撑满窗口；空状态文字块加 `// empty-state` |
| U15 macOS 推页 | `NetworkCoreMac` 里的 `NavigationLink`、`navigationDestination`（macos-structure X4） | 侧栏用 tag 选择，详情放右侧检查器，新建用表单 sheet |
| U16 macOS 滑动操作 | `NetworkCoreAppHost` 里 macOS 编译器看得到的 `.swipeActions`（macos-structure X9） | 放进 `#if os(iOS)`，Mac 用 `.contextMenu` |
| U17 macOS 表单内边距 | `NetworkCoreMac` 里直接加在 `Form` / `GroupedForm` 上的 `.contentMargins(`、`.padding(`、`.safeAreaPadding(`（alignment G3） | 分组表单的内边距由系统决定，不手工覆盖；要留白改外层容器 |
| U18 macOS 隐藏标签的开关 | macOS 编译的 Swift 里，`Toggle` 的修饰链上出现 `.labelsHidden()`（`Picker`、`TextField` 不在此列） | 写 `Toggle("", isOn:)` 加 `.accessibilityLabel(原标签)`，保留 `.toggleStyle(.switch)`。原因：XCTest 的无障碍审计对每个“switch 样式且隐藏标签”的 `Toggle` 报一个没有元素的 “Parent/Child mismatch”（`AuditRepro` 复现，纯 SwiftUI：`.labelsHidden()` 的 switch 为 1，显示标签、空标题加 accessibilityLabel、checkbox 样式均为 0，与它在 Form、`safeAreaInset` 还是普通视图里无关） |
| U19 macOS 风格就位（Windows） | `App.xaml` 没有先合并 `BrandTokens.xaml` 再合并 `MacStyle.xaml`；`MacStyle.xaml`、`MacSidebar.xaml`、`MacTable.xaml` 缺 `HighContrast` 主题字典，或缺必需样式（胶囊开关、推送 / 强调 / 工具按钮、文本框、搜索框、弹出按钮、分段控件、分组表单、工具栏、状态栏、检查器、文字样式、表格行）；没有基于 `MacSwitchStyle` 的 ToggleSwitch 隐式样式；`BrandTokens.xaml` 缺 Mac* 画刷（它由生成器产生） | 补齐样式和 `HighContrast` 字典；Mac* 令牌改 `design_tokens.py` 后重新生成 |
| U20 开关无文字（Windows） | XAML `ToggleSwitch` 的 `OnContent` / `OffContent` 非空，或 `Style` 不是 `MacSwitchStyle`；C# 里 `OnContent` / `OffContent` 赋的不是 `string.Empty` 或 `""`；`MacSwitchStyle` 模板里有 `OnContentPresenter` / `OffContentPresenter` | 开关不写「开 / 关」，名称用 `Header` 或 `AutomationProperties.Name`，状态由系统播报 |
| U21 模板只在主题里（Windows） | `Theme/Mac*.xaml` 之外的 `ControlTemplate`、C# 的 `.Template =`、`XamlReader`；引用系统默认外观的 `DefaultToggleSwitchStyle`、`DefaultTextBoxStyle`、`DefaultComboBoxStyle`、`DefaultAutoSuggestBoxStyle`、`DefaultRadioButtonsStyle` | 控件的外观改在 `Theme/Mac*.xaml`；页面用样式键或隐式样式 |
| U22 令牌尺寸（Windows） | 页面里字面量的 `CornerRadius="N"`（N 不为 0）；ListViewItem 样式里低于 26 的字面量 `MinHeight` / `Height`；带 `ui:UiGeometry.Role="page-content"` 的元素距侧边不足 24（Margin 加 Padding，资源按令牌计） | 圆角、行高、边距取 `BrandTokens.xaml` 的 `Mac*` 资源（`MacFormRadius`、`MacTableRowHeight`、`MacPageMargin`、`MacToolbarPadding`） |
| U23 换行文字不用紧行框（Windows） | Windows 的 TextBlock 换行（`TextWrapping` 为 `Wrap` / `WrapWholeWords`，或 `MaxLines` 大于 1）又用了 `TextLineBounds="Tight"`，无论写在元素上还是来自它的样式（`BasedOn` 逐级解析）；样式本身同时设置两者也算。Tight 把每行的框切在基线上，换行后第二行画在第一行上（PR 509 的订阅行）；截图几何检查只比较不同元素，查不出同一个 TextBlock 内部的重叠 | 换行的文字用 `TextLineBounds="Full"`（行首留白用上边距抵消，G6、G9、G12 照旧检查），或改成一行加 `TextTrimming` |
| U24 iOS 次要文字（`ui-ux#ios-secondary-text`） | iOS 目标能编译到的 Swift（不含 Mac 应用、隧道、命令行工具，只在 macOS 生效的 `#if` 分支不读）里：`.secondary` 或 `secondaryLabel`；带标题或 header 参数的 `Section`；`Section` 页眉页脚（及 `SettingsSection` 页脚）、`LabeledContent` / `GeoLabeledContent` 的值、`ContentUnavailableView` 说明里的 `Text` / `Label` 没有 `.brandChromeText()`、`.brandSecondaryText()` 或 `brand.` 前景色；`LabeledContent(value:)`；`Toggle` / `Picker` 标签未标注的第二行。应用自定义的视图和辅助函数不跟踪 | 用 `.brandSecondaryText()`、`.brandChromeText()` 或 `brand.text2`；`Section("…")` 改成 `header:` 闭包；值写成 `{ Text(verbatim: value).brandChromeText() }` |

| U25 文案过长（安卓、catalogue） | 去掉占位符后中文超过 80 字、英文超过 200 个字符 | 三语都能不丢事实、读起来自然时改写；否则逐键登记在例外表 |
| U26 内部实现术语（安卓、catalogue） | 引擎 / engine、隧道扩展、回环 / loopback、内存 / memory、守护进程 / daemon、套接字 / socket、协议栈、线程、沙盒、命名管道 / IPC 等 | 写界面既有的名称（内核 / Core、核心服务、连接、本机）或删去 |
| U27 分句过多（安卓、catalogue） | 按句末标点和分号切分超过 3 个分句 | 删掉解释性内容；改不自然的逐键登记 |
| U28 无人引用的字符串（安卓） | `values/strings.xml` 里没有任何 `R.string.x` / `@string/x` 引用的键；应用代码里的 `getIdentifier(` | 三种语言一起删除；按静态资源名引用 |

U25、U26、U27 目前只读安卓字符串表和 `crates/client-strings/catalogue.json`；Apple 的 `.xcstrings` 重组合入后在 `ui_lint_parts/copy_limits.py` 的 `table_of` 里开启。

U9 和 U18 只读 `project.yml` 里 NetworkCoreMac 目标编译的 Swift 文件，并按 `#if os(macOS)` 取 macOS 的分支。

常用对照：

- 深色模式里浮在卡片上的东西（按钮、菜单、提示、对话框、Toast）要比所在的面高一级：桌面端用 `--control`（半透明 fill，叠在什么上面就比它亮一级）
  和 `--overlay-surface`（bg-elevated 加一层 fill-1，再加 `--highlight` 一像素亮边）；Apple 端用 `.brandSheet()`。
- 板岩色主卡、小组件、实时活动永远是深色：文字 `Brand.line` / `lineMuted` / `lineFaint`，底 `lineFill` / `lineFill2`，线 `lineRule` / `lineRuleStrong`，
  外边 `lineEdge`，都是深色主题的令牌。
- 设置行的彩色图标块用 `tile*`（侧栏不用，侧栏是单色 SF Symbols）（浅色图表色，白色图形在两种主题下都不低于 3:1），图形颜色 `onTile`。
- 相机画面上的文字用 `Brand.line`，背后衬 `mediaScrim`；二维码底色 `qrPaper`（两种主题都是白）。

需要的颜色令牌里没有时，在 `apps/ios/Design/tokens.json` 里引用 AnixOps Design 已有的令牌加一个名字，再运行 `design_tokens.py` 生成；
AnixOps Design 里也没有，就先在 anixops-design 提 PR。`ui_lint.py --self-test` 是检查本身的测试，改规则时一起改。

### 第一层：颜色对比度（`ui_contrast.py`，所有原生平台）

CI 的 “UI contrast” 步骤（和 “UI lint” 同在路径分类 job 里，Linux，几秒钟）运行 `.github/scripts/ui_contrast.py`：先跑 `--self-test`（通过和失败的夹具），再对
各平台生成的令牌文件按 WCAG 2.x 计算每一对前景、背景的对比度，浅色、深色都算，低于下表就失败。运行审计（axe、XCUITest）测的是渲染后的像素，
毛玻璃、半透明材质和选中态下不可靠，所以对比度以这里为准。

| 平台 | 读取的文件 |
|---|---|
| iOS、iPadOS、macOS、小组件 | `BrandTokens.swift`；三个 `AccentColor.colorset`（Mac 的是白字下的填充，其余是底色上的强调色） |
| Android | `BrandTokens.kt`；`ui/theme/Theme.kt` 里 Material 配色槽到令牌的映射（每个槽必须指向 `palette.<令牌>`，每个 on 槽在它所在的各个表面上都按 4.5:1 检查；解析不了的槽、没归类的槽都失败） |
| Windows | `BrandTokens.xaml`；源码里用到的 WinUI `TextFillColor*Brush` 和 `System*Brush`（`{ThemeResource System…}`） |
| Linux | `brand-light.css`、`brand-dark.css`；源码里用到的 libadwaita 的 `dim-label` |

每个平台按自己文件里的值算，哪个平台的生成文件落后就只那个平台失败。

| 角色 | 最低对比度 | 适用 |
|---|---|---|
| 文字（text） | 4.5:1 | `text`、`text2`、`primary`、`info`、`success`、`warning`、`amberText`、`danger`、`onPrimary`，以及板岩色上的 `Brand.line`、`lineMuted`、`onSlateAccent`、`sky`、`amber` |
| 不可用文字（inactive） | 3:1 | `text3`（label-3）：禁用、排除、缺失值的文字，WCAG 1.4.3 对不可用控件免除要求，仍保底 3:1；有信息要读的文字用 `text2`，由下面的「label-3 的用法」按源码检查 |
| 图形（graphic） | 3:1 | 图表色 `chart1–4`、`Brand.lineFaint`、`indigo`、`purple`，以及色块上的 `onTile` 图形（WCAG 1.4.11） |

背景取令牌允许的那些：`bg`、`surface`，以及半透明填充叠在它们上面的结果（`raised`、`soft`、`successSoft`、`warningSoft`、`dangerSoft`，写作 `soft@bg`）；
板岩色卡片上取 `slate`、`slate2` 和 `lineFill` / `lineFill2`；相机画面上的文字取 `mediaScrim` 叠在白色上的最坏情况。

**完整性。** 脚本里的 `ROLES` / `BRAND_ROLES` 给生成文件里的每个令牌定一个角色，`PALETTE_PAIRS` / `BRAND_PAIRS` 是前景与背景的配对表。
文字、不可用文字、图形角色的令牌必须是至少一对的前景，背景和填充角色的令牌必须被至少一对用作背景；
文件里有而表里没有的令牌、表里有而文件里没有的令牌、低于角色下限的配对都会失败。所以新增令牌时必须同时说明它是什么、在什么底上用。
不是文字也不表示状态的令牌（边框、阴影、相机底、二维码纸）标 `decorative`，这个决定写在脚本里，随 PR 评审。

**label-3 的用法。** `text3` 在浅色底上只有约 3.6:1，不能当可读文字的颜色。脚本读源码检查：Apple 的 `Text` / `Label` 上的 `brand.text3`，
只有同一行的条件写明禁用、排除或缺失状态（`enabled`、`isEnabled`、`.excludes(`、`== nil`）或文字是缺失值的破折号 `—` 时才通过；
图标、形状、描边上的 `text3` 不受限制。Android 的 `color = …text3`、Windows 里不在 `Fill` / `Stroke` 或 `MeshMissing` 样式里的 `BrandText3Brush`、
GTK 里 `.mesh-missing` 以外的 `@brand_text_3` 都失败，改用 `text2`。这是按写法判断：返回 `Color` 的辅助函数（如 `liveEnded`、`dotColor`、状态色函数）里的
`text3` 不跟踪，它们现在都是形状和图标的颜色；以后用在文字上要先改成 `text2`。

**渐变。** 板岩色渐变上的文字不只看两端：`GRADIENTS` 里的每一条渐变取 11 个采样点（从起点到 `max_t`），分别按 gamma 编码的 sRGB（SwiftUI、Skia 的做法）和线性光插值，
每个前景色在每个采样点上都要达到 4.5:1。源码里起点或终点是板岩色（`Brand.slate`、`Brand.slate2`、`heroStart`、`heroEnd`）的 `LinearGradient` /
`linearGradient`，必须是 `GRADIENTS` 里声明的那一条，否则失败。小组件背景是 slate 到 indigo：纯 indigo 上没有任何令牌文字能到 4.5:1（白色 4.47:1），
所以渐变的终点设为 `UnitPoint(x: 1.25, y: 1.25)`，右下角只走到 80%（`max_t = 0.8`，脚本检查源码里的终点必须是这个值），
这一段上只有 `line` 达到 4.5:1（`lineMuted` 只到约 35%），小组件上的文字一律用 `Brand.line`。小组件路由线的描边（`sky`、`lineFaint`）画在渐变上，按图形 3:1 还没有检查。

**系统颜色。** 应用在没有令牌的地方用平台颜色画文字或图形时，只有把文档给出的亮、暗值写进脚本的 `WINUI_TEXT` / `ADWAITA_TEXT`（带出处注释）才算数；
用了没声明的系统颜色就失败。当前：WinUI 的 `TextFillColorPrimary / Secondary / Tertiary`（Tertiary 只能用于 `Fill`、`Stroke` 这类图形）、
`SystemFillColorCritical / Success / Caution`（文字 4.5:1，`Fill`、`Stroke` 3:1，背景取 `BrandBg`、`BrandSurface`），其他 `System*Brush`（例如 `SystemFillColorAttention`，现在没有用到）先从 microsoft-ui-xaml 的 `Common_themeresources_any.xaml` 取值声明再用；
libadwaita 的 `dim-label`（0.55 不透明度，浅色底上不到 4.5:1，所以界面一律用 `mesh-quiet`，即 `text2`）。

**Apple 的系统语义色（已决定）。** <a id="ios-secondary-text"></a>
iOS（含小组件和实时活动）的次要小字用品牌令牌 `brand.text2`，不用系统灰（2026-12-29 决定，在 iOS 上取代 2026-11-30 的决定）：默认对比度下系统灰在浅色样式里只有约
3.2–4.0:1，`text2` 在 `bg`、`surface` 上浅色 5.33 / 5.80:1，深色 8.16 / 6.61:1，由 `ui_contrast.py` 按令牌检查。写法（`BrandPalette.swift`）：应用自己标成次要的文字用
`.brandSecondaryText()`；系统默认画灰的文字（分区页眉和页脚、`LabeledContent` 的值、开关和选择器的副标题、`ContentUnavailableView` 的说明）用 `.brandChromeText()`；
带标题的 `Section("…")` 改写成 `header:` 闭包；应用自定义视图放进页眉时在视图内部标注。`ui_lint.py` 的 U24 按源码检查。
灵动岛恒为黑底，用深色配色的 `text2`；锁定屏幕的附件小组件由系统按单色鲜明效果绘制，令牌颜色不起作用，文字不再另设灰色。
系统自己绘制、应用改不了颜色的灰字（系统弹窗、标签栏、搜索框、菜单、输入框占位文字）按系统外观接受。
macOS 不变：次要文字继续用系统颜色（`.secondary`、`secondaryLabel`），同一套辅助方法在 Mac 上保持原样。
三级、四级标签色不用于文字（见下）；要求是在「增强对比度」打开时系统次要颜色在所在的背景上不低于 4.5:1，Mac 上默认对比度下这些系统颜色按决定接受，不按 4.5:1 检查，
上面的 `text3` 源码检查也不管它们。
Apple 不公布 `secondaryLabel`、`tertiaryLabel` 在增强对比度下的数值（HIG 说明数值随版本变化，不要写死），所以不写进脚本，而是让系统自己给值：
两个 UI 测试 target 里的 `SystemColourContrastTests`（共用 `apps/ios/UITests/Shared/WCAGContrast.swift` 的计算，每对的比值都打印到测试日志）把这些颜色按增强对比度解析出来，
再按 alpha 叠在它们所在的背景上，要求不低于 4.5:1。iOS（CI 的 “iOS UI tests (entry)”）：浅色、深色样式加 `UITraitCollection(accessibilityContrast: .high)`，
背景取令牌 `bg`、`surface`（`design_tokens.py` 生成的 `apps/ios/UITests/Shared/BrandBackgroundTokens.swift`，两个测试 target 都编译它）和 `systemBackground`、`secondarySystemBackground`、`systemGroupedBackground`、`secondarySystemGroupedBackground`。
macOS（CI 里打开系统「增强对比度」后单独跑这个测试类，`mac-contrast-tests.sh`；普通 UI 测试跳过它）：在浅色、深色外观里解析，转成 sRGB，
背景见下。有一对不达标，测试就失败，不降低要求，改用令牌或换背景。Mac 测试里的背景是应用真正画文字的那些：令牌 `bg`、`surface`、`windowBackgroundColor`、`controlBackgroundColor`，以及表格行交替用的
`NSColor.alternatingContentBackgroundColors` 的每一种颜色；`underPageBackgroundColor` 应用里没有用到，所以不测。为了让这个排除不会过期，
`ui_contrast.py` 读 `apps/ios/Sources`：源码里出现系统背景色（Mac：`windowBackgroundColor`、`controlBackgroundColor`、`underPageBackgroundColor`、`textBackgroundColor`、
`alternatingContentBackgroundColors`；iOS：各级 `systemBackground` 和 `systemGroupedBackground`）而对应平台的 `SystemColourContrastTests.swift` 没有解析它，就失败，
所以新用一种系统背景时必须同时把它加进测试。

**三级、四级标签色不用于文字。** 增强对比度下实测，三级标签色在这些背景上不到 4.5:1，所以只用次要（Mac 上 `.secondary`、`secondaryLabel`，iOS 上 `brand.text2`），不用 `.tertiary`、`tertiaryLabel`、`.quaternary*`：

- iOS：浅色的 `tertiaryLabel` 在增强对比度下 4.09–4.46:1（令牌 `bg` 4.28、`surface` 4.46，`systemBackground` 4.46，`secondarySystemBackground` 和 `systemGroupedBackground` 4.09，`secondarySystemGroupedBackground` 4.46）。iOS 测试只断言 `secondaryLabel`，`apps/ios/Sources` 里 Mac 以外的源码不得出现这些颜色（`ui_contrast.py` 的 `check_tertiary_uses` 检查，没有豁免）。
- macOS：表格行不用三级文字。深色交替行上 `tertiaryLabelColor` 是 4.31:1（白色 α 0.498 叠在「白色 α 0.098 叠在 32,32,32」得到的灰 53.9 上），次要文字通过。Mac 测试里的配对是明确的：`secondaryLabelColor` 用在所有背景上，`tertiaryLabelColor` 只用在令牌背景、`windowBackgroundColor`、`controlBackgroundColor` 和 `alternatingContentBackgroundColors[0]` 上（例如仪表盘里缺失值的破折号）。`ui_contrast.py` 在 Mac 源码的 `Table`、`TableColumn`、`List` 内容里发现 `.tertiary`、`tertiaryLabelColor` 就失败，缺失值的破折号在表格里也用 `.secondary`。

改规则或表时一起改 `ui_contrast.py --self-test`。

### 第一层：iOS / macOS 文案本地化（`apple_strings.py`）

iOS、macOS 的界面文字用简体中文写在 Swift 里，由 SwiftUI / Foundation 到 `apps/ios/Sources/NetworkCoreApp/Resources/Localizable.xcstrings`
（App、Mac App、隧道扩展、小组件共用一份）查英文和繁体中文。工程由 XcodeGen 生成、目录手工维护，构建时不会自动抽取键，所以缺键或
没经过查找的文字会直接以简体中文显示给英文和繁体用户。CI 的 “Apple interface strings are localized” 步骤运行
`.github/scripts/apple_strings.py`，对 `apps/ios/Sources` 下每一个含中文的字符串字面量：

| 规则 | 拦什么 | 改成什么 |
|---|---|---|
| S1 缺键 | 目录里没有这条（插值按任意格式符匹配） | 在目录里加这条，en 和 zh-Hant 都写好；插值用编译器生成的格式符：Int `%lld`、UInt64 `%llu`、UInt32 `%u`、Int32 `%d`、String `%@`，语序变化时译文用 `%1$@` 这类位置参数 |
| S2 未翻译 | 目录里任何一条（用到没用到都算）缺 en / zh-Hant、状态不是 translated，或译文的格式符和键不一致 | 补译文 |
| S3 没查表 | 文字以 String 交给界面：参数声明为 String 的辅助函数、返回 String 的属性、String 状态、`Text(verbatim:)`、`joined(separator: "、")`；写在另一个字面量插值里的字面量（`"原因：\(x ?? "无记录")"`、`"\(a.joined(separator: "、")) 失败"`），插值按原样插入，不查表 | 参数和属性改成 `LocalizedStringKey` / `LocalizedStringResource` / `String.LocalizationValue`，或在赋值处写 `String(localized:)`；插值里的文字写 `String(localized:)`；列表先用 `.formatted(.list(type:))` 生成、放进局部常量再插值 |
| S4 看不出 | 检查跟不到的位置（闭包结果、没写类型的常量） | 写成查表可见的形式：`String(localized:)`、`LocalizedStringKey` 参数或属性 |

插值里的字面量同样要过 S1、S3；外层字面量是 `DATA` 或只写进日志时，里面的也跳过。
不是界面文字的中文（演示数据里的节点名、写进生成的插件文件里的文字、和中文 `TERMS.md` 匹配的正则）列在脚本的 `DATA` 里，
每条写明原因；命令行工具 `anixops` 的终端输出（`docs/macos-cli.md`）和 Siri / 快捷指令短语（属于单独的 AppShortcuts 表）不在检查范围内。
`apple_strings.py --self-test` 是检查本身的测试；`apps/ios/Tests/NetworkCoreBridgeTests/LocalizationCatalogueTests.swift`
另外确认目录每条都有 en、zh-Hant，以及经 String 显示的校验提示都有译文。

### 第二层：运行检查（截图任务里，各平台并行）

用各平台已经构建好的 App 跑无障碍检查，不另起构建，并且和截图分在并行的 job 里，不拉长 CI：桌面端用 axe（对比度、文字溢出截断、弹层与背景分层），
macOS / iOS 用 XCUITest 的 `performAccessibilityAudit`（文字被截断、动态字体，对比度见第一层 `ui_contrast.py`），Android、Windows、Linux 原生端接各自的无障碍检查。
每一页浅色、深色都查。

| 平台 | 入口 | 查什么 |
|---|---|---|
| 桌面端（Windows、Linux 共用的界面） | `UI screenshots` 工作流的 “Draw and check the screenshots”：`screenshots/render.cjs` 每画一张就调 `screenshots/audit.cjs` | axe（WCAG 2.2 A/AA，serious、critical 为 0，含对比度）；文字被截断而没有省略号、文字出了窗口；对话框、菜单、弹出列表、提示、Toast 和下面的窗口分不开（截图上测：表面与外侧 ΔL* ≥ 4，或边缘 ΔL* ≥ 6）。结果和每个弹层的测量值在产物的 `after/audit.json` |
| macOS | 阻断：“macOS UI tests and accessibility audit” job 里的 `apps/ios/UITests/NetworkCoreMac/MacAccessibilityAuditTests.swift`，对每一页跑 `performAccessibilityAudit`（见下文「macOS 无障碍审计门禁」） | 除对比度外的全部审计类型，任何一条问题都判失败；不设允许清单 |
| iOS | 阻断检查：XCUITest 的 `performAccessibilityAudit`，规则见下文「iOS 无障碍审计门禁」；对比度不在这里测像素，由第一层的 `ui_contrast.py` 按令牌计算（毛玻璃和选中态下的像素取样不可靠）。现覆盖手机的组网路径页（保留自定义路径编辑）：策略、自定义路径、添加自定义路径面板各自独立启动，共用一个审计函数，演示数据用 `-AnixOpsMesh paths -AnixOpsMeshVariant paths`；`MeshModel.refresh` 只在快照变化时才写回，页面不再每 2 秒整表重绘。另覆盖设置 › 外部工具访问的主要状态和电脑请求的确认框（`PhoneLinkAuditTests`，`phone-link-audit` 分组，演示数据 `-AnixOpsDemoPhoneLink`，登记豁免见「iOS 无障碍审计门禁」第 3 条，见 `manual-intervention.md`）。其余页面按同一规则逐步纳入 |
| Android | `android-native` job 的单元测试 `DensityTest`（Robolectric + Compose，393 × 852 dp） | 设置首屏不超过 8 个分区、16 行、两屏高（N25）；插件、解密域名、映射、重定向、Wi‑Fi 规则超过 5 条折叠，「显示全部」能展开（N26，`FoldedList`）；HTTPS 解密开关不在插件列表里（N27） |
| Windows 原生（几何） | `windows-native` job 的 “Screenshot geometry (alignment.md G1–G11)”，见下文「截图几何检查」 | alignment.md G1、G3–G9、G11；G12 文字不重叠（本仓库自有）；`ui_controls.py` 的 G13 控件不被裁掉（`ui-ux#control-reach`）、G14 同一行控件等高（`ui-ux#control-height`） |
| Linux 原生 | 截图几何检查，见下文「截图几何检查」 | alignment.md G1、G3–G9、G11；G12 文字不重叠（本仓库自有） |
| Android（几何） | `android-native` job 的 “Screenshot geometry (alignment.md G1–G11)”，见下文「截图几何检查」 | alignment.md G1、G3–G9、G11 |
| iOS（几何） | “iOS screenshots (part 1/2)” job 的 “Screenshot geometry (alignment.md G1–G11)”，见下文「截图几何检查」 | alignment.md G1、G3–G9、G11 |
| macOS（几何） | “macOS screenshots…” job 的 “Screenshot geometry (alignment.md G1–G11)”，见下文「截图几何检查」 | alignment.md G1、G3–G9、G11 |

桌面端的密度检查（`audit.cjs` 的 `density`，对应 AnixOps Design 的 N25–N27）直接读页面结构：带 `data-settings-first-screen` 的设置首屏不超过 8 个分组、16 行，
高度不超过两个参考窗口（2 × 760 px，不是当前截图的视口，因为截图有窄窗口、笔记本等不同尺寸）；带 `data-user-list`（`folded` / `expanded` / `short`）的用户自添加列表，
不是 `expanded` 时直接子行不超过 5 行，`folded` 的必须有一个可见的 `aria-expanded="false"` 按钮；列表里的 `role="switch"` 必须在某一行之内，
总开关不能混在条目当中。没有标记、但同类行超过 8 行的 `.rows` / 分组只写进 `audit.json` 的 `measures`（`unmarkedList`），不拦 CI，供找出还没折叠的列表。

截图清单要覆盖：每一页的浅色和深色、英文（更长的词会暴露截断）、窄窗口（Windows 是最小窗口尺寸 900 × 560，见 `ui-ux#window-minimum`，图名 `narrow-<页>-<主题>-<语言>`）、每种弹层（对话框、菜单、弹出列表）的浅色和深色。
新页面、新对话框加进清单时，检查自动跟上。

#### 截图几何检查（`ui_geometry.py`）

各平台在已有的截图运行里，给每张 PNG 旁边写一份同名 `.layout.json`（控件的位置、角色、字号和基线，单位是 PNG 像素），
`.github/scripts/ui_geometry.py`（Python 3 + Pillow）读图和布局，按 anixops-design `guidelines/alignment.md` 测量。
容差 1 pt（等于 `scale` 个像素）；任何一条违规都让对应的 job 失败，并输出 `::error title=G<n>::页面 控件 measured= tolerance=`，
报告在产物的 `geometry-report.json`。没有豁免表也没有行内标记。

| 规则 | 测量 |
|---|---|
| G1 | 非表单页出现 checkbox |
| G3 | 页面内容和分组到图边的距离小于边距（手机 16 pt、桌面 24 pt；平台自己画的分组表单按其内边距，Linux 为 libadwaita 的 12 pt，macOS 为系统分组 `Form` 的 20 pt） |
| G4 | 分组四角没有圆角，或分组和图一样宽 |
| G5 | 同一分组里分隔线的起点或终点不一致 |
| G6 | 上下留白相等：文字块中线与行中线偏差不超过 1 点；同类行高度不等 |
| G7 | 首行文字块距分组顶部、末行文字块距分组底部，与各行自身的上、下留白（取中位数）相差超过 1 点；内容的左右内边距（按控件边框，不按墨迹）不等 |
| G8 | 键值行左右两段文字的字号或基线不同 |
| G9 | 图标、开关、状态点的竖直中心偏离同行文字块的中线 |
| G11 | 一行里的徽标多于一个 |
| G12 | 两个可见文字的字形框相交（两个方向都超过 1 px）：字形框是文字的框按字号和基线向上扩到大写字母 / 表意文字的高度、向下扩到下伸笔画的深度，所以 `TextLineBounds="Tight"`（框只到大写字母和基线）叠在另一行上方时也会被抓到。只检查 Windows 和 Linux 的布局文件（`G12_PLATFORMS`）；没有 `fontPx` / `baselinePx` 的文字按它的框算；私有区图标字形和空标签不参与；自检各有用例 |
| G13 | 控件被裁掉或挤出可见范围（`ui-ux#control-reach`，由 `ui_controls.py` 检查，不在 `ui_geometry.py` 里）：布局文件的 `cut` 数组里有任何一项即失败，信息写明页面、控件和超出的像素数。Windows 的 `LayoutDump.cs` 在遍历时记录「可达区域」：起点是图；对话框取其可见面板（ContentDialog 模板部件 `BackgroundElement`，找不到则导出失败，不会悄悄通过）；进入不能横向滚动的 ScrollViewer（`HorizontalScrollMode` 或 `HorizontalScrollBarVisibility` 为 Disabled）时与它的框求交，能横向滚动的则解除横向限制。可见的按钮（含 ToggleButton、CheckBox、RadioButton）、开关、ComboBox、TextBox、PasswordBox、AutoSuggestBox、NumberBox、Slider 和有文字的 TextBlock，其框在水平方向超出可达区域超过 1.5 px 就记入 `cut`，不管节点列表是否收录它（节点列表只收完整落在图和滚动区内的节点，被裁掉的控件在那里是看不见的，PR 的订阅对话框正是因此没被拦下：内容 560 宽，对话框最宽 548）。Windows 的布局文件必须同时有 `cut` 和 `controls`，缺少即失败；最小窗口尺寸（`ui-ux#window-minimum`）的图（`narrow-*`，见截图几何检查一节的 Windows 行）读同一份检查 |
| G14 | 同一行的控件高度不一致（`ui-ux#control-height`，`ui_controls.py`）：布局文件的 `controls` 数组列出可见的描边按钮（`BorderThickness` 非零的 ButtonBase）、弹出菜单（ComboBox）和单行输入框（`AcceptsReturn` 为假的 TextBox、PasswordBox、AutoSuggestBox、NumberBox），带最近的父 Panel 的编号 `group`。同一 `group` 内两个控件的竖直范围相交、竖直中心相差不超过 4 px，高度相差超过 1 pt（`scale` 个像素）即失败；不同 `group` 的控件不比较（并排的控件要放在同一个 Panel 里）；非表单页里被遮盖层盖住的控件与节点一样不计入；`narrow-*` 的最小窗口图同样检查 |

文字块：首行字形顶到末行基线。顶部取文字框内第一行覆盖度达到最深像素一半的像素行（大写字母、升部、表意文字的上沿；抗锯齿的淡边不算，与 Pango 报告的字形顶一致），底部取末行的基线（`baselinePx`；没有时取墨迹下沿，不计降部）；中线为二者的平均。上下留白相等（G6）即文字块中线与行中线偏差不超过 1 点。标签里没有字母和数字的文字（表示缺失值的破折号、分隔点）是占位符：它的字形没有大写字母的高度，墨迹不能说明文字行的位置，所以按「基线上的一个大写字母」计入文字块：顶为基线上方 0.7 倍字号，底为基线（布局文件没有写 `fontPx` 和 `baselinePx` 时仍按墨迹）。
侧边栏（`navigation-sidebar`）是窗口外壳，布局文件里标 `chrome: true`，只对它的行适用 G6、G8、G9、G11，不适用 G3、G4、G5、G7。
布局和图必须对得上：有自己底色的分组、侧边栏被选中行的上下边缘，在像素里找到的位置必须与布局的框相差不超过 1 点，否则以 “layout dump misaligned” 失败（`dump-calibration`，是测量工具的错误，不是 G 规则）。
报告和日志按页列出检查的行数和分组数，行数为 0 的页一目了然。
G2、G10 由第一层的 `ui_lint.py`（U10、U11）检查，G1、G9 的静态部分由 U9、U12 检查。只有「按按钮提交的表单」页（对话框、表单 sheet）允许 checkbox，这一点由截图清单为该页声明（布局文件的 `form: true`），不是豁免。

| 平台 | 状态 |
|---|---|
| Linux 原生 | 已接入：`linux-native` job 的 “Screenshot geometry (alignment.md G1–G11)”，布局由 `apps/linux-native/src/layout_dump.rs` 写出 |
| Android | 已接入：`android-native` job 的 “Screenshot geometry (alignment.md G1–G11)”，布局由截图测试里的 `LayoutDump.kt` 从 Compose 语义树（未合并）写到 `app/build/layout-dumps/`（不进已提交的截图目录）；每张截图先在测试自己的 Activity 里组合一次写布局，再由 Roborazzi 录图，图的大小必须等于组合根的大小；检查器读已提交的 PNG 和布局，对不上由 `dump-calibration` 拦下 |
| Windows 原生 | 已接入：`windows-native` job 的 “Screenshot geometry (alignment.md G1–G11)”，在安装测试之后跑，`Test` 步骤成功才跑；UI 测试每拍一张图就通过 WM_COPYDATA 请求窗口写同名布局（`Layout/LayoutDump.cs`，遍历 XAML 可视树，换算为图的像素；窗口的客户区原点与图左上角的差由窗口自己用 `ClientToScreen` 算），`form` 由测试声明（对话框的截图只量对话框）；同一份布局还带 `cut` 和 `controls` 两个数组，由紧随其后的 “Control reach and heights” 步骤（`ui_controls.py`，G13、G14，阻断）读取，报告 `controls-report.json` 放进同一个产物；产物 `windows-native-geometry-<sha>`；每页另在主窗口最小尺寸下拍一遍（`NarrowWindowTests.cs`：组网的成员、详情、子网、路径、本机，总览、代理、规则四个标签、请求、活动、扩展，图名 `narrow-*`，浅色为主、组网成员另有深色和英文），布局文件与默认尺寸的图一起过 G1–G14（`Pictures at the window's least size` 步骤要求这些图都在，缺一个即失败），另有测试断言窗口不能被调到比最小尺寸更小（请求更小的尺寸，实际尺寸等于最小尺寸）；设置窗口不可调大小，不拍 |
| iOS | 已接入：“iOS screenshots (part N)” job（两台 macOS 各拍一半，各自跑一次）的 “Screenshot geometry (alignment.md G1–G11)”，只在截图步骤成功时跑；演示数据的调试版 App 用 `-AnixOpsGeometry <截图名>` 启动时，`UIGeometryDump.swift` 每 2 秒把当前页写成 `<截图名>.layout.json`（应用的 Documents 目录），`ios-screenshots.sh` 在截图稳定后用 `simctl get_app_container` 取出，放在同名 PNG 旁；产物 `ios-geometry-part<N>-<sha>`（含 `layouts/`）。整个导出在 `#if DEBUG` 内，由 `TunnelController.isDemo` 加启动参数触发，发布版不变 |
| macOS | 已接入：“macOS screenshots…” job 的 “Screenshot geometry (alignment.md G1–G11)”，在 UI 测试之后跑，只在截图步骤成功时跑；演示数据的调试版 App 用 `-AnixOpsGeometry <截图名>` 启动时，`MacGeometryDump.swift` 每 2 秒把当前页写成 `<截图名>.layout.json`（App 的临时目录，沙盒内在容器里），`mac-screenshots.sh` 只在页面静止后才写，并在每份布局里写入就绪文件的令牌（`readyToken`），`mac-screenshots.sh` 等到带当前令牌的布局出现才拍图，再把它放在同名 PNG 旁；产物 `mac-geometry-<sha>`（含 `layouts/`）。整个导出在 `#if DEBUG` 内，发布版不变 |

Android 的布局靠界面代码里的测试标签（`Components.kt`）：`section` 是圆角卡片本身（不含标题），`row` / `row-item` 是卡片里的一行，`separator` 是 `RowDivider`，
`switch`、`radio` 是控件本身（不是切换它的整行），`icon` 是行内图标；没有标签的节点按语义角色（Switch、Checkbox、RadioButton、Button、Image）或有文字就是 `text`。
文字节点写字号和两个基线：`baselinePx` 是末行的（文字块底边），`firstBaselinePx` 是首行的，G8 比较首行，因为折行的值与键在首行对齐。
被图边或滚动区域截断的节点不写（只有整个在图上的才能测）。懒加载列表里每项各画一块卡片（请求、节点列表）的页面没有整张卡片可标，只测其中的行。

失败时的处理：看报告里的 `measured` 和 `tolerance`，改界面而不是改检查。G3 加边距；G4 把分组放进圆角卡片；G5、G7 统一内边距和分隔线的起点；
G6、G9 让内容在行内垂直居中（文字块和图标取同一个中心）；G8 键值行用同一字号、同一基线；G1 把立即生效的设置换成原生开关；G11 去掉多余的徽标，
非状态信息改用 `label-2` 文字。规范确实不适用时先改 anixops-design 的 `alignment.md`，再改检查。

### 第三层：每日评审

每天定时由 Claude 读 main 上最新的截图矩阵，按 anixops-design 的规范和本页自查清单逐页评审机器查不出的问题
（文案和功能是否相符、信息层级、按钮层级、空状态），能确定的直接开分支修、开 PR，CI 全绿后合并；需要产品判断的汇总给维护者。
评审发现的同类问题如果能写成规则，就补进第一层或第二层，让它以后在 PR 上就被拦住。

## Linux 原生：macOS 式样

用户决定（2026-12-06，设计 v2：`desktop-native/mac-look/v2`）：Windows 和 Linux 的控件保持原生（Linux 是 GTK 4 / libadwaita 控件，键盘、AT-SPI、焦点环、高对比度的行为不变），外观用样式做成 macOS 的样子。
因此早先的「开关和其他系统控件保持平台默认外观」（alignment G2、U10 里的开关、复选框、单选、滑块部分，以及「开关保持系统绿色」）**现在只适用于 Apple 和 Android**；Windows 和 Linux 的开关、按钮、分段控件、弹出按钮、搜索框、侧栏、表格、分组表单、标题栏、状态栏按 macOS 式样绘制。
本节只管 Linux；Windows 的 ControlTemplate 写在它自己的章节里。样式只改外观：控件仍是系统控件，不自绘、不换控件类型，窗口的关闭按钮仍是 GNOME 的圆形按钮，字体仍是系统字体（Inter 只是设计图里 SF 的替身，不随应用分发），高对比度模式不加载这套样式。

### 数值和生成方式

样式写在 `design_tokens.py` 的 `gtk_style()` 里，由 `design_tokens.py` 生成进 `brand-light.css`、`brand-dark.css`（和强调色、状态色同一处；生成物不手改，CI 的 “design_tokens --check” 拦住过期的文件）。所有数值只在 `LINUX_METRICS` 一张表里，样式表、`ui_lint.py` 的 UL1 和 `ui_geometry.py` 的 L1–L3 都读它：

| 项 | 值（1x CSS px） |
|---|---|
| 开关 | 38 × 22 胶囊，旋钮 18 白色带阴影，开 = 强调色（`@accent_bg_color`，不用绿色），关 = `border_strong`，无「开 / 关」文字 |
| 按钮 | 高 24，圆角 6，内边距 12；浅色白底 + 1 px 描边 + 阴影，深色填充无描边；主操作（`suggested-action`）强调色底白字；图标按钮 28 × 28 无边框，仅标题栏两端的 |
| 分段控件 | 相连的 `ToggleButton`（`.linked`）：每段底色 `raised`，选中段白底阴影 |
| 弹出按钮 | `GtkDropDown` 按钮同上，箭头在 16 × 16 圆角 5 的强调色块里 |
| 文本框 / 搜索框 | 文本框高 24 圆角 6；搜索框高 28 的胶囊（圆角 14） |
| 侧栏 | 行高 28、行距 2、圆角 8、左右内缩 8；图标 16 单色符号图标；选中是强调色胶囊配白字白图标 |
| 侧栏底部 | 高 52，上方 1 px 分隔线：状态点、「连接」加核心状态两行、连接开关；开关的无障碍名称是「连接」，不随状态变 |
| 表格 | 行高 26、表头高 22、11 px 次要色表头、无斑马纹、行间一条分隔线、选中是圆角 6 的强调色胶囊配白字 |
| 分组表单（`boxed-list`） | 圆角 10、底色 `raised`、行高不低于 34、行分隔线左缩进 12 |
| 标题栏 | 与工具栏合一，高 52；标题 15 semibold，副标题 11 次要色（代理页的副标题是节点数）；工具栏图标按钮扁平 |
| 状态栏 | 高 24、11 px 次要色、上方 1 px 分隔线 |

与设计图的差别（取舍，不是遗漏）：强调色用 `tokens.json` 的 `primaryFill`，不另设 `#0A64DC`（强调色只在主题里设一次，U10）；设计图的 0.5 px 发丝线在 GTK 里是整像素，画成 1 px 的 `border` 令牌色；Linux 没有毛玻璃，侧栏是纯色；侧栏暂不画成内嵌圆角面板。

### 规则（阻断）

| 规则 | 拦什么 | 怎么改 |
|---|---|---|
| UL1 linux-theme（`ui_lint.py`） | 两个主题样式表缺少 `LINUX_REQUIRED_SELECTORS` 里的规则，或开关不是 38 × 22（旋钮 18、白色、开时强调色）、按钮 / 文本框不是 24、搜索框不是 28 的胶囊、侧栏行不是 28、表格行不是 26、分组表单不是圆角 10 且行不低于 34、标题栏不是 52 且 15 / 11 的标题和副标题、状态栏不是 24、连接区不是 52，或样式里写了颜色字面量 | 改 `LINUX_METRICS` 或 `gtk_style()`，运行 `design_tokens.py`；颜色只写 `@brand_*`、`@accent_*` |
| UL2 linux-visuals（`ui_lint.py`） | `window.rs` 之外出现 `CssProvider`、`load_from_string` / `load_from_data`；代码里给开关设尺寸（`switch.set_size_request(`） | 外观只来自生成的主题；要新样式就加一个类名并在 `gtk_style()` 里写规则（`anx-table`、`anx-statusbar`、`anx-connect`、`anx-table-head`、`anx-section-title`、`anx-keyvalue`） |
| L1 开关尺寸（`ui_geometry.py`） | 截图里的开关不是 38 × 22 pt | 同 UL1 |
| L2 侧栏行高 | 截图里侧栏的行不是 28 pt | 同 UL1 |
| L3 表格行高 | 截图里节点表（名为 `nodes` 的列表）的行不是 26 pt | 同 UL1 |

L1–L3 只对布局文件里写了 `"style": "macos-like"` 的截图生效（`layout_dump.rs` 写入），容差和 G 规则相同。`linux:a11y` 断言侧栏底部有且只有一个名为「连接」的开关，并且它随核心的连接和断开变化；每个可操作控件有名称的断言不变。
原有的规则一个不放宽：G1–G11（含 G3 的 12 pt 内边距、G6 的行等高和居中）、U1–U3 的颜色令牌、U10 对非主题样式表里 `switch` / `check` / `radio` / `scale` 加颜色和背景的拦截（只有生成的 `brand-*.css` 不受，因为它就是主题）、U11 的字号、对比度（`ui_contrast.py`）照常运行。

### 已落地和待做

已落地：以上全部样式；侧栏、标题栏（页名加副标题）、侧栏底部连接开关、状态栏；概览和代理页（节点表的行高、表头、选中胶囊，开关、按钮、搜索框、分组表单的样式）。
待做（后续 PR）：代理页的节点表换成带可排序列的 `GtkColumnView` 和右侧 300 宽的检查器（现在节点详情仍是对话框）；订阅放进侧栏的树（现在订阅列表仍是对话框）；侧栏「观察」分组标题。这几项都不删除现有功能和测试挂钩，落地时同步更新 `linux-native-a11y.py`。

## 规则覆盖与自查

anixops-design 的 210 条编号规则（`third_party/anixops-design/guidelines/rules.json`，由 `sync_design.py` 引入并在 CI 里校验哈希）加上本页和 `mesh-ui.md` 里带 id 的要求，都登记在 `docs/ui-rules.json`。每条规则必有归宿，不允许「没人管」：

1. **自动检查**（`checks`）：上面各层中真实存在并阻断 CI 的检查，例如 `ui_lint:U3`、`apple_strings`、`android:DensityTest`、`linux:a11y`。检查 id 登记在 `ui_rules.py` 的 `CHECKS`，每个 id 指向实现它的文件，文件不存在即失败。
2. **PR 自查**（`selfcheck`）：自动检查没覆盖的部分写成一个中文问题。改到界面代码的 PR，描述里的 `## 界面自查` 一节必须为每个自查规则写一行 `- <ID> 符合` 或 `- <ID> 不涉及`，缺一条或有「不符合」CI 即失败（独立工作流 `ui-selfcheck.yml`：描述被编辑时也会重新检查，运行时从 API 读取当前描述；规则登记检查是 CI 里独立的 `ui-rules` 任务，列入 CI summary）。清单由 `python3 .github/scripts/ui_rules.py --selfcheck-template` 生成，PR 模板里有说明。
3. **不适用或待内核**（`reason`）：面板和终端界面不在本仓库，记为 `not-applicable`；需要内核提供字段才能度量而内核尚未提供的记为 `pending-kernel`，都要写原因；L8、L15、L23 已由内核 `connection_details` 提供，改为 `selfcheck`。

CI 的 `ui_rules.py --check` 在三种情况下失败：某条规则在 `rules.json` 里有而登记表里没有；登记表引用了不存在的规则或检查；某条登记既无检查、也无自查问题、也无原因。每当一项自动检查落地，把对应规则的 `selfcheck` 换成 `checks`，自查清单随之变短。规范确实不适用时先改 anixops-design，不在这里加豁免。

## 截图对比

界面细节靠截图对比把关，不靠人记得去看。

### 合并后的截图门禁（三层 CI）

CI 分三层（详见 [release-strategy.md](release-strategy.md)）：

1. **PR 和合并队列里阻塞（`CI summary` 必需）**：各平台的编译和单元测试，Apple 的 Swift 包、iOS 运行时、“iOS and macOS Xcode build”、“iOS and macOS Release compile”（Apple 应用和功能对等清单的改动在 PR 上也须通过这些检查，其他 Apple 输入可推迟到合并队列），以及界面规则、`ui_lint`、规则覆盖、UI self-check、第三方声明等快速检查。
2. **夜间和发布验证（夜间运行（main 上 `ci.yml` 的 `workflow_dispatch`，`nightly=true`，外部定时任务每天伦敦时间 04:00 触发，不用会晚点的 GitHub `schedule`）、发布候选的 push 到 main、main 和 `release/**` 的手动触发、`release/**` 的 push）**：Apple 的 UI 测试和无障碍审计（“macOS UI tests and accessibility audit”、“iOS UI tests (entry)”和“iOS UI tests (mesh-audit)”、macOS 颜色对比度）、截图比对和几何门禁（“macOS screenshots and comparison with main”、“iOS screenshots”）。主窗口侧栏几何矩阵（“macOS sidebar geometry”）也在此层运行，四个分片都须通过。这些 job 在 PR、合并队列、main 的普通 push 和其他分支的手动运行里一律跳过（没有标签能在白天运行 macOS）；在夜间和发布验证运行里它们必须全部 `success`，`CI summary` 才通过。
3. **发布 tag**：rc 和正式 tag 都要求第 2 层的 job 在目标提交上全部成功（`release-tag.yml` 的 `require-post-merge.sh`；接受 main 的 push 运行或 main 上手动触发的完整 ci.yml 运行，夜间运行按同一规则，被“已验证”捷径跳过后置 job 的不算）。

合并后的失败：自动开一个标签为 `post-merge-failure` 的 issue，标题和正文点名自上一次这些 job 全绿以来合入的 PR（取提交标题末尾的 `(#N)` 或 `commits/<sha>/pulls`），规则是**当天修根因**：当天提交修复根因的 PR，不重跑掩盖，也不放宽断言、容差或超时。之后 main 上这些 job 全绿的运行会在 issue 里评论并关闭它。

截图确认和以前一样严格，只是读的时间变了：main 上的比对拿本次提交的截图和上一份**完整、且来自全绿 main 运行**的基线比（`post-merge-baseline` job 在整个运行全绿后才把候选截图 `mac-screenshots-candidate-<sha>` / `ios-screenshots-candidate-<sha>` 升为基线 `…-screenshots-<sha>`，红的提交不会成为基线），并读取合入 PR 的描述（`commits/<sha>/pulls`，查不到时取标题末尾的 `(#N)`；基线之后没有基线的提交，它们的 PR 描述也一并计入）。没有在 PR 描述里用 `界面变化：` 确认的变化照样失败，并触发上面的 issue。补救办法：在已合入的 PR 描述里补上这一行再重跑失败的 job（它会重新读描述），或修复根因。PR 描述里的 `界面变化：` 仍然必须写：PR 上看不到比对结果，比对在当晚的运行里读它。

- **Windows 和 Linux**：原生 CI 作业上传各自的界面截图。评审 PR 时用截图核对布局、主题和原生交互，并在 PR 里说明变化。
- **Android**：`android-native` 在 PR 内运行 `ScreenshotTest`，录图与已提交的 PNG 有差异时上传 `android-native-screenshots-<sha>`。组网编辑覆盖中文浅色与深色、英文浅色、深色窄屏及其保存被拒状态。先审阅 PNG 和布局报告，再提交确认过的基线。
- **macOS**：CI 的 “macOS screenshots and comparison with main”（UI 测试和无障碍审计在并行的 “macOS UI tests and accessibility audit”）用 “iOS and macOS Xcode build” 构建好的调试版 App、演示数据逐页截图（`.github/scripts/mac-screenshots.sh`）。这些是**合并后**（后置）检查：PR、合并队列和普通 push 不跑，夜间运行（`nightly=true` 的手动触发）和发布验证才跑（见下文「合并后的截图门禁」）。main 上全绿的运行才会把截图存成基线 `mac-screenshots-<sha>`（保留 30 天）；拿这次的截图和基线提交往前最近的一份 main 截图逐张比对（`screenshot-compare.sh`），有差异时在**合入的那个 PR 的描述**中用 `界面变化：` 声明确认的截图（PR 描述里的这一行仍然必须写，合并后的比对读的就是它），截图名加 `mac-`：

  ```
  界面变化：mac-proxies-*, mac-palette-light
  ```

  前后图和差异图在产物 `mac-screenshot-report-<sha>` 里。改完描述后重跑这个 job 即可，它会重新读描述。演示数据的时钟是固定的（请求时间、在线时长、到期日），同一份代码截多少次像素都一样。基线只认带有效 `.complete` 标记的截图：截图脚本拍完最后一张才写这个标记（含张数和文件名清单，由 `.github/scripts/screenshot-complete.sh` 写入和校验），被取消或中途失败的运行不会有，只会上传 `mac-screenshots-partial-<sha>` 供排查；比对会跳过不完整的那一份、改用更早的提交。基线比比对基准（PR 的基底，或合并队列的基底）更早时（更新的 main 提交 CI 还没出截图、或截图不完整，合并队列里没法“等 main 跑完再重跑”），脚本把基线之后、基底以前每个 main 提交对应的 PR（`commits/<sha>/pulls`，查不到时取标题末尾的 `(#N)`）也计入：这些 PR 描述里的 `界面变化：` 确认和本次的 PR 一样有效，警告里会列出计入了哪些 PR；没有任何一方确认的变化照样失败。找不到 main 的截图（过期、不完整，或这台机器截不了图）时只给警告，不让 PR 失败。新页面或新状态在 `mac-screenshots.sh` 里加一行 `shoot`。设置窗口的标签不是侧栏页面：`shoot settings light proxy "" <标签>`（`general`、`connection`、`appearance`、`notifications`、`privacy`、`advanced`，不写即通用）用启动参数 `-AnixOpsSettingsTab` 随主窗口打开设置窗口，只截设置窗口（脚本按宽度小于主窗口找到它）；截图名 `settings-light`（通用）、`settings-connection-light` 等，调试模式是 `debug-settings-light`。
- **iOS** 使用 `IOS_SHOT_PART` 分三组并行截图。每组通过 `.github/scripts/ios-screenshots.sh` 启动模拟器，用演示数据生成截图，状态栏固定为 9:41、满电。第三组包含组网编辑的浅色、深色和英文浅色截图。
  每组各自写 `.complete` 并上传 `ios-screenshots-part<N>-<sha>`。合并作业校验三组标记和总张数后写总的 `.complete`。合并产物是 `ios-screenshots-<sha>`，截图确认加 `ios-` 前缀（如 `ios-proxies-light`），报告在 `ios-screenshot-report-<sha>`。模拟器更换机型时可一次确认尺寸变化。
  - 演示滚动要收敛在布局上，不靠等待：`-AnixOpsDemoSession last-session` 把首页滚到吞吐卡时，不睡固定时长再滚一次，而是量吞吐卡在滚动视图里的位置（`LastSessionAnchorKey`），位置每变一次就重新 `scrollTo`；已经到位时再滚是空操作，上方内容（上下文行、连接卡）晚一步完成布局或改变高度时位置会变、会再滚，所以截图的偏移与 CI 模拟器的负载无关。只在调试版的演示里生效，正式版 App 从不自己滚动。
  - 吞吐图的首次填充不带动画：main 的 push 运行 47896115282 里 `ios-home-light` 在 199 次比对中翻转 1 次（1981 像素，位置是标签栏上方吞吐图的三个峰），填充渐变的边界在两次稳定渲染间相差约 1.4 倍。演示数据是确定的、截图脚本也等 3 帧相同，所以不是动画中途截到，而是 `HomeView` 先用空数据画图、`loadDemo()` 之后第一次填充（无数据到第一个采样）发生在 1 秒线性动画的事务里，负载高的虚拟机上标记和渐变在动画事务里插入后的最终状态不稳定。`ThroughputChart` 现在只在此前已有采样时才做 1 秒滑动（`hadSamples`，在 `onChange(of: samples.last?.date, initial: true)` 里更新，首次出现采样的那次渲染仍是无动画），演示的调试版（`TunnelController.isDemo`）完全关闭这个动画；减弱动态效果时仍不动画，真实 App 里之后的实时更新照旧滑动。截图比对、容差和重试都没有改。
- **macOS 截图的背景固定**：macOS 26 的侧栏和工具栏是 Liquid Glass（`CABackdropLayer`），会把窗口后面的内容（桌面壁纸、其他窗口）合成进画面，而 runner 的桌面不可控（壁纸可能是动态的或还在加载），侧栏顶部一带曾在两次运行里灰度 30 对 20 地来回变，视图树和图层树却完全相同。所以 `mac-screenshots.sh` 在启动 App 之前先起一个辅助进程 `anixops-backdrop`：每块屏幕一个无边框、不透明的纯色窗口（`NSColor(calibratedWhite: 0.5)` 的中性灰），`.normal` 层级并 `orderBack` 到最后，忽略鼠标、不抢焦点、不进 Dock，整次截图都在，退出时由脚本的 EXIT 陷阱结束；它的进程名与 App 不同，找窗口的脚本不会选到它。起不来就用 `::error::` 失败，不在没受控的桌面上拍图。启动 App 前的整屏图存在 `capture-diagnostics/desktop-before-app.png`（随截图上传，不参与比对）。这一改动让此前在旧桌面上拍的基线里，玻璃部分的色调变一次，PR 里按 `界面变化：` 确认。
- **macOS 截图期间没有自由运行的 2 秒循环在重绘玻璃**：深色网络页的截图曾间歇“did not settle”，两帧相隔约 2 秒，只在侧栏边缘一带和工具栏“⋯”玻璃胶囊上不同，随后又回到完全相同的像素。原因是演示模式里有两个 2 秒循环：`MeshModel.poll` 每次都给 `@Observable` 的快照赋值（演示数据恒定也一样），整页和工具栏跟着重新求值；`UIGeometryDump` 每 2 秒读一遍窗口并重写布局。根治办法不是加容差或重试：`MeshModel` 只在快照（状态树加能力）真的变了才赋值；截图运行（有 `-AnixOpsReadyFile`）里 `UIGeometryDump` 每个就绪令牌只写一次布局，新令牌仍会得到新的一份。
- **按窗口号拍图的第一张会让玻璃再渲染一次**：#522 之后深色网络页仍有约 17% 的次数 “did not settle”。探针（run 47759146896、47760264047、47761861046）逐帧保存后看到：变化只有 1 到 2（满分 255）的一级台阶，位置是侧栏右缘的阴影带（约 5000 个像素）和工具栏“⋯”胶囊边缘的 3 个像素，肉眼看不出；它出现在第一次 `screencapture -l` 之后几秒内（42 次启动中 36 次），之后不再出现，与鼠标（停在左上角）、焦点、屏幕上的其他窗口、应用的 2 秒循环都无关，用 `-R` 矩形截图则基本不出现。做法不是加容差或重试：走 `mac-settle-capture.py` 的图在判定之前先拍一张丢弃的图并停 5 秒（run 47763014252：24 次启动里 3 次仍有台阶，都在窗口内稳定下来）；`mac-settle-capture.py` 在帧有变化时把全部帧、变化区域 4 倍放大图和放大 24 倍的差异图存进 `capture-diagnostics`，并记录各通道最大差与像素数。
- **macOS 截图关闭降低透明度与减弱动态效果**：runner 镜像里 `com.apple.universalaccess` 的 `reduceTransparency` 和 `reduceMotion` 都是 1，但 `universalaccessd` 在开机后约 7 分钟才应用它们：之前窗口服务器按有透明度绘制，之后侧栏顶部的滚动口袋变成平坦条带、工具栏副标题变暗，视图树和图层树却完全相同，于是恰好在那一刻拍到的页面（基线或本次）出现几个像素的差异（探针 PR #510，运行 47702731231、47705463536）。使用本应用的人默认两项都关，所以 `mac-screenshots.sh` 在背景辅助进程和 App 启动之前把两项写成 `false`、重启 `cfprefsd`，并用 `NSWorkspace` 读回；30 秒内没有都变为关闭就用 `::error::` 失败，不重试。
- 比对工具（`.github/scripts/screenshot-diff/diff.cjs`）只认两个目录的 PNG，不管截图怎么来的。macOS、iOS 模拟器和真实 Windows / Linux 窗口在不同缩放下的截图，都按“同样的方法拍两遍，再交给它比”接入。

iOS 的角色来自两处：原生 `List` / `Form` 在 iOS 上是 `UICollectionView` / `UITableView`，SwiftUI 取不到单元格和卡片的框，所以 `UIGeometryDump.swift` 直接读 UIKit：每个单元格是 `row`，同一分组的单元格合起来是 `section`（分组的单元格不全在屏幕上就不写 `section`），`UISwitch` 是 `switch`。自己画的卡片、图标、徽标、页面内容和文字用修饰符 `.uiGeometry(role:name:style:)`（`UIGeometry.swift`）显式标出：`BrandCard`、`Tile` 是 `section`，`BrandIconWell` 是 `icon`，`ProtocolBadge` 是 `badge`，首页的内容列是 `page-content`（在 16 pt 边距之内）。修饰符在元素后面放一个同大小的透明探针视图，导出时才换算成窗口坐标，所以滚动后的位置也是准的；文字再用 `alignmentGuide(.firstTextBaseline)` 和 `.lastTextBaseline` 取首、末行基线（用零大小的 background / overlay 迫使 SwiftUI 去问这两个基线），字号取自 `style` 对应的系统字体，行数由基线间距除以行高得到。点换算为图的像素乘 `displayScale`；被导航栏、标签栏遮住或滚出屏幕的节点不写；只导出最上层弹出的页面（sheet 下面的页面不写）。区域变更 sheet 声明 `form`。

macOS 的角色用同一套修饰符（`UIGeometry.swift`，Mac 上的探针是 `NSView`），`MacGeometryDump.swift` 读 `NSSwitch` 作 `switch`。图是窗口本身（`screencapture -o -l`，含标题栏、不含阴影），盖着 sheet 的图（导入、添加网络、添加自定义路径）是窗口的屏幕矩形，所以图的左上角是主窗口 frame 的左上角，大小是 frame 乘 `backingScaleFactor`；视图的框经 `convertToScreen` 换算：`x = (屏幕 x − 窗口 minX) × scale`，`y = (窗口 maxY − 屏幕 maxY) × scale`，sheet 因此也落在它所依附的窗口的图上。这些盖着 sheet 的图声明 `form`，写 sheet 里的节点；命令面板盖住页面，面板图不写页面的节点。原生分组表单（`Form` 的 `.grouped`：设置窗口各页、总览、sheet 里的表单、组网和扩展的检查器）和表格（`Table`）由 SwiftUI 画，没有每个分组、每一行的视图可读，也没有可以逐个加修饰符的位置（分组和行在与 iOS 共用的代码里），所以 `MacGeometryDump.swift` 读它们背后的 `NSTableView`，规则固定：(1) 侧边栏（只按结构认：窗口最外层竖分栏的第一项里的表；不按祖先的类名认，SwiftUI 宿主视图的泛型类名嵌着整个视图类型，会把所有表都当成侧边栏；不在该分栏的后续项里时 `.sourceList` 样式的表也算）和窄于 280 pt 的表是窗口外壳，不导出；内容区的分组 `Form` / `List` 是 `SwiftUIOutlineTableView`（`NSOutlineView` 子类），和 `NSTableView` 一样读；sheet 只取可见的窗口（可见、不透明、在屏幕上，SwiftUI 留着的隐藏 sheet 窗口不算）；设置窗口的 `Form` 没有表，由 `HostingScrollView` 里的 `PlatformGroupContainer` 导出：容器本身横跨整个内容区，不是 `section`；卡片是它的 `_NSGraphicsView` 子视图（同一张卡按层重复，按框去重），每张卡一个 `section`（`form-section`），行是卡内与卡等宽的 `_FocusRingView` 框，加上焦点环没覆盖的纵向空段（每段一行），没有焦点环的卡整张是一行（`form-row`）；sheet 里的 `PlatformGroupContainer` 同样处理，sheet 的图层还包括标记所在的、可见且与主窗口相交的其他窗口；`probe` 的 `groupContainers`、`groupCards`、`groups`、`groupRows` 与 `tableSeen`、`tableSkipHidden/Sidebar/SourceList/Narrow/Empty/NoRows`、`tableInContent` 计数说明每张表为何被收或被拒，布局里的 `groupTree` 记第一张卡的子视图树供 CI 日志诊断；(2) 有表头的表是 `Table`：视口内整行都在图上的每一行写 `row`（`table-row`），不写 `section`（表是一张列表不是卡片），行高由 G6 比较；(3) 没有表头的表是分组表单：每一行的框取自 `rect(ofRow:)`，卡片的范围取自 AppKit 对这张表自己的绘制（`cacheDisplay`，不是截图）：行中线上多数采样点与表的背景色不同的行在卡片里（分组标题行只有文字，不在），相邻两行的分界线上下各一个像素都是背景色处断开成两个分组，卡片的左右边是第一行中线上第一个和最后一个连续两个与背景不同的像素，上下边是分组首行、末行中线向外第一个连续两个背景像素之前的像素；分组写 `section`（`form-section`），行写 `row`（`form-row`），行的框是表里的行框裁到卡片内；与表一样宽的一段（朴素列表）不是卡片，不写；被图或滚动区域截断的分组整个不写；(4) 行里的文字、图标、开关仍由原来的修饰符和 `NSSwitch` 标出，由“最小的更高一级节点”认作所在行的子节点；没标的文字不参与 G6 的文字块居中、G7 和 G8。导出的 `probe` 记录 `tables`、`forms`、`formCards`、`formRows`、`tableRows`、`formNoCard`（找不到卡片的表）和 `formCut`，页面没有分组时可由此判断是找不到表还是找不到卡片。已标 `section` 的自绘卡片：仪表盘卡、活动页的卡、代理 / 规则页的 `MacCard`、组网概览的首卡和卡；这些自绘页的内容边距按桌面的 24 pt。

`chart` 角色（可选，各平台通用）：自绘或 Swift Charts 的图表（吞吐曲线 `throughput-chart`、流量统计 `traffic-chart`）用 `.uiGeometry(role: .chart, name:)` 标出。图表里的网格线和基线是图表自己的内容，不是行分隔线；G5 在没有 `separator` 节点时会从像素里找横线，这一步跳过 `chart` 节点框内的像素，图表之外的分隔线仍照常比较，容差不变。自测覆盖两种情况：只有图表内的线不报 G5，图表之外起点不一致的分隔线仍报 G5。

`table` 角色（Mac）：分组卡片里的 `Table`（表头线和行线按表格自己的单元格内边距缩进，起点与卡片的行分隔线不同）由 Mac 导出标成 `table` 节点，范围是表格的滚动视图；G5 的像素扫描跳过 `table` 节点框内的像素，与 `chart` 相同，表格之外的分隔线仍照常比较，容差不变。

背景渐变处不判像素（`dump-calibration`、G4 圆角）：macOS 26 的工具栏在滚到下面的内容上画一层柔和渐变，贴着工具栏的第一张卡片的上沿落在渐变里，卡片外的颜色与卡片内一样深，像素说不出边在哪里。检查器取卡片左右两侧各 4 pt 的背景列，在被检边上下各 8 pt 内颜色不一致（色差不小于 1）就不判这一条边或这个角；这两列在卡片之外，帧放错位置不会让它们变得不一致，所以错位的导出仍然报错。下沿以卡片下方的颜色为界，不用上方渐变里的颜色。

Mac 的分组表单没有表（含有进度条等非朴素行的 `Form`，如组网概览）时由 `PlatformGroupContainer` 导出，主窗口的页面与设置窗口、sheet 同样处理；`GroupedForm`（`BrandPalette.swift`）在 macOS 上就是 `Form { }.formStyle(.grouped)`，在 iOS 上是 `List`。设置页的说明文字放在分组的 footer，不单独占一行：命令行分组的说明是 `Section` 的 `footer`，保留 `text` 标记（`hint`）。


macOS 的边距分两种，都是数据而不是页面名：主窗口里自绘的内容（`page-content`、自绘卡片）左右各 24 pt；设置窗口和 sheet 里的 `.formStyle(.grouped)` 分组表单由系统排版，它自己的内边距左右各 20 pt，这是平台的值，不是例外，也不是放宽。导出器给 `PlatformGroupContainer` 的卡片 `section` 写 `"system": "grouped-form"`，`ui_geometry.py` 的 G3 对 `containerKind` 为 `settings`、`sheet` 的分组要求左右各恰好 20 pt（同样 1 pt × scale 容差）；主窗口页面里的分组表单（`containerKind` 为 `detail`、`inspector`，`container` 是它所在的分栏：`NSSplitView` 里最近的被排列子视图，没有分栏时是所在滚动视图）由系统在分栏里排版，应用只选分栏，所以只要求左右内边距相等（容差同上），不要求具体数值；`.contentMargins(`、`.padding(` 不得直接加在 `Form` / `GroupedForm` 上（U17），对其余分组和内容仍要求 24 pt；24 pt 对系统分组和 20 pt 对主窗口内容都算违规（自检各有用例）。

系统分组里每一行的高度由行里的控件决定（弹出按钮约 38 pt、开关约 36 pt、文本框、多行说明各不相同），所以导出器按行里的内容给每个 `form-row` 命名：`form-row-<控件>-<文字行数>`，控件是 `switch`、`popup`、`segmented`、`field`、`button` 或 `text`（没有控件），文字行数是行内已标记文字的纵向带数（重叠的合并，每带取其行数）。G6 把行名算进“同一类”，同名的行仍必须等高，规则不变。焦点环没覆盖的纵向空段只有卡片内边距、里面没有任何控件或已标记节点时不算行。主窗口里的内容表（`NSOutlineView`）的宽度按它在图上画出的宽度（表和所在滚动视图的 bounds 换算到图）判断是否窄于 280 pt，`tableDiag` 记录每张表的类、框、行数和被收或被拒的原因，写在布局里供 CI 日志诊断。

Windows 的角色写在 XAML 和创建元素的代码里（`Layout/UiGeometry.cs` 的附加属性 `UiGeometry.Role`）：`page-content` 是页面内容列（在页边距之内），`section` 是圆角卡片本身（卡片自己不带内边距，内边距在行上，对应 G7），`row` 是卡片或列表里的一行（`ListViewItem` 通过共用的 `ItemContainerStyle`，侧边栏的 `NavigationViewItem` 在创建处标），`badge` 是 Mesh 的标签边框，状态点（`Ellipse`）标 `icon`；`ToggleSwitch`、`CheckBox`、`RadioButton`、按钮、`FontIcon`、有文字的 `TextBlock` 按类型就是对应角色。`NavigationView` 标 `UiGeometry.Chrome`，它的条目列表是 `chrome` 分组。文字的基线用同一段文字去掉基线下方空白后的排版高度求得，行数由 `TextPointer` 的字符矩形求得。
