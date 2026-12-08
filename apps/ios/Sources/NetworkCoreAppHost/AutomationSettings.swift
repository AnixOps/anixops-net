import Foundation

/// The saved on/off values of the automatic behaviours in Settings (清单 S5、S6). Kept in `UserDefaults` like the
/// 30-minute pick of the fastest node (`FastestNode.AutoPick`), since they are the app's own choices and not part of the
/// tunnel's profile.
enum AutomationSettings {
    static let autoUpdateKey = "settings.autoUpdateSubscriptions"
    static let autoConnectKey = "settings.autoConnect"
    static let autoRecoverKey = "settings.autoRecover"
    /// How long a tunnel has to stay up before the failed recoveries before it are forgotten.
    static let stableSeconds: TimeInterval = 120
    /// Recoveries in a row before the app gives up and leaves the stop notice to the user.
    static let maxRecoveries = 3

    /// On unless the user turned it off.
    static var autoUpdateSubscriptions: Bool {
        UserDefaults.standard.object(forKey: autoUpdateKey) as? Bool ?? true
    }

    /// Off unless the user turned it on.
    static var autoConnect: Bool {
        UserDefaults.standard.bool(forKey: autoConnectKey)
    }

    /// On unless the user turned it off, as the core's own default is.
    static var autoRecover: Bool {
        UserDefaults.standard.object(forKey: autoRecoverKey) as? Bool ?? true
    }
}
