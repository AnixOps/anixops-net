#if os(iOS)
import NetworkCoreBridge
import NetworkCorePhoneLink
import Observation
import SwiftUI
import UIKit

/// Shows the confirmations of paired computers' actions (`PhoneLinkConfirmations`) in a window of their own above the
/// app's, so that no sheet, cover or alert of the app can hide one. It is put behind the root view once: it attaches
/// when the view has a window scene and detaches when SwiftUI removes it. A cover over the root view takes this view
/// off the screen without removing it, so the questions are observed here and not through SwiftUI updates.
struct PhoneLinkConfirmationPresenter: UIViewRepresentable {
    let confirmations: PhoneLinkConfirmations

    func makeUIView(context: Context) -> Probe {
        Probe(confirmations: confirmations)
    }

    func updateUIView(_ uiView: Probe, context: Context) {}

    static func dismantleUIView(_ uiView: Probe, coordinator: ()) {
        uiView.stop()
    }

    final class Probe: UIView {
        private let confirmations: PhoneLinkConfirmations
        private weak var scene: UIWindowScene?
        private weak var previousKey: UIWindow?
        private var overlay: UIWindow?
        private var attached = false

        init(confirmations: PhoneLinkConfirmations) {
            self.confirmations = confirmations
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
            confirmations.attach()
            observe()
        }

        func stop() {
            guard attached else {
                return
            }
            attached = false
            // A dialog that goes away refuses.
            if let question = confirmations.current {
                confirmations.answer(question.id, allow: false)
            }
            close()
            confirmations.detach()
        }

        private func observe() {
            guard attached else {
                return
            }
            let question = withObservationTracking {
                confirmations.current
            } onChange: { [weak self] in
                // Called before the change: read the new question on the next turn.
                Task { @MainActor [weak self] in
                    self?.observe()
                }
            }
            if let question {
                show(question)
            } else {
                close()
            }
        }

        private func show(_ question: PhoneLinkQuestion) {
            guard let scene else {
                return
            }
            let confirmations = confirmations
            let content = PhoneLinkConfirmationScreen(question: question) { allow, forKind in
                confirmations.answer(question.id, allow: allow, forKind: forKind)
            }
            if let host = overlay?.rootViewController as? UIHostingController<PhoneLinkConfirmationScreen> {
                host.rootView = content
                return
            }
            let host = UIHostingController(rootView: content)
            host.view.backgroundColor = .clear
            let shown = UIWindow(windowScene: scene)
            shown.windowLevel = .alert + 1
            shown.rootViewController = host
            shown.accessibilityViewIsModal = true
            previousKey = scene.windows.first { $0.isKeyWindow }
            // The keyboard would cover the buttons.
            for window in scene.windows {
                window.endEditing(true)
            }
            shown.makeKeyAndVisible()
            overlay = shown
            UIAccessibility.post(notification: .screenChanged, argument: nil)
        }

        private func close() {
            guard let shown = overlay else {
                return
            }
            overlay = nil
            shown.isHidden = true
            previousKey?.makeKey()
            UIAccessibility.post(notification: .screenChanged, argument: nil)
        }
    }
}

/// The dimmed screen with the question's card. The dimmed part takes every tap and does nothing with it.
struct PhoneLinkConfirmationScreen: View {
    let question: PhoneLinkQuestion
    let answer: (_ allow: Bool, _ forKind: Bool) -> Void
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let brand = BrandPalette.resolve(appearance: appearance, scheme: colorScheme)
        GeometryReader { screen in
            ScrollView {
                // A card of its own for each question: nothing chosen or armed carries over to the next one.
                PhoneLinkConfirmationCard(question: question, answer: answer)
                    .id(question.id)
                    .frame(maxWidth: 420)
                    .padding(24)
                    .frame(maxWidth: .infinity, minHeight: screen.size.height)
            }
        }
        .background(Brand.mediaScrim.ignoresSafeArea())
        .background(BrandWindowTint())
        .environment(\.brand, brand)
        .preferredColorScheme(appearance.colorScheme)
        // VoiceOver's escape gesture dismisses, which refuses.
        .accessibilityAction(.escape) {
            answer(false, false)
        }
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
        .foregroundStyle(brand.text)
        .padding(20)
        .background(brand.surface, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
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
