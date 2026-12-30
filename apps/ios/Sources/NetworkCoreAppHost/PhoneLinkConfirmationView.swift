#if os(iOS)
import NetworkCoreBridge
import NetworkCorePhoneLink
import Observation
import SwiftUI
import UIKit

/// Shows the confirmations of paired computers' actions (`PhoneLinkConfirmations`) above everything else of the app.
/// It is put behind the root view once: it attaches when the view has a window scene and detaches when SwiftUI
/// removes it.
struct PhoneLinkConfirmationPresenter: UIViewRepresentable {
    let confirmations: PhoneLinkConfirmations

    func makeUIView(context: Context) -> PhoneLinkDialogProbe {
        let confirmations = confirmations
        let probe = PhoneLinkDialogProbe(level: .alert + 1) {
            guard let question = confirmations.current else {
                return nil
            }
            let answer = { (allow: Bool, forKind: Bool) in
                confirmations.answer(question.id, allow: allow, forKind: forKind)
            }
            // VoiceOver's escape gesture dismisses, which refuses.
            return AnyView(PhoneLinkDialogScreen(dismiss: { answer(false, false) }) {
                // A card of its own for each question: nothing chosen or armed carries over to the next one.
                PhoneLinkConfirmationCard(question: question, answer: answer)
                    .id(question.id)
            })
        }
        probe.attach = { confirmations.attach() }
        probe.detach = {
            // A dialog that goes away refuses.
            if let question = confirmations.current {
                confirmations.answer(question.id, allow: false)
            }
            confirmations.detach()
        }
        return probe
    }

    func updateUIView(_ uiView: PhoneLinkDialogProbe, context: Context) {}

    static func dismantleUIView(_ uiView: PhoneLinkDialogProbe, coordinator: ()) {
        uiView.stop()
    }
}

/// Shows the question of a pairing (`PhoneLinkController.pending`) while the page exists. Only its two buttons and
/// VoiceOver's escape gesture, which cancels, close it. Below the confirmation of an action.
struct PhoneLinkPairingPresenter: UIViewRepresentable {
    let link: PhoneLinkController
    let confirm: @MainActor (PhoneLinkComputer) -> Void

    func makeUIView(context: Context) -> PhoneLinkDialogProbe {
        let link = link
        let confirm = confirm
        return PhoneLinkDialogProbe(level: .alert) {
            guard let computer = link.pending else {
                return nil
            }
            let cancel = { link.cancelPairing() }
            return AnyView(PhoneLinkDialogScreen(dismiss: cancel) {
                PhoneLinkPairingCard(
                    name: computer.name,
                    fingerprint: PhoneLinkAccessView.fingerprint(computer.id),
                    pair: { confirm(computer) },
                    cancel: cancel
                )
            })
        }
    }

    func updateUIView(_ uiView: PhoneLinkDialogProbe, context: Context) {}

    static func dismantleUIView(_ uiView: PhoneLinkDialogProbe, coordinator: ()) {
        uiView.stop()
    }
}

/// A destructive action of the external tools pages that waits for its answer: the title names what goes, the
/// button repeats the verb.
struct PhoneLinkDestructiveQuestion {
    /// `<identifier>.question`, `.confirm` and `.cancel` name the dialog's elements.
    let identifier: String
    let title: Text
    let action: LocalizedStringKey
    let confirm: @MainActor () -> Void
}

/// Shows `question` while it is not nil. Only its two buttons and VoiceOver's escape gesture, which cancels, close
/// it. 取消 is the cancel action (Esc); the destructive button has no key of its own.
struct PhoneLinkDestructivePresenter: UIViewRepresentable {
    let question: PhoneLinkDestructiveQuestion?
    let cancel: @MainActor () -> Void

    func makeUIView(context: Context) -> PhoneLinkDialogProbe {
        PhoneLinkDialogProbe(level: .alert, dialog: dialog)
    }

    func updateUIView(_ uiView: PhoneLinkDialogProbe, context: Context) {
        uiView.update(dialog: dialog)
    }

    static func dismantleUIView(_ uiView: PhoneLinkDialogProbe, coordinator: ()) {
        uiView.stop()
    }

    private var dialog: @MainActor () -> AnyView? {
        let question = question
        let cancel = cancel
        return {
            guard let question else {
                return nil
            }
            return AnyView(PhoneLinkDialogScreen(dismiss: cancel) {
                PhoneLinkDestructiveCard(question: question, cancel: cancel)
            })
        }
    }
}

/// Shows a dialog of the phone link in a window of its own above the app's, so that no sheet, cover or alert of the
/// app can hide it. A cover over the view this probe is behind takes the probe off the screen without removing it, so
/// what `dialog` reads is observed here and not through SwiftUI updates.
final class PhoneLinkDialogProbe: UIView {
    /// Called once, when the probe can show a dialog, and once when it goes away.
    var attach: @MainActor () -> Void = {}
    var detach: @MainActor () -> Void = {}

    private let level: UIWindow.Level
    private var dialog: @MainActor () -> AnyView?
    private weak var scene: UIWindowScene?
    private weak var previousKey: UIWindow?
    private var overlay: UIWindow?
    private var attached = false

    init(level: UIWindow.Level, dialog: @escaping @MainActor () -> AnyView?) {
        self.level = level
        self.dialog = dialog
        super.init(frame: .zero)
        isUserInteractionEnabled = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard !attached, let found = window?.windowScene else {
            return
        }
        scene = found
        attached = true
        attach()
        observe()
    }

    /// For a dialog whose state is a view's own, which observation does not see: the view hands over a new one.
    func update(dialog: @escaping @MainActor () -> AnyView?) {
        self.dialog = dialog
        // A window is not made key in the middle of a SwiftUI update.
        Task { @MainActor [weak self] in
            self?.observe()
        }
    }

    func stop() {
        guard attached else {
            return
        }
        attached = false
        detach()
        close()
    }

    private func observe() {
        guard attached else {
            return
        }
        let content = withObservationTracking {
            dialog()
        } onChange: { [weak self] in
            // Called before the change: read the new state on the next turn.
            Task { @MainActor [weak self] in
                self?.observe()
            }
        }
        if let content {
            show(content)
        } else {
            close()
        }
    }

    private func show(_ content: AnyView) {
        guard let scene else {
            return
        }
        if let host = overlay?.rootViewController as? UIHostingController<AnyView> {
            host.rootView = content
            return
        }
        let host = UIHostingController(rootView: content)
        host.view.backgroundColor = .clear
        let shown = UIWindow(windowScene: scene)
        shown.windowLevel = level
        shown.rootViewController = host
        shown.accessibilityViewIsModal = true
        let key = scene.windows.first { $0.isKeyWindow }
        // The keyboard would cover the buttons.
        for window in scene.windows {
            window.endEditing(true)
        }
        if let key, key.windowLevel > level {
            // A dialog above keeps the keyboard.
            shown.isHidden = false
        } else {
            previousKey = key
            shown.makeKeyAndVisible()
        }
        overlay = shown
        UIAccessibility.post(notification: .screenChanged, argument: nil)
    }

    private func close() {
        guard let shown = overlay else {
            return
        }
        overlay = nil
        let wasKey = shown.isKeyWindow
        shown.isHidden = true
        if wasKey {
            previousKey?.makeKey()
        }
        UIAccessibility.post(notification: .screenChanged, argument: nil)
    }
}

/// The dimmed screen with a dialog's card. The dimmed part takes every tap and does nothing with it.
struct PhoneLinkDialogScreen<Card: View>: View {
    /// VoiceOver's escape gesture.
    let dismiss: () -> Void
    @ViewBuilder let card: () -> Card
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let brand = BrandPalette.resolve(appearance: appearance, scheme: colorScheme)
        GeometryReader { screen in
            ScrollView {
                card()
                    .frame(maxWidth: 420)
                    .padding(24)
                    .frame(maxWidth: .infinity, minHeight: screen.size.height)
            }
        }
        .background(Brand.mediaScrim.ignoresSafeArea())
        .background(BrandWindowTint())
        .environment(\.brand, brand)
        .preferredColorScheme(appearance.colorScheme)
        .accessibilityAction(.escape) {
            dismiss()
        }
    }
}

/// Confirms the computer that answered a pairing. 配对 is the primary action (Return), 取消 the cancel action (Esc).
struct PhoneLinkPairingCard: View {
    let name: String
    let fingerprint: String
    let pair: () -> Void
    let cancel: () -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("与电脑“\(name)”配对？")
                .accessibilityIdentifier("pairing.confirm.question")
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
                .fixedSize(horizontal: false, vertical: true)
                .uiGeometry(role: .text, name: "title", style: .headline)
            Text("指纹 \(fingerprint)。该电脑可按权限设置读取和操作，电脑上也须确认保存。")
                .accessibilityIdentifier("pairing.confirm.message")
                .font(.body)
                .fixedSize(horizontal: false, vertical: true)
                .uiGeometry(role: .text, name: "message", style: .body)
            VStack(spacing: 8) {
                Button {
                    pair()
                } label: {
                    Text("配对").frame(maxWidth: .infinity)
                }
                .buttonStyle(.brandPrimary)
                .keyboardShortcut(.defaultAction)
                .accessibilityIdentifier("pairing.confirm.pair")
                .uiGeometry(role: .button, name: "pairing-pair")
                Button {
                    cancel()
                } label: {
                    Text("取消").frame(maxWidth: .infinity)
                }
                .buttonStyle(.brandSecondary)
                .keyboardShortcut(.cancelAction)
                .accessibilityIdentifier("pairing.confirm.cancel")
                .uiGeometry(role: .button, name: "pairing-cancel")
            }
        }
        .phoneLinkCard(brand)
    }
}

private struct PhoneLinkDestructiveCard: View {
    let question: PhoneLinkDestructiveQuestion
    let cancel: @MainActor () -> Void
    @Environment(\.brand) private var brand

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            question.title
                .accessibilityIdentifier("\(question.identifier).question")
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
                .fixedSize(horizontal: false, vertical: true)
            VStack(spacing: 8) {
                Button(role: .destructive) {
                    question.confirm()
                } label: {
                    Text(question.action).frame(maxWidth: .infinity)
                }
                .buttonStyle(.brandDestructive)
                .accessibilityIdentifier("\(question.identifier).confirm")
                Button(role: .cancel) {
                    cancel()
                } label: {
                    Text("取消").frame(maxWidth: .infinity)
                }
                .buttonStyle(.brandSecondary)
                .keyboardShortcut(.cancelAction)
                .accessibilityIdentifier("\(question.identifier).cancel")
            }
        }
        .phoneLinkCard(brand)
    }
}

private extension View {
    /// The card of a phone link dialog.
    func phoneLinkCard(_ brand: BrandPalette) -> some View {
        foregroundStyle(brand.text)
            .padding(20)
            .background(brand.surface, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
    }
}

private struct PhoneLinkConfirmationCard: View {
    /// 允许 takes a tap only this long after a question appears, so that a tap meant for what was there before does
    /// not allow.
    private static let armDelay = Duration.seconds(1)

    let question: PhoneLinkQuestion
    let answer: (_ allow: Bool, _ forKind: Bool) -> Void
    @Environment(\.brand) private var brand
    @State private var forKind = false
    @State private var armed = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("允许电脑“\(question.computerName)”执行此操作？")
                .accessibilityIdentifier("computer.confirm.question")
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
            // The names come from the computer and can be long: wrap them whole at every text size.
            action
                .accessibilityIdentifier("computer.confirm.action")
                .font(.body)
                .fixedSize(horizontal: false, vertical: true)
            Toggle("15 分钟内允许此类操作", isOn: $forKind)
                .accessibilityIdentifier("computer.confirm.grant")
            Text("60 秒内未选择视为拒绝。")
                .font(.footnote)
                .foregroundStyle(brand.text2)
            VStack(spacing: 8) {
                Button {
                    answer(true, forKind)
                } label: {
                    Text("允许").frame(maxWidth: .infinity)
                }
                .buttonStyle(.brandPrimary)
                .disabled(!armed)
                .accessibilityIdentifier("computer.confirm.allow")
                Button {
                    answer(false, false)
                } label: {
                    Text("不允许").frame(maxWidth: .infinity)
                }
                .buttonStyle(.brandSecondary)
                .keyboardShortcut(.cancelAction)
                .accessibilityIdentifier("computer.confirm.deny")
            }
        }
        .phoneLinkCard(brand)
        .task {
            try? await Task.sleep(for: Self.armDelay)
            if !Task.isCancelled {
                armed = true
            }
        }
    }

    /// What the computer asks for. A name it sent is shown as it is.
    private var action: Text {
        switch question.action {
        case .connect:
            return Text("连接到当前节点")
        case .disconnect:
            return Text("断开连接")
        case let .setMode(mode):
            return Text("切换到“\(ProxyModeText.title(mode))”模式")
        case let .selectNode(node, group?):
            return Text("切换到订阅“\(group)”的节点“\(node)”")
        case let .selectNode(node, nil):
            return Text("切换到节点“\(node)”")
        case .testNodeDelays:
            return Text("对全部节点测速")
        case .setCapture(true):
            return Text("开始抓包")
        case .setCapture(false):
            return Text("停止抓包")
        case .clearCapture:
            return Text("清空抓包")
        case let .closeConnection(id):
            return Text("关闭连接 #\(String(id))")
        }
    }
}
#endif
