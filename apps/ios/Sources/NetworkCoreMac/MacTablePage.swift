import SwiftUI

// Pieces the table pages of the main window share (AnixOps Design `guidelines/macos-structure.md`): the inspector
// that gives way first when the window narrows (X4, X10), its toolbar toggle and menu command, and the bottom
// status bar (X8).

/// The narrowest content area that still shows the inspector: a table keeps 480 pt of its own (density N9), the
/// inspector its 260 pt minimum. Below it the inspector closes and its toolbar button is disabled.
enum MacInspectorLayout {
    static let minimumContentWidth: CGFloat = 740
}

extension View {
    /// The page's inspector (X4): 260 / 300 / 420 pt wide, closed while the content area is too narrow for it (X10).
    /// `isPresented` is the reader's choice; `fits` is set from the width this view is given, for the toggle.
    func macInspector<Inspector: View>(
        isPresented: Binding<Bool>,
        fits: Binding<Bool>,
        @ViewBuilder content: @escaping () -> Inspector
    ) -> some View {
        inspector(isPresented: Binding(
            get: { isPresented.wrappedValue && fits.wrappedValue },
            set: { isPresented.wrappedValue = $0 }
        )) {
            content()
                .inspectorColumnWidth(min: 260, ideal: 300, max: 420)
                .accessibilityElement(children: .contain)
                .accessibilityLabel("检查器")
        }
        // Measured outside the inspector, so opening it does not change what is measured.
        .background {
            GeometryReader { proxy in
                Color.clear
                    .onChange(of: proxy.size.width, initial: true) { _, width in
                        fits.wrappedValue = width >= MacInspectorLayout.minimumContentWidth
                    }
            }
        }
    }

    /// Offers the inspector's toggle to the menu bar (显示详情 / 隐藏详情, ⌥⌘I) while the page is on screen.
    func macDetailsCommand(shown: Binding<Bool>) -> some View {
        focusedSceneValue(
            \.requestListCommands,
            RequestListCommands(
                paused: false,
                showsDetails: shown.wrappedValue,
                togglePause: nil,
                toggleDetails: { shown.wrappedValue.toggle() }
            )
        )
    }
}

/// What a table page offers to the menu bar while it is on screen (X12): each toolbar action has a command of the same
/// name. nil where the page has no such action.
struct MacPageCommands {
    var testLatency: (() -> Void)?
    /// 选择最快节点: tests the subscription's nodes, then switches to the fastest.
    var pickFastest: (() -> Void)?
    var updateSubscription: (() -> Void)?
    var editRules: (() -> Void)?
    var lookUpExitIP: (() -> Void)?
    var importPlugin: (() -> Void)?
    var addMapping: (() -> Void)?
    /// 恢复默认列 of the page's table (density N17).
    var resetColumns: (() -> Void)?
    /// 恢复订阅顺序: clears the table's sort, back to the subscription's own order.
    var restoreOrder: (() -> Void)?
}

private struct MacPageCommandsKey: FocusedValueKey {
    typealias Value = MacPageCommands
}

extension FocusedValues {
    var macPageCommands: MacPageCommands? {
        get { self[MacPageCommandsKey.self] }
        set { self[MacPageCommandsKey.self] = newValue }
    }
}

/// The toolbar's inspector toggle.
struct MacInspectorToggle: View {
    @Binding var shown: Bool
    let fits: Bool

    var body: some View {
        Button {
            shown.toggle()
        } label: {
            Label(
                shown ? LocalizedStringKey("隐藏详情") : LocalizedStringKey("显示详情"),
                systemImage: "sidebar.trailing"
            )
        }
        .help(shown ? Text("隐藏详情") : Text("显示详情"))
        .disabled(!fits)
        .accessibilityIdentifier("inspector-toggle")
    }
}

/// The strip under a table (X8): the selection count and totals, 28 pt high, in `.footnote`; it holds no buttons.
struct MacStatusBar<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        VStack(spacing: 0) {
            Divider()
            HStack(spacing: 6) {
                content
            }
            .font(.footnote)
            .foregroundStyle(.secondary)
            .padding(.horizontal, 12)
            .frame(height: 28)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(.bar)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("状态栏")
        .accessibilityIdentifier("status-bar")
    }
}
