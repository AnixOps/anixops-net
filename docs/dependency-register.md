# 第三方依赖登记

本文登记本仓库直接声明的第三方依赖（间接依赖由包管理器解析，Rust 的许可证与安全公告由 `cargo-deny` 作业检查，见 `deny.toml`）。检查脚本 `.github/scripts/check-dependency-register.py`（`changes` 作业）读取下列清单声明的依赖，缺行即失败：

- Rust：各 `Cargo.toml`（含 `[workspace.dependencies]`、`dev-dependencies`、`target.*` 表），内核 crate 与路径 crate 除外。
- Gradle：`gradle/libs.versions.toml` 的 `libraries` 与 `plugins`，以及 `*.gradle.kts` 里直接写出的坐标与插件 id。
- NuGet：`*.csproj`、`*.props` 的 `PackageReference`。
- Swift：`Package.swift` 的 `.package(url:)`、`project.yml` 的 `packages` 下的 `url`、`project.pbxproj` 的 `repositoryURL`。
- npm：`package.json` 的依赖表。

## 新增依赖

新增直接依赖须在同一个 PR 里在下表补一行：生态、名称（Rust 为包名，Gradle 为 `group:artifact` 或插件 id，NuGet 为包名）、使用方（模块路径）、许可证（SPDX 表达式，须与 `about.toml`、`deny.toml` 的允许范围一致）、引入理由（为什么需要它、为什么不用已有依赖或标准库）。新依赖的许可证不得写「待补」。「理由」为「既有依赖（2026-12-09 前引入）」的行是检查启用前已有的依赖，许可证可暂写「待补」，补全后改为实际值。依赖移除时删除对应行（仅残留行只给出警告）。

## 登记表

| 生态 | 名称 | 使用方 | 许可证 | 理由 |
| --- | --- | --- | --- | --- |
| cargo | argon2 | crates/client-sync | MIT OR Apache-2.0 | 同步密码到包装密钥的 Argon2id 派生（RustCrypto）；已有依赖与标准库没有内存困难的口令派生 |
| cargo | base64 | crates/client-core, crates/client-mcp, crates/client-mesh-device, crates/client-sync-ffi, crates/desktop-mitm, crates/phone-link-ffi | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | chacha20poly1305 | crates/client-sync, crates/client-sync-ffi | Apache-2.0 OR MIT | XChaCha20-Poly1305 认证加密（RustCrypto）：192 位随机 nonce 可每次写入随机生成；`ring` 只有 96 位 nonce 的版本 |
| cargo | getrandom | crates/client-core, crates/client-sync, crates/client-sync-ffi | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | gtk4 | apps/linux-native | MIT | 既有依赖（2026-12-09 前引入） |
| cargo | jni | apps/android-native/rust | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | libadwaita | apps/linux-native | MIT | 既有依赖（2026-12-09 前引入） |
| cargo | libc | apps/linux-daemon, crates/client-core, crates/client-ipc, crates/desktop-mitm, crates/subnet-scan | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | qrcode | crates/client-mcp, crates/desktop-mitm | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入）；`anixops-mcp pair` 在终端显示配对二维码（不启用图像特性） |
| cargo | quick-xml | crates/client-sync-webdav | MIT | 解析 WebDAV `PROPFIND` 的 XML 应答：流式、不展开实体、无递归；标准库没有 XML 解析器，0.41 起修复了已知的拒绝服务公告 |
| cargo | rcgen | crates/client-mcp, crates/client-sync-webdav, crates/desktop-mitm | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | relm4 | apps/linux-native | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | reqwest | crates/client-core, crates/client-sync-webdav, crates/desktop-mitm | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | ring | crates/anx-license, crates/client-mcp, crates/desktop-mitm | Apache-2.0 AND ISC | 既有依赖（2026-12-09 前引入） |
| cargo | rquickjs-sys | apps/android-native/rust | MIT | 既有依赖（2026-12-09 前引入） |
| cargo | rustls | crates/client-mcp, crates/client-sync-webdav | Apache-2.0 OR ISC OR MIT | 手机与电脑之间 MCP 通道的 TLS 1.3（docs/mcp-mobile.md）；多端同步筛选可用的系统根证书并识别证书错误；已随 reqwest 间接引入 |
| cargo | rustls-native-certs | crates/client-sync-webdav | Apache-2.0 OR ISC OR MIT | 读取系统信任库，让用户或组织安装的根证书可用于 WebDAV；`reqwest` 的对应 feature 会经 feature 合并改变其他客户端的信任范围，所以直接使用 |
| cargo | serde | crates/app-log, crates/app-notifications, crates/client-cli 等 16 处 | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | serde_json | apps/android-native/rust, apps/linux-daemon, apps/linux-native 等 22 处 | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | sha2 | crates/client-health, crates/client-sync | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | unicode-normalization | crates/client-sync | (MIT OR Apache-2.0) AND Unicode-3.0 | 同步密码的 NFC 归一化，各端输入法组合方式不同也派生出同一密钥；标准库不提供 Unicode 归一化 |
| cargo | url | crates/client-view, crates/client-mesh-device | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | windows-sys | apps/windows-service, crates/client-cli, crates/client-core 等 7 处 | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | x509-parser | crates/desktop-mitm | MIT OR Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| cargo | zeroize | crates/client-sync, crates/client-sync-ffi, crates/client-sync-webdav | Apache-2.0 OR MIT | 释放时清零数据密钥、派生密钥与解密出的明文 |
| gradle | androidx.activity:activity-compose | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.camera:camera-camera2 | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.camera:camera-lifecycle | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.camera:camera-view | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose.material3:material3 | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose.material3:material3-adaptive-navigation-suite | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose.material:material-icons-core | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose.ui:ui | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose.ui:ui-test-junit4 | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose.ui:ui-test-junit4-accessibility | apps/android-native | Apache-2.0 | 仅仪器测试：在模拟器上对界面跑无障碍审计（`enableAccessibilityChecks()`，Google Accessibility Test Framework）；`ui-test-junit4` 不含审计，版本随 Compose BOM |
| gradle | androidx.compose.ui:ui-test-manifest | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose.ui:ui-tooling | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose.ui:ui-tooling-preview | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.compose:compose-bom | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.core:core-ktx | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.lifecycle:lifecycle-runtime-compose | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.lifecycle:lifecycle-viewmodel-compose | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.test.ext:junit | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | androidx.test:runner | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | com.android.application | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | com.android.library | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | com.google.zxing:core | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | io.github.takahirom.roborazzi | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | io.github.takahirom.roborazzi:roborazzi | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | io.github.takahirom.roborazzi:roborazzi-compose | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | junit:junit | apps/android-native | EPL-1.0 | 既有依赖（2026-12-09 前引入） |
| gradle | org.jetbrains.kotlin.android | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | org.jetbrains.kotlin.plugin.compose | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | org.jetbrains.kotlin.plugin.serialization | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | org.jetbrains.kotlinx:kotlinx-coroutines-android | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | org.jetbrains.kotlinx:kotlinx-coroutines-test | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | org.jetbrains.kotlinx:kotlinx-serialization-json | apps/android-native | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| gradle | org.robolectric:robolectric | apps/android-native | MIT | 既有依赖（2026-12-09 前引入） |
| nuget | Microsoft.NET.Test.Sdk | apps/windows-native/tests/AnixOps.Net.App.UiTests, apps/windows-native/tests/AnixOps.Net.Ipc.Tests, apps/windows-native/tests/AnixOps.Net.Presentation.Tests, apps/windows-native/tests/AnixOps.Net.Session.Tests | MIT | 既有依赖（2026-12-09 前引入） |
| nuget | Microsoft.WindowsAppSDK | apps/windows-native/src/AnixOps.Net.App | LicenseRef-Microsoft-Software-License（微软专有许可条款，随包附带） | 既有依赖（2026-12-09 前引入） |
| nuget | System.Management | apps/windows-native/tests/AnixOps.Net.App.UiTests | MIT | 既有依赖（2026-12-09 前引入） |
| nuget | xunit | apps/windows-native/tests/AnixOps.Net.App.UiTests, apps/windows-native/tests/AnixOps.Net.Ipc.Tests, apps/windows-native/tests/AnixOps.Net.Presentation.Tests, apps/windows-native/tests/AnixOps.Net.Session.Tests | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
| nuget | xunit.runner.visualstudio | apps/windows-native/tests/AnixOps.Net.App.UiTests, apps/windows-native/tests/AnixOps.Net.Ipc.Tests, apps/windows-native/tests/AnixOps.Net.Presentation.Tests, apps/windows-native/tests/AnixOps.Net.Session.Tests | Apache-2.0 | 既有依赖（2026-12-09 前引入） |
