import AppKit
import XCTest

/// The system label colours the app keeps for secondary and tertiary text (`.secondary`, `.tertiary`) reach 4.5:1
/// under Increase Contrast, on every background they are drawn on (docs/ui-ux.md, 颜色对比度). The colours come
/// from the OS itself: resolved inside the high contrast Aqua appearances, converted to sRGB, then composited by their
/// alpha over each background, as the window shows them.
final class SystemColourContrastTests: XCTestCase {
    func testSystemLabelColoursReachFourPointFiveUnderIncreaseContrast() throws {
        let brand = try WCAGContrast.brandBackgrounds(in: Bundle(for: Self.self))
        var failures: [String] = []
        let appearances: [(String, NSAppearance.Name)] = [
            ("light", .accessibilityHighContrastAqua),
            ("dark", .accessibilityHighContrastDarkAqua),
        ]
        for (theme, name) in appearances {
            let appearance = try XCTUnwrap(NSAppearance(named: name))
            var foregrounds: [(String, SRGB)] = []
            var backgrounds: [(String, SRGB)] = [
                ("token bg", try XCTUnwrap(brand[theme]?["bg"])),
                ("token surface", try XCTUnwrap(brand[theme]?["surface"])),
            ]
            appearance.performAsCurrentDrawingAppearance {
                foregrounds = [
                    ("secondaryLabelColor", Self.srgb(.secondaryLabelColor)),
                    ("tertiaryLabelColor", Self.srgb(.tertiaryLabelColor)),
                ]
                backgrounds += [
                    ("windowBackgroundColor", Self.srgb(.windowBackgroundColor)),
                    ("controlBackgroundColor", Self.srgb(.controlBackgroundColor)),
                    ("underPageBackgroundColor", Self.srgb(.underPageBackgroundColor)),
                ]
            }
            for (foregroundName, foreground) in foregrounds {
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

    /// The colour as the current drawing appearance resolves it, in sRGB.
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
}
