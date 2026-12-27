# 人工介入事项：归档

从 [manual-intervention.md](manual-intervention.md) 移来的、只属于 1.4 之前某个版本发布本身的项目（打 tag、批准该次发布的环境、该次构建的加密问卷、该次发布的 ANX 构建等）。
这些版本已被后续版本取代。原样保留、不代勾；各节的背景说明仍在原文件的同名小节。长期有效的事项（签名密钥、出口合规、规则集、功能真机验收）不在这里。

## v0.3.0-beta.7 发布前后的人工事项

- [ ] 推送 tag `v0.3.0-beta.7`（云端会话推 tag 会被拒，维护者在本机推）。
- [ ] anx 仓库的 Cargo.lock 内核与本仓库 `Cargo.toml` 固定的内核一致后，再触发 anx 的 iOS / macOS / Windows / Linux / Android
  ANX 构建和 `publish-client.yml`。

## v1.0.4 发布前后的人工事项

- [ ] 发布流程中维护者批准 `android-release`、`apple-anx`、`anx-release`。
- [ ] TestFlight 构建页回答加密问题：使用标准算法，不在法国销售。

## v1.0.3 发布前后的人工事项

- [ ] 发布流程中维护者批准 `android-release`、`apple-anx`、`anx-release`。
- [ ] TestFlight 构建页回答加密问题：使用标准算法，不在法国销售。

## v1.0.2 发布前后的人工事项

- [ ] 发布流程中维护者批准 `android-release`、`apple-anx`、`anx-release`。
- [ ] TestFlight 构建页回答加密问题：使用标准算法，不在法国销售。

## v1.0.1 发布前后的人工事项

- [ ] anx 的 ANX 构建（含 iOS 上传 TestFlight）和 `publish-client.yml` 需要维护者批准 `apple-anx` / `anx-release`。
- [ ] TestFlight 构建页回答加密问题：使用标准算法，不在法国销售。

## v1.0.0 发布前后的人工事项

- [ ] anx 的 ANX 构建和 `publish-client.yml` 进 Environment `apple-anx` / `anx-release`，需要维护者在 Actions 页面批准。
- [ ] Linux 的 ANX 构建只能在带 WebKitGTK 的自托管 runner（标签 `9700x`）上跑，发布时需要它在线。

## v0.3.0-beta.11 发布前后的人工事项

- [ ] anx 的 ANX 构建和 `publish-client.yml` 进 Environment `apple-anx` / `anx-release`，需要维护者在 Actions 页面批准。
- [ ] Linux 的 ANX 构建只能在带 WebKitGTK 的自托管 runner（标签 `9700x`）上跑，发布时需要它在线。

## v0.3.0-beta.10 发布前后的人工事项

- [ ] anx 仓库的 Cargo.lock 内核与本仓库 `Cargo.toml` 固定的内核一致后，再触发 anx 的 ANX 构建和 `publish-client.yml`；
  这些 run 进 Environment `apple-anx` / `anx-release`，需要维护者在 Actions 页面批准。
- [ ] Linux 的 ANX 构建只能在带 WebKitGTK 的自托管 runner（标签 `9700x`）上跑，发布时需要它在线。

## v0.3.0-beta.9 发布前后的人工事项

- [ ] anx 仓库的 Cargo.lock 内核与本仓库 `Cargo.toml` 固定的内核（4870006）一致后，再触发 anx 的 ANX 构建和 `publish-client.yml`；
  这些 run 进 Environment `apple-anx` / `anx-release`，需要维护者在 Actions 页面批准。

## v0.3.0-beta.8 发布前后的人工事项

- [ ] anx 仓库的 Cargo.lock 内核与本仓库 `Cargo.toml` 固定的内核（becc3f6）一致后，再触发 anx 的 ANX 构建和 `publish-client.yml`；
  这些 run 进 Environment `apple-anx` / `anx-release`，需要维护者在 Actions 页面批准。

## 版本号（单一来源）

- [ ] 打 `v1.0.0`（或 `v1.0.0-rc.1`）之前，先在一个 PR 里运行 `python3 .github/scripts/version.py set 1.0.0`（只改上面这些字段，
  `Cargo.lock` 里恰好也是 0.3.0 的第三方包不会被改），同时把 `build.gradle.kts` 的 versionCode 升到下一个值，写好
  `docs/release-notes/v1.0.0.md`。这个 PR 的 CI 通过后再用 `release-tag.yml` 打 tag。iOS / macOS 的「关于」页会显示新版本，
  截图对比会变，PR 描述里写明「界面变化：版本号」。

## 1.2.0 发布准备

- [ ] 内核 `v0.4.0` 正式发布后，在一个 PR 里把 `Cargo.toml` 的六个内核依赖和 `Cargo.lock` 改为该 tag 指向的提交，
  并写好 `docs/release-notes/v1.2.0-rc.1.md`（预发布 tag 也要求同名版本说明）。`stable-core-pin.py` 对 `v1.2.x` 的
  beta / RC / 正式 tag 一律要求 `v0.4.0` 是已发布的正式版（非预发布、非草稿），所以内核 `v0.4.0` 先于任何 1.2.0 预发布版。
- [ ] 先用 `release-tag.yml` 打 `v1.2.0-rc.1`（或 beta）并公开发布为预发布版，再发 `v1.2.0`；`v1.2.0` 的 `versionCode`
  须高于预发布版（`version.py android-code` 检查）。
- [ ] 发布前核对 `docs/release-notes/v1.2.0.md` 与实际合入的功能一致。
