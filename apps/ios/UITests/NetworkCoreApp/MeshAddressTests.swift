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
        let member = app.buttons["mesh-member-m-1"]
        XCTAssertTrue(member.waitForExistence(timeout: 15))
        member.tap()

        let warning = app.staticTexts["地址未受管：虚拟地址可能变化，内网域名可能随之失效。"]
        XCTAssertTrue(warning.waitForExistence(timeout: 15), "managed-network access endpoint has no address warning")
    }
}
