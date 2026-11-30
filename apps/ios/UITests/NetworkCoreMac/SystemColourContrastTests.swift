import AppKit
import XCTest

/// The system label colours the app keeps for secondary and tertiary text (`.secondary`, `.tertiary`) reach 4.5:1
/// under Increase Contrast, on every background they are drawn on (docs/ui-ux.md, 颜色对比度). The colours come
/// from the OS itself: resolved in the high contrast Aqua appearances, converted to sRGB, then composited by their
/// alpha over each background, as the window shows them.
///
/// A dynamic NSColor resolves against the appearance that is current when it is read, and not every way of making an
/// appearance current reaches the high contrast variant in a test process. So each colour is resolved four ways, in the
/// ordinary and the high contrast appearance, every value is printed, and the test fails as a harness defect (not as a
/// colour verdict) when no way gives a different high contrast value.
final class SystemColourContrastTests: XCTestCase {
    private enum Method: String, CaseIterable {
        case usingColorSpace
        case cgColor
        case viewEffectiveAppearance
        case drawingAppearanceCGColorFirst
    }

    func testSystemLabelColoursReachFourPointFiveUnderIncreaseContrast() throws {
        let brand = WCAGContrast.brandBackgrounds()
        var failures: [String] = []
        var anyHighContrastApplied = false
        let appearances: [(theme: String, ordinary: NSAppearance.Name, highContrast: NSAppearance.Name)] = [
            ("light", .aqua, .accessibilityHighContrastAqua),
            ("dark", .darkAqua, .accessibilityHighContrastDarkAqua),
        ]
        let foregrounds: [(String, NSColor)] = [
            ("secondaryLabelColor", .secondaryLabelColor),
            ("tertiaryLabelColor", .tertiaryLabelColor),
        ]
        for (theme, ordinaryName, highContrastName) in appearances {
            let ordinary = try XCTUnwrap(NSAppearance(named: ordinaryName))
            let highContrast = try XCTUnwrap(NSAppearance(named: highContrastName))
            var backgrounds: [(String, SRGB)] = [
                ("token bg", try XCTUnwrap(brand[theme]?["bg"])),
                ("token surface", try XCTUnwrap(brand[theme]?["surface"])),
            ]
            highContrast.performAsCurrentDrawingAppearance {
                backgrounds += [
                    ("windowBackgroundColor", Self.srgb(.windowBackgroundColor)),
                    ("controlBackgroundColor", Self.srgb(.controlBackgroundColor)),
                    ("underPageBackgroundColor", Self.srgb(.underPageBackgroundColor)),
                ]
            }
            for (foregroundName, colour) in foregrounds {
                var chosen: SRGB?
                for method in Method.allCases {
                    let normal = Self.resolve(colour, in: ordinary, method: method)
                    let high = Self.resolve(colour, in: highContrast, method: method)
                    let differs = !Self.same(normal, high)
                    print("SystemColourContrast \(theme) \(foregroundName) [\(method.rawValue)] ordinary \(Self.describe(normal)) high contrast \(Self.describe(high)) \(differs ? "differs" : "same")")
                    if differs, chosen == nil {
                        chosen = high
                    }
                }
                if chosen != nil {
                    anyHighContrastApplied = true
                }
                let foreground = chosen ?? Self.resolve(colour, in: highContrast, method: .usingColorSpace)
                for (backgroundName, background) in backgrounds {
                    let value = WCAGContrast.ratio(foreground, on: background)
                    let line = "\(theme) high contrast: \(foregroundName) on \(backgroundName) = \(String(format: "%.2f", value)):1"
                    print("SystemColourContrast \(line)")
                    if value < WCAGContrast.textMinimum {
                        failures.append("\(line), below \(WCAGContrast.textMinimum):1")
                    }
                }
            }
        }
        XCTAssertTrue(anyHighContrastApplied,
                      "high-contrast resolution not applied: no way of resolving gave a high contrast value that differs from the ordinary one, so the ratios below are of the ordinary colours (test harness defect, not a colour verdict)")
        XCTAssertTrue(failures.isEmpty, failures.joined(separator: "\n"))
    }

    private static func resolve(_ colour: NSColor, in appearance: NSAppearance, method: Method) -> SRGB {
        var result = SRGB(r: -1, g: -1, b: -1)
        switch method {
        case .usingColorSpace:
            appearance.performAsCurrentDrawingAppearance {
                result = srgb(colour)
            }
        case .cgColor:
            appearance.performAsCurrentDrawingAppearance {
                result = srgb(NSColor(cgColor: colour.cgColor) ?? colour)
            }
        case .viewEffectiveAppearance:
            let view = NSView(frame: NSRect(x: 0, y: 0, width: 10, height: 10))
            view.appearance = appearance
            view.effectiveAppearance.performAsCurrentDrawingAppearance {
                result = srgb(colour)
            }
        case .drawingAppearanceCGColorFirst:
            var cg: CGColor?
            appearance.performAsCurrentDrawingAppearance {
                cg = colour.cgColor
            }
            if let cg, let converted = NSColor(cgColor: cg) {
                result = srgb(converted)
            }
        }
        return result
    }

    /// The colour in sRGB, as the current drawing appearance resolves it.
    private static func srgb(_ colour: NSColor) -> SRGB {
        guard let converted = colour.usingColorSpace(.sRGB) else {
            return SRGB(r: -1, g: -1, b: -1)
        }
        return SRGB(
            r: Double(converted.redComponent) * 255,
            g: Double(converted.greenComponent) * 255,
            b: Double(converted.blueComponent) * 255,
            a: Double(converted.alphaComponent)
        )
    }

    private static func same(_ a: SRGB, _ b: SRGB) -> Bool {
        abs(a.r - b.r) < 0.01 && abs(a.g - b.g) < 0.01 && abs(a.b - b.b) < 0.01 && abs(a.a - b.a) < 0.001
    }

    private static func describe(_ c: SRGB) -> String {
        String(format: "rgba(%.1f, %.1f, %.1f, %.3f)", c.r, c.g, c.b, c.a)
    }
}
