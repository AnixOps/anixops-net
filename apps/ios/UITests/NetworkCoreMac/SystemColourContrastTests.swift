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
            // A translucent background is composited over what a table or a window really draws behind it (the control
            // background, or the window background), and every result is checked; the label colour is then composited
            // over that opaque colour. A translucent background with no opaque backdrop fails loudly.
            let backdrops = backgrounds.filter { ($0.0 == "controlBackgroundColor" || $0.0 == "windowBackgroundColor") && $0.1.a >= 0.999 }
            var effective: [(String, SRGB)] = []
            for (name, raw) in backgrounds {
                if raw.a >= 0.999 {
                    effective.append((name, raw))
                    continue
                }
                guard !backdrops.isEmpty else {
                    failures.append("\(theme): \(name) is translucent (\(Self.describe(raw))) and has no opaque backdrop to be composited over")
                    continue
                }
                for (backdropName, backdrop) in backdrops {
                    let composited = WCAGContrast.composite(raw, over: backdrop)
                    print("SystemColourContrast \(theme) \(name) raw \(Self.describe(raw)) over \(backdropName) \(Self.describe(backdrop)) = rgb(\(String(format: "%.1f, %.1f, %.1f", composited.r, composited.g, composited.b)))")
                    effective.append(("\(name) over \(backdropName)", composited))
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
                for (backgroundName, background) in effective where Self.isAllowed(foregroundName, on: backgroundName) {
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

    /// The allowed pairs (docs/ui-ux.md, Apple system label colours). `secondaryLabelColor` is used on every background.
    /// `tertiaryLabelColor` is only used on the token backgrounds, the window and control backgrounds and the first
    /// alternating row colour: on the dark second alternating row it is 4.31:1 under Increase Contrast (white at alpha
    /// 0.498 on white at alpha 0.098 over 32,32,32, which is grey 53.9), so table rows use `.secondary`
    /// (ui_contrast.py fails when a Mac Table column uses `.tertiary`).
    private static func isAllowed(_ foreground: String, on background: String) -> Bool {
        guard foreground == "tertiaryLabelColor" else { return true }
        let tertiaryBackgrounds = ["token ", "windowBackgroundColor", "controlBackgroundColor", "alternatingContentBackgroundColors[0]"]
        return tertiaryBackgrounds.contains { background.hasPrefix($0) }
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
