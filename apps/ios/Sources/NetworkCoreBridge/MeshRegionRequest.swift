import Foundation

/// The reason typed with a region change request (`mesh_request_region`, docs/mesh-ui.md, 地区): trimmed, at most
/// 500 characters, and none when empty.
public enum MeshRegionRequest {
    public static let maximumReasonLength = 500

    public static func reason(_ text: String) -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            return nil
        }
        return String(trimmed.prefix(maximumReasonLength))
    }
}
