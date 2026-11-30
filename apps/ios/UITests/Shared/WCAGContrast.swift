import Foundation

/// An sRGB colour with channels 0...255 and an alpha, as the colour tests read it.
struct SRGB {
    var r: Double
    var g: Double
    var b: Double
    var a: Double = 1
}

/// The WCAG 2.x contrast ratio, and the brand backgrounds the system label colours are checked on. Shared by the
/// iPhone and the Mac UI test targets (docs/ui-ux.md, 颜色对比度), so both compute it the same way.
enum WCAGContrast {
    static let textMinimum = 4.5

    static func luminance(_ colour: SRGB) -> Double {
        func channel(_ value: Double) -> Double {
            let s = value / 255
            return s <= 0.03928 ? s / 12.92 : pow((s + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * channel(colour.r) + 0.7152 * channel(colour.g) + 0.0722 * channel(colour.b)
    }

    /// `foreground` drawn over the opaque `background`: the alpha is applied before the ratio is taken.
    static func composite(_ foreground: SRGB, over background: SRGB) -> SRGB {
        SRGB(
            r: foreground.r * foreground.a + background.r * (1 - foreground.a),
            g: foreground.g * foreground.a + background.g * (1 - foreground.a),
            b: foreground.b * foreground.a + background.b * (1 - foreground.a)
        )
    }

    static func ratio(_ foreground: SRGB, on background: SRGB) -> Double {
        let top = luminance(composite(foreground, over: background))
        let bottom = luminance(background)
        return (max(top, bottom) + 0.05) / (min(top, bottom) + 0.05)
    }

    /// The app's own `bg` and `surface` colours per theme ("light", "dark"), from the generated
    /// BrandBackgroundTokens.swift (design_tokens.py), so there is no second copy of the values.
    static func brandBackgrounds() -> [String: [String: SRGB]] {
        BrandBackgroundTokens.values.mapValues { colours in
            colours.mapValues { SRGB(r: $0[0], g: $0[1], b: $0[2]) }
        }
    }
}
