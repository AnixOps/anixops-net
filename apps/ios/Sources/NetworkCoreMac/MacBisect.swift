import Foundation

/// Diagnostic switches for `MacAccessibilityAuditTests.testZAuditBisectParentChild`, which looks for the part of the
/// window that makes the audit report "Parent/Child mismatch" with no element. `-AnixOpsBisect <variant>` turns one part
/// off: noToolbar, detailOnly, noStatusBar, noTitle, emptyPage, noMenuExtra, noNotice. Read in Debug builds only; in
/// Release `on(_:)` is always false.
enum MacBisect {
    static func on(_ variant: String) -> Bool {
        #if DEBUG
        return UserDefaults.standard.string(forKey: "AnixOpsBisect") == variant
        #else
        return false
        #endif
    }
}
