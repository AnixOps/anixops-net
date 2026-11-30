import UIKit
import XCTest

/// The system label colours the app keeps for secondary and tertiary text (`.secondary`, `.tertiary`) reach 4.5:1
/// under Increase Contrast, on every background they are drawn on (docs/ui-ux.md, 颜色对比度). The colours come
/// from the OS itself: resolved with the light or dark style and the high accessibility contrast, then composited by
/// their alpha over each background, as the screen shows them.
final class SystemColourContrastTests: XCTestCase {
    func testSystemLabelColoursReachFourPointFiveUnderIncreaseContrast() throws {
        let brand = try WCAGContrast.brandBackgrounds(in: Bundle(for: Self.self))
        var failures: [String] = []
        for (theme, style) in [("light", UIUserInterfaceStyle.light), ("dark", UIUserInterfaceStyle.dark)] {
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
            let foregrounds: [(String, UIColor)] = [("secondaryLabel", .secondaryLabel), ("tertiaryLabel", .tertiaryLabel)]
            for (foregroundName, colour) in foregrounds {
                let foreground = Self.resolve(colour, with: traits)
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
}
