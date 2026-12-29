import SwiftUI

/// The appearance picked in Settings. `system` follows iOS. AnixOps Design's dark theme is already pure black, so
/// the former `oled` choice is kept only so a stored value still decodes; it reads as `dark`.
enum Appearance: String, CaseIterable, Identifiable {
    case system
    case light
    case dark
    case oled

    static let storageKey = "appearance"
    /// The choices Settings offers.
    static let choices: [Appearance] = [.system, .light, .dark]

    var id: String { rawValue }

    /// `oled` folds into `dark`.
    var normalized: Appearance { self == .oled ? .dark : self }

    var label: String {
        switch normalized {
        case .system:
            return String(localized: "跟随系统")
        case .light:
            return String(localized: "浅色")
        case .dark, .oled:
            return String(localized: "深色")
        }
    }

    var colorScheme: ColorScheme? {
        switch self {
        case .system:
            return nil
        case .light:
            return .light
        case .dark, .oled:
            return .dark
        }
    }
}

extension Binding where Value == Appearance {
    /// The Settings picker's selection: a stored `oled` shows as, and is rewritten to, `dark`.
    var normalized: Binding<Appearance> {
        Binding(get: { wrappedValue.normalized }, set: { wrappedValue = $0 })
    }
}

/// Brand colors for one theme, from AnixOps Design. The `light` and `dark` values, `Brand`, `BrandRadius`,
/// `BrandSpacing`, `BrandMotion` and `BrandFont` are generated into BrandTokens.swift by
/// .github/scripts/design_tokens.py from the vendored AnixOps Design tokens and apps/ios/Design/tokens.json;
/// change those, never the generated file.
struct BrandPalette: Sendable {
    /// The screen behind grouped cards: the grouped gray in light, pure black in dark.
    let bg: Color
    /// Cards and grouped rows.
    let surface: Color
    /// A translucent fill for chips, wells and pressed rows.
    let raised: Color
    /// Hairline separators and card edges.
    let border: Color
    let borderStrong: Color
    /// The accent at low opacity: selected rows, chips, icon wells.
    let soft: Color
    /// The accent for text, links, icons and selection. Filled controls use `primaryFill`.
    let primary: Color
    /// The background of filled primary buttons; white text passes AA on it in both themes.
    let primaryFill: Color
    let onPrimary: Color
    let text: Color
    let text2: Color
    /// Not for text that carries information: light mode's label-3 is under 4.5:1, which Xcode's accessibility
    /// audit rejects for any text. It draws status dots, rules and the text of disabled rows; timestamps, sizes and
    /// hints use `text2`.
    let text3: Color
    /// Connected and healthy.
    let success: Color
    let successSoft: Color
    let info: Color
    let warning: Color
    let warningSoft: Color
    let danger: Color
    let dangerFill: Color
    let dangerSoft: Color
    let amberText: Color
    /// Series colors for charts, in order.
    let chart1: Color
    let chart2: Color
    let chart3: Color
    let chart4: Color
    /// Shadow colour for raised surfaces (design token shadow-color).
    let shadow: Color
    /// The connect hero's slate backdrop (a brand moment).
    let heroStart: Color
    let heroEnd: Color

    static func resolve(appearance: Appearance, scheme: ColorScheme) -> BrandPalette {
        switch appearance {
        case .dark, .oled:
            return .dark
        case .light:
            return .light
        case .system:
            return scheme == .dark ? .dark : .light
        }
    }

    var heroGradient: LinearGradient {
        LinearGradient(colors: [heroStart, heroEnd], startPoint: .topLeading, endPoint: .bottomTrailing)
    }

    /// The palette inside a sheet or dialog. AnixOps Design puts sheets on `bg-elevated` (colour rule 6, layout
    /// "Elevation"): in dark mode the pure-black page background would melt a sheet into the window behind it, so
    /// the sheet's background becomes the card colour (`bg-elevated`) and its cards and fields are drawn in
    /// `fill-1` (`raised`), which over `bg-elevated` gives the next step up, as Apple's elevated grouped colours do.
    /// Both are design tokens; no colour is made up here. Light mode already separates a sheet from the page; it
    /// keeps the page palette.
    func elevated(in scheme: ColorScheme) -> BrandPalette {
        guard scheme == .dark else {
            return self
        }
        return BrandPalette(
            bg: surface,
            surface: raised,
            raised: raised,
            border: border,
            borderStrong: borderStrong,
            soft: soft,
            primary: primary,
            primaryFill: primaryFill,
            onPrimary: onPrimary,
            text: text,
            text2: text2,
            text3: text3,
            success: success,
            successSoft: successSoft,
            info: info,
            warning: warning,
            warningSoft: warningSoft,
            danger: danger,
            dangerFill: dangerFill,
            dangerSoft: dangerSoft,
            amberText: amberText,
            chart1: chart1,
            chart2: chart2,
            chart3: chart3,
            chart4: chart4,
            shadow: shadow,
            heroStart: heroStart,
            heroEnd: heroEnd
        )
    }

    /// The AnixOps Design brand gradient (#0EA5E9 → #6366F1 at 135°). Brand moments only: the mark, hero numbers
    /// and the route line on the slate hero; never controls or text that must be read.
    static var brandGradient: LinearGradient {
        LinearGradient(colors: [Brand.sky, Brand.indigo], startPoint: .topLeading, endPoint: .bottomTrailing)
    }
}

extension Color {
    init(hex: UInt32, opacity: Double = 1) {
        self.init(
            .sRGB,
            red: Double((hex >> 16) & 0xFF) / 255,
            green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255,
            opacity: opacity
        )
    }
}

private struct BrandPaletteKey: EnvironmentKey {
    static let defaultValue = BrandPalette.light
}

extension EnvironmentValues {
    var brand: BrandPalette {
        get { self[BrandPaletteKey.self] }
        set { self[BrandPaletteKey.self] = newValue }
    }
}

extension View {
    /// A compact navigation title on iOS; macOS has one title style.
    @ViewBuilder
    func inlineNavigationTitle() -> some View {
        #if os(iOS)
        navigationBarTitleDisplayMode(.inline)
        #else
        self
        #endif
    }

    /// Gives a sheet's content the elevated palette (`BrandPalette.elevated(in:)`), so a sheet stands apart from the
    /// window under it in dark mode. Apply it to the content of every `.sheet` and `.fullScreenCover`.
    func brandSheet() -> some View {
        modifier(BrandSheetModifier())
    }

    /// A form sheet's size on macOS, where a sheet otherwise shrinks to its content; iOS sizes sheets itself.
    @ViewBuilder
    func formSheetFrame() -> some View {
        #if os(macOS)
        frame(minWidth: 460, minHeight: 420)
        #else
        self
        #endif
    }

    /// Entry for names, addresses and domains: no capitalization or autocorrection, and the URL keyboard on iOS
    /// when `url` is set.
    @ViewBuilder
    func plainTextEntry(url: Bool = false) -> some View {
        #if os(iOS)
        textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .keyboardType(url ? .URL : .default)
        #else
        autocorrectionDisabled()
        #endif
    }
}

private struct BrandSheetModifier: ViewModifier {
    @Environment(\.brand) private var brand
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        let palette = brand.elevated(in: scheme)
        content
            .environment(\.brand, palette)
    }
}

extension View {
    /// Secondary text the app marks itself: `brand.text2` on iOS, where the system's grey is under 4.5:1 in light
    /// mode; `.secondary` on the Mac (docs/ui-ux.md, ui-ux#ios-secondary-text).
    @ViewBuilder
    func brandSecondaryText() -> some View {
        #if os(iOS)
        modifier(BrandText2Modifier())
        #else
        foregroundStyle(.secondary)
        #endif
    }

    /// Text the system draws grey on its own (a section's header and footer, a `LabeledContent` value, the subtitle
    /// of a switch or picker): `brand.text2` on iOS, left as the system draws it on the Mac.
    @ViewBuilder
    func brandChromeText() -> some View {
        #if os(iOS)
        modifier(BrandText2Modifier())
        #else
        self
        #endif
    }
}

#if os(iOS)
private struct BrandText2Modifier: ViewModifier {
    @Environment(\.brand) private var brand

    func body(content: Content) -> some View {
        content.foregroundStyle(brand.text2)
    }
}
#endif

/// A rounded surface card in the current palette.
struct BrandCard<Content: View>: View {
    @Environment(\.brand) private var brand
    var padding: CGFloat = BrandSpacing.md
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(brand.surface, in: RoundedRectangle(cornerRadius: BrandRadius.card, style: .continuous))
            .uiGeometry(role: .section, name: "card")
    }
}

/// A short protocol badge such as "SS", "VLESS" or "WG"; never a third-party project logo.
struct ProtocolBadge: View {
    @Environment(\.brand) private var brand
    let outboundKind: String?

    var body: some View {
        Text(Self.abbreviation(for: outboundKind))
            .font(.caption.weight(.bold))
            .foregroundStyle(brand.primary)
            .frame(minWidth: 36, minHeight: 36)
            .padding(.horizontal, 4)
            .background(brand.soft, in: RoundedRectangle(cornerRadius: BrandRadius.control, style: .continuous))
            .uiGeometry(role: .badge, name: "protocol")
            .accessibilityLabel(Self.spokenName(for: outboundKind))
    }

    static func abbreviation(for kind: String?) -> String {
        guard let kind = kind?.lowercased() else {
            return "—"
        }
        if kind.hasPrefix("shadowsocks") {
            return "SS"
        }
        if kind.hasPrefix("vless") {
            return "VLESS"
        }
        if kind.hasPrefix("wireguard") {
            return "WG"
        }
        if kind.hasPrefix("hysteria2") {
            return "HY2"
        }
        if kind == "subscription" {
            return "SUB"
        }
        return kind.uppercased()
    }

    static func spokenName(for kind: String?) -> String {
        guard let kind = kind?.lowercased() else {
            return String(localized: "未知协议")
        }
        if kind.hasPrefix("shadowsocks") {
            return "Shadowsocks"
        }
        if kind.hasPrefix("vless") {
            return "VLESS"
        }
        if kind.hasPrefix("wireguard") {
            return "WireGuard"
        }
        if kind == "subscription" {
            return String(localized: "订阅")
        }
        let names = ["trojan": "Trojan", "vmess": "VMess", "hysteria2": "Hysteria2", "tuic": "TUIC"]
        return names[kind] ?? kind
    }
}

/// A centered empty state with an icon, a title and one line of explanation.
struct BrandEmptyState<Actions: View>: View {
    @Environment(\.brand) private var brand
    let systemImage: String
    let title: LocalizedStringKey
    let message: LocalizedStringKey
    @ViewBuilder var actions: Actions

    var body: some View {
        VStack(spacing: 14) {
            BrandIconWell(systemImage: systemImage, size: 64)
            Text(title)
                .font(BrandFont.title)
                .foregroundStyle(brand.text)
            Text(message)
                .font(.subheadline)
                .foregroundStyle(brand.text2)
                .multilineTextAlignment(.center)
            actions
        }
        .padding(24)
        .frame(maxWidth: .infinity)
    }
}

extension BrandEmptyState where Actions == EmptyView {
    init(systemImage: String, title: LocalizedStringKey, message: LocalizedStringKey) {
        self.init(systemImage: systemImage, title: title, message: message) {
            EmptyView()
        }
    }
}

/// AnixOps Design buttons: pills, the accent fill with white text for the one primary action on a screen, a soft
/// accent pill for secondary actions. Labels set their own font and width; the style adds the 44 pt minimum height
/// (36 pt for `compact`), side padding, the press state and the disabled fade.
struct BrandButtonStyle: ButtonStyle {
    enum Kind {
        case primary
        case secondary
        case destructive
    }

    var kind: Kind = .primary
    var compact = false
    @Environment(\.brand) private var brand
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// Set only by the UI tests' same-run Dynamic Type proof launches (EntryInvariantTests.measureProofs) so the
    /// button's height is its text's; never in the audited launch, never in release (user decision 2026-12-08).
    private static let proofNoFloor: Bool = {
        #if DEBUG
        return UserDefaults.standard.bool(forKey: "AnixOpsProofNoMinHeight")
        #else
        return false
        #endif
    }()

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(compact ? BrandFont.callout.weight(.semibold) : BrandFont.headline)
            .padding(.horizontal, compact ? BrandSpacing.sm : BrandSpacing.md)
            .frame(minHeight: Self.proofNoFloor ? nil : (compact ? 36 : 44))
            .foregroundStyle(isEnabled ? foreground : brand.text3)
            .background(isEnabled ? background : brand.raised, in: Capsule())
            .contentShape(Capsule())
            // A disabled button turns neutral (AnixOps Design: `label-3` for disabled text) instead of fading the
            // accent: a faded fill reads as a broken colour, worst on a dark background.
            .opacity(isEnabled && configuration.isPressed ? 0.82 : 1)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.98 : 1)
            .animation(.easeOut(duration: BrandMotion.micro), value: configuration.isPressed)
    }

    private var foreground: Color {
        switch kind {
        case .primary:
            return brand.onPrimary
        case .secondary:
            return brand.primary
        case .destructive:
            return brand.danger
        }
    }

    private var background: Color {
        switch kind {
        case .primary:
            return brand.primaryFill
        case .secondary:
            return brand.soft
        case .destructive:
            return brand.dangerSoft
        }
    }
}

extension ButtonStyle where Self == BrandButtonStyle {
    /// The one filled pill per screen.
    static var brandPrimary: BrandButtonStyle { BrandButtonStyle(kind: .primary) }
    /// A soft accent pill.
    static var brandSecondary: BrandButtonStyle { BrandButtonStyle(kind: .secondary) }
    static var brandDestructive: BrandButtonStyle { BrandButtonStyle(kind: .destructive) }
    static var brandPrimaryCompact: BrandButtonStyle { BrandButtonStyle(kind: .primary, compact: true) }
    static var brandSecondaryCompact: BrandButtonStyle { BrandButtonStyle(kind: .secondary, compact: true) }
}

/// A soft icon well: an SF Symbol on the accent's soft fill, used by list rows and empty states.
struct BrandIconWell: View {
    @Environment(\.brand) private var brand
    let systemImage: String
    var size: CGFloat = 32

    var body: some View {
        // The glyph is a share of the tile, not a point size of its own: it is resized with the tile.
        Image(systemName: systemImage)
            .resizable()
            .scaledToFit()
            .fontWeight(.semibold)
            .frame(width: size * 0.5, height: size * 0.5)
            .foregroundStyle(brand.primary)
            .frame(width: size, height: size)
            .background(brand.soft, in: RoundedRectangle(cornerRadius: size * 0.3, style: .continuous))
            .uiGeometry(role: .icon, name: "icon-well")
            .accessibilityHidden(true)
    }
}

/// The container of a settings-like page. iOS keeps the plain list; the Mac draws the same rows as a
/// grouped form, as System Settings does, so the separators, the row heights and the spacing of the sections are one
/// system and a switch row lines up with a key-value row. The width is capped like the other Mac pages.
struct GroupedForm<Content: View>: View {
    private let content: Content
    private let maxWidth: CGFloat

    /// `maxWidth` caps the form on the Mac (a page of few rows, like 本机, is narrower than a list page).
    init(maxWidth: CGFloat = 720, @ViewBuilder content: () -> Content) {
        self.maxWidth = maxWidth
        self.content = content()
    }

    @ViewBuilder
    var body: some View {
        #if os(macOS)
        Form {
            content
        }
        .formStyle(.grouped)
        .frame(maxWidth: maxWidth)
        .frame(maxWidth: .infinity)
        #else
        List {
            content
        }
        #endif
    }
}

extension View {
    /// The grouped form style on the Mac for a sheet; iOS keeps its own.
    @ViewBuilder
    func groupedFormStyle() -> some View {
        #if os(macOS)
        formStyle(.grouped)
        #else
        self
        #endif
    }
}
