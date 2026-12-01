import AppKit
import XCTest

/// The system label colours the app keeps for secondary and tertiary text (`.secondary`, `.tertiary`) reach 4.5:1
/// under Increase Contrast, on every background they are drawn on (docs/ui-ux.md, 颜色对比度).
///
/// On macOS Increase Contrast is a system setting, not an appearance name: the label colours only take their high
/// contrast values while it is on. CI turns it on for the runner user for this class alone (mac-contrast-tests.sh,
/// run after the other UI tests and always turned off again), and the test first asserts it is on. The colours are then
/// resolved in the ordinary Aqua and Dark Aqua appearances, converted to sRGB and composited by their alpha over each
/// background, as the window shows them.
///
/// The backgrounds are the ones the Mac app draws text on: the token `bg` and `surface`, `windowBackgroundColor`,
/// `controlBackgroundColor` and the alternating content colours of tables. A system background the app starts using
/// must be added here: ui_contrast.py fails when a source names one this file does not. The values in the high contrast appearance names are printed too, for the log.
final class SystemColourContrastTests: XCTestCase {
    func testSystemLabelColoursReachFourPointFiveUnderIncreaseContrast() throws {
        XCTAssertTrue(NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast,
                      "Increase Contrast not enabled on the runner")
        guard NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast else {
            return
        }
        let brand = WCAGContrast.brandBackgrounds()
        var failures: [String] = []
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
            ordinary.performAsCurrentDrawingAppearance {
                backgrounds += [
                    ("windowBackgroundColor", Self.srgb(.windowBackgroundColor)),
                    ("controlBackgroundColor", Self.srgb(.controlBackgroundColor)),
                ]
                // The rows of a Table and of a List alternate between these.
                for (index, colour) in NSColor.alternatingContentBackgroundColors.enumerated() {
                    backgrounds.append(("alternatingContentBackgroundColors[\(index)]", Self.srgb(colour)))
                }
            }
            for (foregroundName, colour) in foregrounds {
                var foreground = SRGB(r: -1, g: -1, b: -1)
                var named = SRGB(r: -1, g: -1, b: -1)
                ordinary.performAsCurrentDrawingAppearance {
                    foreground = Self.srgb(colour)
                }
                highContrast.performAsCurrentDrawingAppearance {
                    named = Self.srgb(colour)
                }
                print("SystemColourContrast \(theme) \(foregroundName) with Increase Contrast on: \(Self.describe(foreground)), in the \(highContrastName.rawValue) appearance \(Self.describe(named))")
                for (backgroundName, background) in backgrounds {
                    let value = WCAGContrast.ratio(foreground, on: background)
                    let line = "\(theme) increase contrast: \(foregroundName) on \(backgroundName) = \(String(format: "%.2f", value)):1"
                    print("SystemColourContrast \(line)")
                    if value < WCAGContrast.textMinimum {
                        failures.append("\(line), below \(WCAGContrast.textMinimum):1")
                    }
                }
            }
        }
        XCTAssertTrue(failures.isEmpty, failures.joined(separator: "\n"))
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

    private static func describe(_ c: SRGB) -> String {
        String(format: "rgba(%.1f, %.1f, %.1f, %.3f)", c.r, c.g, c.b, c.a)
    }
}
