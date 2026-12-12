import XCTest

final class MacMeshEditTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testEditNetworkPrefillsTheDraftAndEscapeClosesItWhenUnchanged() throws {
        let app = try launch(page: "members")
        defer { app.terminate() }
        let sheet = openEditor(in: app)
        let save = sheet.buttons["mesh-edit-save"]

        XCTAssertTrue(sheet.staticTexts["编辑网络“office”"].exists)
        XCTAssertEqual(control("mesh-edit-peers", in: sheet).value as? String, "udp://192.0.2.10:11010")
        XCTAssertEqual(sheet.textFields["mesh-edit-address"].value as? String, "192.0.2.5/24")
        let secret = sheet.secureTextFields["mesh-edit-secret"]
        XCTAssertTrue(secret.exists)
        XCTAssertEqual(secret.value as? String ?? "", "")
        XCTAssertTrue(sheet.staticTexts["留空保留原密钥。"].exists)
        XCTAssertFalse(save.isEnabled)

        let forwardSecrecy = securityChoice("前向保密", in: sheet)
        let standard = securityChoice("标准", in: sheet)
        XCTAssertTrue(isSelected(forwardSecrecy))
        XCTAssertFalse(isSelected(standard))
        standard.click()
        XCTAssertTrue(isSelected(standard))
        XCTAssertTrue(sheet.staticTexts["标准模式未启用前向保密。"].exists)
        XCTAssertTrue(save.isEnabled)
        forwardSecrecy.click()
        XCTAssertFalse(save.isEnabled)
        XCTAssertFalse(sheet.staticTexts["标准模式未启用前向保密。"].exists)

        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(save.waitForNonExistence(timeout: 5))
    }

    func testEditNetworkRetainsInputAfterRefusalAndConfirmsDiscard() throws {
        let app = try launch(page: "paths")
        defer { app.terminate() }
        let sheet = openEditor(in: app)
        let save = sheet.buttons["mesh-edit-save"]
        let address = sheet.textFields["mesh-edit-address"]
        let newAddress = "192.0.2.6/24"
        address.click()
        address.typeKey("a", modifierFlags: .command)
        address.typeText(newAddress)
        let standard = securityChoice("标准", in: sheet)
        standard.click()
        XCTAssertTrue(save.isEnabled)

        // The demo uses the real form and returns a refusal before writing any configuration.
        app.typeKey(.return, modifierFlags: [])
        let error = control("mesh-edit-error", in: sheet)
        XCTAssertTrue(error.waitForExistence(timeout: 5))
        let refusal = "演示模式下无法更改。请连接核心服务后再试。"
        XCTAssertTrue(error.label == refusal || sheet.staticTexts[refusal].exists)
        XCTAssertEqual(address.value as? String, newAddress)
        XCTAssertTrue(isSelected(standard))
        XCTAssertTrue(save.isEnabled)

        sheet.buttons["mesh-sheet-cancel"].click()
        // The same confirmation actions are also exposed outside the main window.
        let window = app.windows["main"]
        let keepEditing = window.buttons["继续编辑"]
        let discard = window.buttons["放弃"]
        XCTAssertTrue(keepEditing.waitForExistence(timeout: 5))
        XCTAssertTrue(window.staticTexts["放弃更改？"].exists)
        keepEditing.click()
        XCTAssertTrue(keepEditing.waitForNonExistence(timeout: 5))
        XCTAssertEqual(address.value as? String, newAddress)

        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(discard.waitForExistence(timeout: 5))
        discard.click()
        XCTAssertTrue(save.waitForNonExistence(timeout: 5))
    }

    private func launch(page: String) throws -> XCUIApplication {
        let environment = ProcessInfo.processInfo.environment
        let path = try XCTUnwrap(environment["ANIXOPS_APP"], "set TEST_RUNNER_ANIXOPS_APP to the built app's path")
        let terms = try XCTUnwrap(environment["ANIXOPS_TERMS"], "set TEST_RUNNER_ANIXOPS_TERMS to the user agreement's version")
        let app = XCUIApplication(url: URL(fileURLWithPath: path))
        app.launchArguments = [
            "-AnixOpsDemo", "YES", "-AnixOpsMode", "proxy", "-AnixOpsSection", "mesh", "-AnixOpsMesh", page,
            "-appearance", "light", "-AppleLanguages", "(zh-Hans)", "-terms-accepted-version", terms, "-AnixOpsFitScreen", "YES",
        ]
        app.launch()
        return app
    }

    private func openEditor(in app: XCUIApplication) -> XCUIElement {
        let more = control("mesh-more", in: app.toolbars.firstMatch)
        XCTAssertTrue(more.waitForExistence(timeout: 30))
        more.click()
        let identifiedEdit = app.menuItems["mesh-edit-network"]
        // AppKit can expose the label alone for an item in a SwiftUI toolbar menu.
        let edit = identifiedEdit.exists ? identifiedEdit : app.menuItems["编辑网络"]
        XCTAssertTrue(edit.waitForExistence(timeout: 5))
        edit.click()
        let sheet = app.sheets.firstMatch
        XCTAssertTrue(sheet.buttons["mesh-edit-save"].waitForExistence(timeout: 10))
        return sheet
    }

    private func control(_ identifier: String, in parent: XCUIElement) -> XCUIElement {
        parent.descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    private func securityChoice(_ title: String, in sheet: XCUIElement) -> XCUIElement {
        let picker = control("mesh-edit-security", in: sheet)
        let segments = picker.descendants(matching: .any)
        let labelled = segments.matching(NSPredicate(format: "label == %@", title)).firstMatch
        let segment = labelled.exists ? labelled : segments.matching(identifier: title).firstMatch
        XCTAssertTrue(segment.waitForExistence(timeout: 5))
        return segment
    }

    private func isSelected(_ segment: XCUIElement) -> Bool {
        segment.isSelected || (segment.value as? NSNumber)?.boolValue == true || segment.value as? String == "1"
    }
}
