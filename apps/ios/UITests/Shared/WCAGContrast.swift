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

    struct SourceError: Error, CustomStringConvertible {
        let description: String
    }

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

    /// The app's own `bg` and `surface` colours per theme ("light", "dark"), read from the generated BrandTokens.swift
    /// that the test target carries as a resource, so there is no second copy of the values.
    static func brandBackgrounds(in bundle: Bundle) throws -> [String: [String: SRGB]] {
        guard let url = bundle.url(forResource: "BrandTokens", withExtension: "swift"),
              let text = try? String(contentsOf: url, encoding: .utf8) else {
            throw SourceError(description: "BrandTokens.swift is not in the test bundle (apps/ios/project.yml, resources)")
        }
        var result: [String: [String: SRGB]] = [:]
        for theme in ["light", "dark"] {
            guard let start = text.range(of: "static let \(theme) = BrandPalette(") else {
                throw SourceError(description: "BrandTokens.swift has no `static let \(theme) = BrandPalette(`")
            }
            let rest = String(text[start.upperBound...])
            let body = String(rest[..<(rest.range(of: "\n    )")?.lowerBound ?? rest.endIndex)])
            var colours: [String: SRGB] = [:]
            for name in ["bg", "surface"] {
                let pattern = "\(name): Color\\(hex: 0x([0-9A-Fa-f]{6})"
                guard let expression = try? NSRegularExpression(pattern: pattern),
                      let match = expression.firstMatch(in: body, range: NSRange(body.startIndex..., in: body)),
                      let digits = Range(match.range(at: 1), in: body),
                      let value = UInt32(body[digits], radix: 16) else {
                    throw SourceError(description: "BrandTokens.swift: no \(name) in the \(theme) palette")
                }
                colours[name] = SRGB(r: Double((value >> 16) & 0xFF), g: Double((value >> 8) & 0xFF), b: Double(value & 0xFF))
            }
            result[theme] = colours
        }
        return result
    }
}
