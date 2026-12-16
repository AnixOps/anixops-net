import XCTest

final class MeshEditTests: XCTestCase {
    func testEditingNetworkKeepsTheDraftAfterSaveIsRefused() throws {
        continueAfterFailure = false
        let app = try AppLaunch.make(mode: "proxy", page: "home")
        app.launchArguments += ["-AnixOpsMesh", "members"]
        app.launch()
        let more = app.buttons["mesh-more"]
        XCTAssertTrue(more.waitForExistence(timeout: 30))
        more.tap()
        let edit = app.buttons["mesh-edit-network"]
        XCTAssertTrue(edit.waitForExistence(timeout: 10))
        edit.tap()

        let save = app.buttons["mesh-edit-save"]
        XCTAssertTrue(save.waitForExistence(timeout: 10))
        XCTAssertTrue(app.navigationBars["编辑网络“office”"].exists)
        XCTAssertFalse(save.isEnabled)
        let standard = app.buttons["标准"]
        for _ in 0..<3 where !standard.isHittable { app.swipeUp() }
        XCTAssertTrue(standard.isHittable)
        XCTAssertTrue(app.buttons["前向保密"].isSelected)
        standard.tap()
        XCTAssertTrue(save.isEnabled)
        save.tap()

        let error = app.descendants(matching: .any).matching(identifier: "mesh-edit-error").firstMatch
        for _ in 0..<3 where !error.isHittable { app.swipeUp() }
        XCTAssertTrue(error.waitForExistence(timeout: 10))
        XCTAssertTrue(standard.isSelected)
        XCTAssertTrue(save.isEnabled)
    }
}
