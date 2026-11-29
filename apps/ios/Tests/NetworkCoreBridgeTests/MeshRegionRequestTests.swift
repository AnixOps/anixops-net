import NetworkCoreBridge
import XCTest

final class MeshRegionRequestTests: XCTestCase {
    func testTheReasonIsTrimmedAndOptional() {
        XCTAssertNil(MeshRegionRequest.reason(""))
        XCTAssertNil(MeshRegionRequest.reason("  \n "))
        XCTAssertEqual(MeshRegionRequest.reason("  出差 \n"), "出差")
    }

    func testTheReasonIsCutAtFiveHundredCharacters() {
        let long = String(repeating: "长", count: 700)
        XCTAssertEqual(MeshRegionRequest.reason(long)?.count, 500)
    }

    func testTheRequestCarriesTheTrimmedReason() {
        let reason = MeshRegionRequest.reason(" 搬家 ")
        let text = String(
            decoding: RuntimeControl.meshRequestRegion(network: "office", region: "ap", reason: reason).request,
            as: UTF8.self
        )
        XCTAssertEqual(text, #"{"cmd":"mesh_request_region","network":"office","reason":"搬家","region":"ap"}"#)
    }
}
