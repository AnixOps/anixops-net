import AppKit
import SwiftUI

#if DEBUG
/// The accessibility audit reports "Parent/Child mismatch" with no element for some elements. This walks the app's
/// accessibility tree the way the system does (from the application through windows, sheets and the views and nodes
/// below them, by `accessibilityChildren`) and writes every child whose `accessibilityParent` is not the element it was
/// reached from, with the role, identifier, label and frame of both and the path, to the file named by
/// `-AnixOpsAXWalkFile <path>` every two seconds. `MacAccessibilityAuditTests` passes the argument and prints the
/// file as `AUDIT-PARENT` lines. Compiled out of Release.
@MainActor
enum MacAccessibilityWalker {
    private static var timer: Timer?

    static var path: String? {
        UserDefaults.standard.string(forKey: "AnixOpsAXWalkFile")
    }

    static func start() {
        guard let path, timer == nil else {
            return
        }
        timer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { _ in
            MainActor.assumeIsolated {
                try? walk().write(toFile: path, atomically: true, encoding: .utf8)
            }
        }
    }

    /// Asks an accessibility object a question by selector: SwiftUI's nodes and AppKit's views both answer the
    /// NSAccessibility selectors, and a selector needs no protocol cast.
    private static func ask(_ object: NSObject, _ name: String) -> Any? {
        let selector = NSSelectorFromString(name)
        guard object.responds(to: selector) else {
            return nil
        }
        return object.perform(selector)?.takeUnretainedValue()
    }

    private static func describe(_ object: NSObject) -> String {
        let role = (ask(object, "accessibilityRole") as? String) ?? "-"
        let identifier = (ask(object, "accessibilityIdentifier") as? String) ?? ""
        let label = (ask(object, "accessibilityLabel") as? String) ?? ""
        var frame = "-"
        if object.responds(to: NSSelectorFromString("accessibilityFrame")),
           let value = object.value(forKey: "accessibilityFrame") as? NSValue {
            frame = NSStringFromRect(value.rectValue)
        }
        return "\(type(of: object))[\(role) id='\(identifier)' label='\(label)' frame=\(frame)]"
    }

    private static func short(_ object: NSObject) -> String {
        let role = (ask(object, "accessibilityRole") as? String) ?? "-"
        let identifier = (ask(object, "accessibilityIdentifier") as? String) ?? ""
        return identifier.isEmpty ? "\(type(of: object))/\(role)" : "\(type(of: object))/\(role)#\(identifier)"
    }

    private static func walk() -> String {
        var lines: [String] = []
        var visited = 0

        func visit(_ element: NSObject, path: [String], depth: Int) {
            guard depth < 80, visited < 6000 else {
                return
            }
            visited += 1
            let here = path + [short(element)]
            let children = (ask(element, "accessibilityChildren") as? [Any]) ?? []
            for child in children {
                guard let childObject = child as? NSObject else {
                    continue
                }
                let parent = ask(childObject, "accessibilityParent") as? NSObject
                if parent !== element {
                    lines.append(
                        "child=\(describe(childObject)) declaredParent=\(parent.map(describe) ?? "nil") "
                            + "reachedFrom=\(describe(element)) path=\(here.joined(separator: " > "))"
                    )
                }
                visit(childObject, path: here, depth: depth + 1)
            }
        }

        visit(NSApplication.shared, path: [], depth: 0)
        lines.append("visited=\(visited) windows=\(NSApplication.shared.windows.count)")
        return lines.joined(separator: "\n")
    }
}

extension View {
    /// Starts `MacAccessibilityWalker` with `-AnixOpsAXWalkFile <path>`; a no-op without it.
    func accessibilityWalk() -> some View {
        task {
            MacAccessibilityWalker.start()
        }
    }
}
#else
extension View {
    func accessibilityWalk() -> some View {
        self
    }
}
#endif
