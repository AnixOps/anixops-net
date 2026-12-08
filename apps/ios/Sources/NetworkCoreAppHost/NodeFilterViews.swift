import NetworkCoreBridge
import SwiftUI

/// The protocol filter of a node list (清单 P3): a menu of the protocols the list holds, each a checkmark item, and a
/// way to clear the choice. Used in iOS's list menu and in the Mac toolbar.
struct ProtocolFilterMenu: View {
    let protocols: [String]
    @Binding var selected: Set<String>

    var body: some View {
        Menu {
            Section {
                ForEach(protocols, id: \.self) { kind in
                    Toggle(
                        ProtocolBadge.spokenName(for: kind),
                        isOn: Binding(
                            get: { selected.contains(kind) },
                            set: { on in
                                if on {
                                    selected.insert(kind)
                                } else {
                                    selected.remove(kind)
                                }
                            }
                        )
                    )
                }
            }
            if !selected.isEmpty {
                Divider()
                Button("清除协议筛选") {
                    selected = []
                }
            }
        } label: {
            Label("协议", systemImage: selected.isEmpty
                ? "line.3.horizontal.decrease.circle"
                : "line.3.horizontal.decrease.circle.fill")
        }
        .disabled(protocols.isEmpty)
        .accessibilityIdentifier("proxies.protocol_filter")
    }
}
