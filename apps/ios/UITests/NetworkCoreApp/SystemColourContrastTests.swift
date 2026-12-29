import UIKit
import XCTest

/// The system label colour of secondary text (`secondaryLabel`) reaches 4.5:1
/// under Increase Contrast, on every background (docs/ui-ux.md, 颜色对比度). The app's own secondary text on iOS is
/// `brand.text2`; the system still draws some text in this colour (alerts, menus, the search field). The colours come
/// from the OS itself: resolved with the light or dark style and the high accessibility contrast, then composited by
/// their alpha over each background, as the screen shows them.
///
/// Every colour is also resolved with the default contrast and both are printed; the test fails as a harness defect
/// (not as a colour verdict) when no high contrast value differs from the default one.
final class SystemColourContrastTests: XCTestCase {
    func testSystemLabelColoursReachFourPointFiveUnderIncreaseContrast() throws {
        let brand = WCAGContrast.brandBackgrounds()
        var failures: [String] = []
        var anyHighContrastApplied = false
        for (theme, style) in [("light", UIUserInterfaceStyle.light), ("dark", UIUserInterfaceStyle.dark)] {
            let normalTraits = UITraitCollection(traitsFrom: [
                UITraitCollection(userInterfaceStyle: style),
                UITraitCollection(accessibilityContrast: .normal),
            ])
            let traits = UITraitCollection(traitsFrom: [
                UITraitCollection(userInterfaceStyle: style),
                UITraitCollection(accessibilityContrast: .high),
            ])
            var backgrounds: [(String, SRGB)] = [
                ("token bg", try XCTUnwrap(brand[theme]?["bg"])),
                ("token surface", try XCTUnwrap(brand[theme]?["surface"])),
            ]
            let system: [(String, UIColor)] = [
                ("systemBackground", .systemBackground),
                ("secondarySystemBackground", .secondarySystemBackground),
                ("systemGroupedBackground", .systemGroupedBackground),
                ("secondarySystemGroupedBackground", .secondarySystemGroupedBackground),
            ]
            for (name, colour) in system {
                backgrounds.append((name, Self.resolve(colour, with: traits)))
            }
            // Only secondaryLabel is checked, and it is the only system label colour iOS text may be drawn in. tertiaryLabel is not used for
            // text on iOS: in the light style under Increase Contrast it is 4.28:1 on the token bg, 4.46:1 on the token
            // surface and systemBackground, 4.09:1 on secondarySystemBackground and systemGroupedBackground and 4.46:1 on
            // secondarySystemGroupedBackground, below 4.5:1 (ui_contrast.py fails when an iOS source uses it).
            let foregrounds: [(String, UIColor)] = [("secondaryLabel", .secondaryLabel)]
            for (foregroundName, colour) in foregrounds {
                let normal = Self.resolve(colour, with: normalTraits)
                let foreground = Self.resolve(colour, with: traits)
                let differs = !Self.same(normal, foreground)
                print("SystemColourContrast \(theme) \(foregroundName) default \(Self.describe(normal)) high contrast \(Self.describe(foreground)) \(differs ? "differs" : "same")")
                if differs {
                    anyHighContrastApplied = true
                }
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
                      "high-contrast resolution not applied: no high contrast value differs from the default one, so the ratios are of the default colours (test harness defect, not a colour verdict)")
        XCTAssertTrue(failures.isEmpty, failures.joined(separator: "\n"))
    }

    private static func resolve(_ colour: UIColor, with traits: UITraitCollection) -> SRGB {
        let resolved = colour.resolvedColor(with: traits)
        var red: CGFloat = 0
        var green: CGFloat = 0
        var blue: CGFloat = 0
        var alpha: CGFloat = 0
        resolved.getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        return SRGB(r: Double(red) * 255, g: Double(green) * 255, b: Double(blue) * 255, a: Double(alpha))
    }

    private static func same(_ a: SRGB, _ b: SRGB) -> Bool {
        abs(a.r - b.r) < 0.01 && abs(a.g - b.g) < 0.01 && abs(a.b - b.b) < 0.01 && abs(a.a - b.a) < 0.001
    }

    private static func describe(_ c: SRGB) -> String {
        String(format: "rgba(%.1f, %.1f, %.1f, %.3f)", c.r, c.g, c.b, c.a)
    }
}
