import ApplicationServices
import XCTest

/// The accessibility audit sees the app the way the system's AXUIElement API does, so this walks the app through that
/// API from the test process (the runner has the accessibility permission XCUI needs): the application, its windows, its
/// menu bar and status items, and everything below them. For every element reached through a parent's `AXChildren` it
/// checks that the element's `AXParent` is that parent, and prints each element where it is not as an `AUDIT-AXPARENT`
/// line with both sides' role, subrole, title, description, identifier, enabled and frame, and their paths. It also lists
/// what the windows' toolbars hold as `AUDIT-AXTOOLBAR`, to compare pages that pass with pages that fail.
enum AXConsistencyWalker {
    static func run(pid: pid_t, page: String) -> [String] {
        let application = AXUIElementCreateApplication(pid)
        var lines: [String] = []
        var visited = 0

        // The first read of the application itself: when the system refuses it (no accessibility permission), the error
        // number is printed once and nothing else is walked.
        var probe: CFTypeRef?
        let probeError = AXUIElementCopyAttributeValue(application, "AXChildren" as CFString, &probe)
        if probeError != .success {
            return ["AUDIT-AXERROR page=\(page) code=\(probeError.rawValue)"]
        }

        func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
            var value: CFTypeRef?
            return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
        }
        func asElement(_ value: CFTypeRef?) -> AXUIElement? {
            guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
                return nil
            }
            return (value as! AXUIElement)
        }
        func elements(_ element: AXUIElement, _ name: String) -> [AXUIElement] {
            (attribute(element, name) as? [AXUIElement]) ?? []
        }
        func text(_ element: AXUIElement, _ name: String) -> String {
            (attribute(element, name) as? String) ?? ""
        }
        func describe(_ element: AXUIElement) -> String {
            var frame = "-"
            if let value = attribute(element, "AXFrame"), CFGetTypeID(value) == AXValueGetTypeID() {
                var rect = CGRect.zero
                if AXValueGetValue(value as! AXValue, .cgRect, &rect) {
                    frame = "\(rect)"
                }
            }
            let enabled = (attribute(element, "AXEnabled") as? Bool).map { $0 ? "yes" : "no" } ?? "-"
            return "role=\(text(element, "AXRole")) subrole=\(text(element, "AXSubrole")) title='\(text(element, "AXTitle"))' "
                + "description='\(text(element, "AXDescription"))' identifier='\(text(element, "AXIdentifier"))' "
                + "enabled=\(enabled) frame=\(frame)"
        }
        func step(_ element: AXUIElement) -> String {
            let title = text(element, "AXTitle")
            let identifier = text(element, "AXIdentifier")
            let role = text(element, "AXRole")
            return role + (identifier.isEmpty ? (title.isEmpty ? "" : "[\(title)]") : "#\(identifier)")
        }

        func visit(_ node: AXUIElement, path: [String], depth: Int, inToolbar: Bool) {
            guard depth < 60, visited < 5000 else {
                return
            }
            visited += 1
            let here = path + [step(node)]
            let toolbar = inToolbar || text(node, "AXRole") == "AXToolbar"
            for child in elements(node, "AXChildren") {
                let parent = asElement(attribute(child, "AXParent"))
                if parent == nil || !CFEqual(parent, node) {
                    lines.append(
                        "AUDIT-AXPARENT page=\(page) child={\(describe(child))} "
                            + "declaredParent={\(parent.map(describe) ?? "nil")} reachedFrom={\(describe(node))} "
                            + "path=\(here.joined(separator: " > "))"
                    )
                }
                if toolbar {
                    lines.append("AUDIT-AXTOOLBAR page=\(page) depth=\(depth) {\(describe(child))}")
                }
                visit(child, path: here, depth: depth + 1, inToolbar: toolbar)
            }
        }

        // The application's own lists: its children, windows, menu bar and status items. Each must name the application
        // as its parent, and each is walked.
        for name in ["AXChildren", "AXWindows"] {
            for root in elements(application, name) {
                let parent = asElement(attribute(root, "AXParent"))
                if parent == nil || !CFEqual(parent, application) {
                    lines.append(
                        "AUDIT-AXPARENT page=\(page) child={\(describe(root))} "
                            + "declaredParent={\(parent.map(describe) ?? "nil")} reachedFrom=application(\(name)) path=application"
                    )
                }
            }
        }
        var roots = elements(application, "AXChildren") + elements(application, "AXWindows")
        for name in ["AXMenuBar", "AXExtrasMenuBar"] {
            if let bar = asElement(attribute(application, name)) {
                roots.append(bar)
            }
        }
        var seen: [AXUIElement] = []
        for root in roots where !seen.contains(where: { CFEqual($0, root) }) {
            seen.append(root)
            visit(root, path: ["application"], depth: 1, inToolbar: false)
        }
        lines.append("AUDIT-AXTREE page=\(page) roots=\(seen.count) visited=\(visited)")
        return lines
    }
}
