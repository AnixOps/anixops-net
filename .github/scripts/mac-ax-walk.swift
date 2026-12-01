// An accessibility walker that runs outside the test runner (CI starts it from the step's shell, before xcodebuild
// test), to see the app the way the accessibility audit does: through the system's AXUIElement API, from a process
// that may hold the accessibility permission the xctest runner lacks. It never changes any permission; it only uses
// the one it has. Built in CI with `swiftc -O mac-ax-walk.swift -o mac-ax-walk`.
//
// Protocol (directory /tmp/anixops-ax): the UI test writes `request-<n>` holding the page name on the first line and
// the app's pid on the second, and waits for `done-<n>`. For each request this walks the app: every element reached
// through a parent's AXChildren must name that parent as its AXParent, and every element's AXParent must list it among
// its AXChildren. Each violation is printed as an `AUDIT-OOP` line. The first line printed is `AUDIT-OOP trusted=…`.
import ApplicationServices
import Foundation

setvbuf(stdout, nil, _IOLBF, 0)
let directory = "/tmp/anixops-ax"
try? FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
print("AUDIT-OOP trusted=\(AXIsProcessTrusted())")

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
    return "role=\(text(element, "AXRole")) subrole=\(text(element, "AXSubrole")) title='\(text(element, "AXTitle"))' "
        + "description='\(text(element, "AXDescription"))' identifier='\(text(element, "AXIdentifier"))' frame=\(frame)"
}

func step(_ element: AXUIElement) -> String {
    let identifier = text(element, "AXIdentifier")
    let title = text(element, "AXTitle")
    let role = text(element, "AXRole")
    return role + (identifier.isEmpty ? (title.isEmpty ? "" : "[\(title)]") : "#\(identifier)")
}

func walk(pid: pid_t, page: String) {
    let application = AXUIElementCreateApplication(pid)
    var visited = 0
    var violations = 0
    var seen: [AXUIElement] = []

    func visit(_ node: AXUIElement, path: [String], depth: Int) {
        guard depth < 60, visited < 8000 else {
            return
        }
        visited += 1
        let here = path + [step(node)]
        for child in elements(node, "AXChildren") {
            let parent = asElement(attribute(child, "AXParent"))
            if parent == nil || !CFEqual(parent, node) {
                violations += 1
                print("AUDIT-OOP page=\(page) kind=child-parent child={\(describe(child))} "
                    + "declaredParent={\(parent.map(describe) ?? "nil")} reachedFrom={\(describe(node))} "
                    + "path=\(here.joined(separator: " > "))")
            }
            visit(child, path: here, depth: depth + 1)
        }
        // The other direction: the parent the element names must list the element.
        if let parent = asElement(attribute(node, "AXParent")) {
            let siblings = elements(parent, "AXChildren")
            if !siblings.contains(where: { CFEqual($0, node) }) {
                violations += 1
                print("AUDIT-OOP page=\(page) kind=parent-children element={\(describe(node))} "
                    + "parent={\(describe(parent))} parentChildren=\(siblings.count) path=\(here.joined(separator: " > "))")
            }
        }
    }

    var roots = elements(application, "AXChildren") + elements(application, "AXWindows")
    for name in ["AXMenuBar", "AXExtrasMenuBar"] {
        if let bar = asElement(attribute(application, name)) {
            roots.append(bar)
        }
    }
    for root in roots where !seen.contains(where: { CFEqual($0, root) }) {
        seen.append(root)
        let parent = asElement(attribute(root, "AXParent"))
        if parent == nil || !CFEqual(parent, application) {
            violations += 1
            print("AUDIT-OOP page=\(page) kind=root-parent root={\(describe(root))} declaredParent={\(parent.map(describe) ?? "nil")}")
        }
        visit(root, path: ["application"], depth: 1)
    }
    print("AUDIT-OOP page=\(page) summary roots=\(seen.count) visited=\(visited) violations=\(violations)")
}

while true {
    let names = (try? FileManager.default.contentsOfDirectory(atPath: directory)) ?? []
    for name in names where name.hasPrefix("request-") {
        let number = name.dropFirst("request-".count)
        let requestPath = "\(directory)/\(name)"
        let content = (try? String(contentsOfFile: requestPath, encoding: .utf8)) ?? ""
        let lines = content.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        try? FileManager.default.removeItem(atPath: requestPath)
        if lines.count >= 2, let pid = pid_t(lines[1].trimmingCharacters(in: .whitespaces)) {
            walk(pid: pid, page: lines[0])
        } else {
            print("AUDIT-OOP request \(name) is malformed: \(content.prefix(100))")
        }
        FileManager.default.createFile(atPath: "\(directory)/done-\(number)", contents: Data())
    }
    Thread.sleep(forTimeInterval: 0.1)
}
