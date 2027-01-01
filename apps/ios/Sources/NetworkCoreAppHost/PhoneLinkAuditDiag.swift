#if os(iOS)
import SwiftUI

// TODO(kalijerry, remove once the element-less audit issue is located): one-night diagnosis of the audit issue without
// an element on 外部工具访问 (PhoneLinkDiagnoseTests). Debug builds only: `-AnixOpsAuditHide a,b` hides parts of the
// page from accessibility with the layout unchanged, `-AnixOpsAuditCut a,b` leaves them out. Without these arguments,
// and in release builds, the page is as it was.
enum PhoneLinkAuditDiag {
    static func cuts(_ part: String) -> Bool {
        #if DEBUG
        return lists(part, "AnixOpsAuditCut")
        #else
        return false
        #endif
    }

    #if DEBUG
    static func lists(_ part: String, _ key: String) -> Bool {
        let parts = UserDefaults.standard.string(forKey: key)?.split(separator: ",") ?? []
        return parts.contains(Substring(part))
    }
    #endif
}

extension View {
    // TODO(kalijerry, remove once the element-less audit issue is located)
    @ViewBuilder
    func auditDiagPart(_ part: String) -> some View {
        #if DEBUG
        if PhoneLinkAuditDiag.lists(part, "AnixOpsAuditHide") {
            accessibilityHidden(true)
        } else {
            self
        }
        #else
        self
        #endif
    }
}
#endif
