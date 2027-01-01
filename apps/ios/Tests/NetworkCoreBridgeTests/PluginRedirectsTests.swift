@testable import NetworkCoreBridge
import XCTest

final class PluginRedirectsTests: XCTestCase {
    private static let rules = [
        MitmPluginInspection.Redirect(
            line: 2, rule: "DOMAIN,a.example.com,test.example.org", match: "DOMAIN,a.example.com", to: "test.example.org"
        ),
    ]

    private func plugin() throws -> MitmPlugin {
        try MitmPlugin(
            text: "[Redirect]\nDOMAIN,a.example.com,test.example.org\n",
            inspection: MitmPluginInspection(
                name: "Sample", level: "full", lines: .init(supported: 1), redirects: Self.rules
            )
        )
    }

    func testRulesApplyOnlyOnceTheUserAllowedTheOnesShown() throws {
        var library = MitmPluginLibrary()
        let added = try plugin()
        try library.add(added)
        XCTAssertTrue(library.pluginRedirectEntries.isEmpty)
        library.approveRedirects(["DOMAIN,b.example.com,test.example.org"], for: added.id)
        XCTAssertTrue(library.pluginRedirectEntries.isEmpty)
        library.approveRedirects(Self.rules.map(\.rule), for: added.id)
        XCTAssertEqual(
            library.pluginRedirectEntries, [PluginRedirectEntry(plugin: "Sample", lines: Self.rules.map(\.rule))]
        )
        try library.setEnabled(false, for: added.id)
        XCTAssertTrue(library.pluginRedirectEntries.isEmpty)
    }

    func testTheUsersRulesComeFirstWithinTheLimit() {
        let entries = [PluginRedirectEntry(plugin: "A", lines: ["one", "two"])]
        XCTAssertEqual(
            PluginRedirectEntry.fitting(entries, used: TrafficRedirects.maxEntries - 1),
            [PluginRedirectEntry(plugin: "A", lines: ["one"])]
        )
        XCTAssertTrue(PluginRedirectEntry.fitting(entries, used: TrafficRedirects.maxEntries).isEmpty)
    }

    func testALabelKeepsWithinTheEnginesBytes() {
        let label = PluginRedirectEntry.label(String(repeating: "名", count: 100))
        XCTAssertLessThanOrEqual(label.utf8.count, PluginRedirectEntry.maxLabelBytes)
        XCTAssertEqual(PluginRedirectEntry.label(""), "plugin")
    }
}
