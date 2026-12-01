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

    /// `AUDIT-FOCUS` lines: the key window's first responder, the focused accessibility elements, and for each element the
    /// chain of `accessibilityParent` up to the window, with a check at every step that the parent's
    /// `accessibilityChildren` holds the child (MISMATCH when it does not).
    private static func focusLines() -> [String] {
        var lines: [String] = []
        let app = NSApplication.shared
        let key = app.keyWindow
        if let responder = key?.firstResponder {
            let role = (responder as? NSObject).flatMap { ask($0, "accessibilityRole") as? String } ?? "-"
            lines.append("AUDIT-FOCUS firstResponder=\(type(of: responder)) role=\(role)")
        } else {
            lines.append("AUDIT-FOCUS firstResponder=nil keyWindow=\(key == nil ? "nil" : "set")")
        }

        func chain(_ name: String, _ start: NSObject?) {
            guard let start else {
                lines.append("AUDIT-FOCUS \(name)=nil")
                return
            }
            lines.append("AUDIT-FOCUS \(name)=\(describe(start))")
            var current = start
            for level in 0..<40 {
                guard let parent = ask(current, "accessibilityParent") as? NSObject else {
                    lines.append("AUDIT-FOCUS \(name) level=\(level) \(short(current)) parent=nil")
                    return
                }
                let siblings = (ask(parent, "accessibilityChildren") as? [Any]) ?? []
                let contained = siblings.contains { ($0 as? NSObject) === current }
                lines.append(
                    "AUDIT-FOCUS \(name) level=\(level) child=\(describe(current)) parent=\(describe(parent)) "
                        + "parentChildren=\(siblings.count) \(contained ? "ok" : "MISMATCH")"
                )
                if parent is NSWindow || parent === app {
                    return
                }
                current = parent
            }
        }
        chain("appFocusedElement", ask(app, "accessibilityFocusedUIElement") as? NSObject)
        chain("keyWindowFocusedElement", key.flatMap { ask($0, "accessibilityFocusedUIElement") as? NSObject })
        chain("appFocusedWindow", ask(app, "accessibilityFocusedWindow") as? NSObject)
        chain("appMainWindow", app.mainWindow)
        return lines
    }

    /// The accessibility attributes that point at other elements without being a child list. The system's audit follows
    /// these too, and an element that one of them names but whose parent does not list it as a child cannot be found by
    /// walking down from the window.
    private static let relationAttributes = [
        "accessibilityTitleUIElement", "accessibilityServesAsTitleForUIElements", "accessibilityLinkedUIElements",
        "accessibilityLabelUIElements", "accessibilitySelectedChildren", "accessibilityVisibleChildren",
        "accessibilityChildrenInNavigationOrder", "accessibilityRows", "accessibilityVisibleRows",
        "accessibilitySelectedRows", "accessibilityColumns", "accessibilityVisibleColumns",
        "accessibilityColumnHeaderUIElements", "accessibilityRowHeaderUIElements", "accessibilityHeader",
        "accessibilityContents", "accessibilityTabs", "accessibilitySharedFocusElements",
    ]

    private static func walk() -> String {
        var lines: [String] = []
        var visited = 0
        var seen = Set<ObjectIdentifier>()

        func visit(_ element: NSObject, path: [String], depth: Int) {
            guard depth < 80, visited < 6000, seen.insert(ObjectIdentifier(element)).inserted else {
                return
            }
            visited += 1
            let here = path + [short(element)]
            let children = (ask(element, "accessibilityChildren") as? [Any]) ?? []
            // The elements this one names through the other relationship attributes (`AUDIT-REL`): each must have a
            // parent whose children hold it; every one is walked too.
            for name in relationAttributes {
                let value = ask(element, name)
                let referenced: [NSObject] = (value as? [Any])?.compactMap { $0 as? NSObject }
                    ?? (value as? NSObject).map { [$0] } ?? []
                for target in referenced {
                    let parent = ask(target, "accessibilityParent") as? NSObject
                    let siblings = parent.flatMap { ask($0, "accessibilityChildren") as? [Any] } ?? []
                    if parent == nil || !siblings.contains(where: { ($0 as? NSObject) === target }) {
                        lines.append(
                            "AUDIT-REL attr=\(name) referrer=\(describe(element)) ref=\(describe(target)) "
                                + "parent=\(parent.map(describe) ?? "nil") parentChildren=\(siblings.count) "
                                + "path=\(here.joined(separator: " > "))"
                        )
                    }
                    visit(target, path: here + ["rel:\(name)"], depth: depth + 1)
                }
            }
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
        lines.append(contentsOf: focusLines())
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
