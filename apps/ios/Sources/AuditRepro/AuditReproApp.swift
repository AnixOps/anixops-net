import AppKit
import SwiftUI

/// A minimal macOS app for the accessibility audit's "Parent/Child mismatch" with no element (issue #377): plain
/// SwiftUI, none of the product's code. `-ReproPage form|table|toolbar` picks the detail page. `-ReproFlags a,b,c` turns
/// on features of the product's structure that the bare app does not have, one switch each (`Repro.flags`); the tests
/// audit the bare app, every switch alone, and all of them together. `-ReproMenuBar YES` adds a bare `MenuBarExtra`.
enum Repro {
    /// The switches: settings, window2, singleWindow, resizability, commands, menuExtraMenu, touchBarOff, statusInset,
    /// searchable, subtitle, labeledContainer, toggleSwitch, colorScheme, minFrame, sheets, overlay, sidebarToolbar,
    /// toolbarMenu, toolbarPicker, disclosure, cellContain.
    static let flags = Set((UserDefaults.standard.string(forKey: "ReproFlags") ?? "").split(separator: ",").map(String.init))

    static func on(_ flag: String) -> Bool {
        flags.contains(flag)
    }
}

extension View {
    /// Applies `transform` only when the switch is on.
    @ViewBuilder
    fileprivate func when<Content: View>(_ flag: String, _ transform: (Self) -> Content) -> some View {
        if Repro.on(flag) {
            transform(self)
        } else {
            self
        }
    }
}

/// The product's delegate adds nothing visible; this one is present in every variant (the adaptor cannot be switched).
final class ReproDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        if Repro.on("touchBarOff") {
            NSApplication.shared.isAutomaticCustomizeTouchBarMenuItemEnabled = false
        }
    }
}

@main
struct AuditReproApp: App {
    @NSApplicationDelegateAdaptor(ReproDelegate.self) private var delegate

    var body: some Scene {
        mainScene
        if Repro.on("window2") {
            Window("Dashboard", id: "dashboard") {
                Text("Dashboard")
                    .frame(minWidth: 300, minHeight: 200)
            }
            .defaultSize(width: 760, height: 560)
        }
        if Repro.on("settings") {
            Settings {
                Form {
                    Toggle("Setting", isOn: .constant(true))
                    LabeledContent("Name", value: "Value")
                }
                .formStyle(.grouped)
                .frame(width: 420)
            }
            .windowResizability(.contentSize)
        }
        MenuBarExtra(isInserted: .constant(UserDefaults.standard.bool(forKey: "ReproMenuBar") || Repro.on("menuExtraMenu"))) {
            if Repro.on("menuExtraMenu") {
                ReproMenuContent()
            } else {
                Button("Quit") {
                    NSApplication.shared.terminate(nil)
                }
            }
        } label: {
            Image(systemName: "circle")
                .when("menuExtraMenu") { $0.accessibilityLabel("Repro") }
        }
    }

    @SceneBuilder
    private var mainScene: some Scene {
        if Repro.on("singleWindow") {
            Window("Repro", id: "main") {
                ReproRoot()
            }
            .defaultSize(width: 1240, height: 800)
            .commands { ReproCommands() }
        } else {
            WindowGroup {
                ReproRoot()
            }
            .commands { ReproCommands() }
        }
    }
}

private struct ReproMenuContent: View {
    @State private var mode = 0

    var body: some View {
        Button("Connect") {}
        Divider()
        Picker("Mode", selection: $mode) {
            Text("Rule").tag(0)
            Text("Global").tag(1)
            Text("Direct").tag(2)
        }
        Button("Open") {}
        Divider()
        Button("Quit") {
            NSApplication.shared.terminate(nil)
        }
    }
}

private struct ReproCommands: Commands {
    var body: some Commands {
        if Repro.on("commands") {
            CommandGroup(replacing: .newItem) {
                Button("Import") {}
                    .keyboardShortcut("i")
            }
            CommandGroup(before: .sidebar) {
                Button("Show Sidebar Item") {}
            }
            CommandMenu("Go") {
                Button("Overview") {}
                    .keyboardShortcut("1")
                Button("Requests") {}
                    .keyboardShortcut("2")
            }
            CommandGroup(replacing: .help) {
                Button("Help") {}
            }
        }
    }
}

private enum ReproPage: String, CaseIterable, Identifiable {
    case form
    case table
    case toolbar

    var id: String { rawValue }
}

private struct ReproRow: Identifiable {
    let id: Int
    let name: String
    let value: String
}

private struct ReproRoot: View {
    @State private var selection: ReproPage? = ReproPage(rawValue: UserDefaults.standard.string(forKey: "ReproPage") ?? "") ?? .form
    @State private var first = true
    @State private var second = false
    @State private var query = ""
    @State private var mode = 0
    @State private var open = true
    private let rows = [
        ReproRow(id: 1, name: "One", value: "a"),
        ReproRow(id: 2, name: "Two", value: "b"),
        ReproRow(id: 3, name: "Three", value: "c"),
    ]

    var body: some View {
        NavigationSplitView {
            sidebar
        } detail: {
            NavigationStack {
                detail
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .when("labeledContainer") {
                        $0.accessibilityElement(children: .contain).accessibilityLabel("Content")
                    }
                    .when("subtitle") { $0.navigationSubtitle("3 items") }
                    .when("searchable") { $0.searchable(text: $query, prompt: "Search") }
                    .when("toolbarMenu") {
                        $0.toolbar {
                            ToolbarItem {
                                Menu {
                                    Button("One") {}
                                    Button("Two") {}
                                } label: {
                                    Label("More", systemImage: "ellipsis.circle")
                                }
                            }
                        }
                    }
                    .when("toolbarPicker") {
                        $0.toolbar {
                            ToolbarItem {
                                Picker("Mode", selection: $mode) {
                                    Text("Rule").tag(0)
                                    Text("Global").tag(1)
                                }
                                .pickerStyle(.menu)
                            }
                        }
                    }
            }
        }
        .when("minFrame") { $0.frame(minWidth: 900, minHeight: 560) }
        .when("toggleSwitch") { $0.toggleStyle(.switch) }
        .when("colorScheme") { $0.preferredColorScheme(.light) }
        .when("sheets") {
            $0.sheet(isPresented: .constant(false)) { Text("Sheet") }
                .sheet(isPresented: .constant(false)) { Text("Other sheet") }
        }
        .when("overlay") {
            $0.overlay {
                if query == "never shown" {
                    Text("Overlay")
                }
            }
        }
    }

    @ViewBuilder
    private var sidebar: some View {
        List(selection: $selection) {
            if Repro.on("disclosure") {
                DisclosureGroup(isExpanded: $open) {
                    ForEach(ReproPage.allCases) { page in
                        Text(page.rawValue.capitalized).tag(page)
                    }
                } label: {
                    Text("Pages")
                }
            } else {
                ForEach(ReproPage.allCases) { page in
                    Text(page.rawValue.capitalized).tag(page)
                }
            }
        }
        .listStyle(.sidebar)
        .when("statusInset") {
            $0.safeAreaInset(edge: .bottom) {
                HStack {
                    Image(systemName: "circle.fill")
                    Text("Connected")
                    Spacer()
                    Toggle("Connection", isOn: $first)
                        .labelsHidden()
                        .toggleStyle(.switch)
                }
                .padding(10)
            }
        }
        .when("sidebarToolbar") {
            $0.toolbar {
                ToolbarItem {
                    Button {} label: {
                        Label("Import", systemImage: "plus")
                    }
                }
            }
        }
        .when("labeledContainer") {
            $0.accessibilityElement(children: .contain).accessibilityLabel("Sidebar")
        }
    }

    @ViewBuilder
    private var detail: some View {
        switch selection ?? .form {
        case .form:
            formPage
                .navigationTitle("Form")
        case .table:
            Table(rows) {
                TableColumn("Name") { cell(Text($0.name)) }
                TableColumn("Value") { cell(Text($0.value)) }
            }
            .inspector(isPresented: .constant(true)) {
                Text("Inspector")
            }
            .navigationTitle("Table")
        case .toolbar:
            formPage
                .toolbar {
                    ToolbarItem {
                        Button("First") {}
                    }
                    ToolbarItem {
                        Button("Second") {}
                    }
                }
                .navigationTitle("Toolbar")
        }
    }

    /// The product wraps every table cell in a labelled container (`TableCellContent`).
    @ViewBuilder
    private func cell(_ content: some View) -> some View {
        if Repro.on("cellContain") {
            content.accessibilityElement(children: .contain)
        } else {
            content
        }
    }

    private var formPage: some View {
        Form {
            Toggle("First setting", isOn: $first)
            Toggle("Second setting", isOn: $second)
            LabeledContent("Name", value: "Value")
        }
        .formStyle(.grouped)
    }
}
