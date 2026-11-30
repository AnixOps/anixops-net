#if os(macOS)
import AppKit
import SwiftUI

/// The system segmented control in the window-content style of the toolbar's: the selected segment is the light
/// raised one, not an accent fill. SwiftUI's `Picker(.segmented)` draws the accent fill in page content, so the Mac
/// pages use this wrapper of `NSSegmentedControl` where a segmented control sits in a page.
struct SystemSegmentedControl<Value: Hashable>: NSViewRepresentable {
    let label: String
    let items: [(value: Value, title: String)]
    @Binding var selection: Value

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    func makeNSView(context: Context) -> NSSegmentedControl {
        let control = NSSegmentedControl()
        control.segmentStyle = .texturedRounded
        control.trackingMode = .selectOne
        control.target = context.coordinator
        control.action = #selector(Coordinator.changed(_:))
        control.setContentHuggingPriority(.required, for: .horizontal)
        return control
    }

    func updateNSView(_ control: NSSegmentedControl, context: Context) {
        context.coordinator.parent = self
        if control.segmentCount != items.count {
            control.segmentCount = items.count
        }
        for (index, item) in items.enumerated() {
            if control.label(forSegment: index) != item.title {
                control.setLabel(item.title, forSegment: index)
            }
            control.setWidth(0, forSegment: index)
        }
        if let index = items.firstIndex(where: { $0.value == selection }), control.selectedSegment != index {
            control.selectedSegment = index
        }
        control.setAccessibilityLabel(label)
    }

    final class Coordinator: NSObject {
        var parent: SystemSegmentedControl

        init(_ parent: SystemSegmentedControl) {
            self.parent = parent
        }

        @objc func changed(_ sender: NSSegmentedControl) {
            let index = sender.selectedSegment
            if parent.items.indices.contains(index) {
                parent.selection = parent.items[index].value
            }
        }
    }
}
#endif
