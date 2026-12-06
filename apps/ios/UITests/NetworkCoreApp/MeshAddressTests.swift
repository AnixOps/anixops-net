import XCTest

/// The managed-address warning in the member detail applies to access endpoints too (client 1.2).
final class MeshAddressTests: XCTestCase {
    func testManagedNetworkMarksAnUnmanagedAccessEndpointInMemberDetail() throws {
        continueAfterFailure = false
        let app = try AppLaunch.make(mode: "proxy", page: "home")
        app.launchArguments += ["-AnixOpsMeshVariant", "unmanaged-client"]
        app.launch()

        let mesh = app.buttons["mesh-entry"]
        XCTAssertTrue(mesh.waitForExistence(timeout: 30))
        mesh.tap()
        // The members list is lazy: below the status section and the notices only this device's row is on the first
        // screen, so the row of m-1 does not exist until the list is scrolled to it.
        let member = app.buttons["mesh-member-m-1"]
        scrollUntilHittable(member, in: app)
        XCTAssertTrue(member.waitForExistence(timeout: 15))
        member.tap()

        let warning = app.staticTexts["地址未受管：虚拟地址可能变化，内网域名可能随之失效。"]
        scrollUntilHittable(warning, in: app)
        XCTAssertTrue(warning.waitForExistence(timeout: 15), "managed-network access endpoint has no address warning")
    }

    /// Swipes the page up (at most six times) until the element is on the screen and not under the tab bar.
    private func scrollUntilHittable(_ element: XCUIElement, in app: XCUIApplication) {
        var swipes = 0
        while !(element.exists && element.isHittable), swipes < 6 {
            app.swipeUp()
            swipes += 1
        }
    }
}
