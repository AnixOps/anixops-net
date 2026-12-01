import AppKit
import SwiftUI

/// A minimal macOS app for the accessibility audit's "Parent/Child mismatch" with no element (issue #377): plain
/// SwiftUI, none of the product's code. `-ReproPage form|table|toolbar` picks the detail page. `-ReproFlags a,b,c` turns
/// on features of the product's structure that the bare app does not have, one switch each (`Repro.flags`); the tests
/// audit the bare app, every switch alone, and all of them together.
///
/// The scene-level switches (singleWindow, settings, window2, commands) are not conditions inside a scene builder: one
/// `App` type exists for each, and `ReproMain` starts the one the switches name. With several of them on, the
/// switches' combination is `FullApp` (all four); any other combination starts the first one named in this order:
/// singleWindow, settings, window2, commands. The other switches are view modifiers that do nothing when off.
enum Repro {
    /// The switches: settings, window2, singleWindow, commands, menuExtraMenu, touchBarOff, statusInset, searchable,
    /// subtitle, labeledContainer, toggleSwitch, colorScheme, minFrame, sheets, overlay, sidebarToolbar, toolbarMenu,
    /// toolbarPicker, disclosure, cellContain, statusInsetNoToggle, statusInsetToggleOnly, statusVStack, detailInset.
    static let flags = Set((UserDefaults.standard.string(forKey: "ReproFlags") ?? "").split(separator: ",").map(String.init))

    static func on(_ flag: String) -> Bool {
        flags.contains(flag)
    }
}

@main
enum ReproMain {
    static func main() {
        let scenes = ["singleWindow", "settings", "window2", "commands"]
        if scenes.allSatisfy({ Repro.on($0) }) {
            FullApp.main()
        } else if Repro.on("singleWindow") {
            SingleWindowApp.main()
        } else if Repro.on("settings") {
            SettingsApp.main()
        } else if Repro.on("window2") {
            DashboardApp.main()
        } else if Repro.on("commands") {
            CommandsApp.main()
        } else {
            BareApp.main()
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

// MARK: - Apps

struct BareApp: App {
    @NSApplicationDelegateAdaptor(ReproDelegate.self) private var delegate

    var body: some Scene {
        WindowGroup {
            ReproRoot()
        }
        ReproMenuBar()
    }
}

struct SingleWindowApp: App {
    @NSApplicationDelegateAdaptor(ReproDelegate.self) private var delegate

    var body: some Scene {
        Window("Repro", id: "main") {
            ReproRoot()
        }
        .defaultSize(width: 1240, height: 800)
        ReproMenuBar()
    }
}

struct SettingsApp: App {
    @NSApplicationDelegateAdaptor(ReproDelegate.self) private var delegate

    var body: some Scene {
        WindowGroup {
            ReproRoot()
        }
        ReproSettings()
        ReproMenuBar()
    }
}

struct DashboardApp: App {
    @NSApplicationDelegateAdaptor(ReproDelegate.self) private var delegate

    var body: some Scene {
        WindowGroup {
            ReproRoot()
        }
        ReproDashboard()
        ReproMenuBar()
    }
}

struct CommandsApp: App {
    @NSApplicationDelegateAdaptor(ReproDelegate.self) private var delegate

    var body: some Scene {
        WindowGroup {
            ReproRoot()
        }
        .commands {
            ReproCommands()
        }
        ReproMenuBar()
    }
}

struct FullApp: App {
    @NSApplicationDelegateAdaptor(ReproDelegate.self) private var delegate

    var body: some Scene {
        Window("Repro", id: "main") {
            ReproRoot()
        }
        .defaultSize(width: 1240, height: 800)
        .commands {
            ReproCommands()
        }
        ReproDashboard()
        ReproSettings()
        ReproMenuBar()
    }
}

// MARK: - Scenes

private struct ReproSettings: Scene {
    var body: some Scene {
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
}

private struct ReproDashboard: Scene {
    var body: some Scene {
        Window("Dashboard", id: "dashboard") {
            Text("Dashboard")
                .frame(minWidth: 300, minHeight: 200)
        }
        .defaultSize(width: 760, height: 560)
    }
}

/// The menu bar item is inserted only with the menuExtraMenu switch.
private struct ReproMenuBar: Scene {
    var body: some Scene {
        MenuBarExtra(isInserted: .constant(Repro.on("menuExtraMenu"))) {
            ReproMenuContent()
        } label: {
            ReproMenuLabel()
        }
    }
}

private struct ReproMenuLabel: View {
    var body: some View {
        Image(systemName: "circle")
            .accessibilityLabel("Repro")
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

// MARK: - View switches

/// Each switch is a modifier whose body does nothing when the switch is off.
private struct ContainerModifier: ViewModifier {
    let flag: String
    let label: String

    func body(content: Content) -> some View {
        if Repro.on(flag) {
            content
                .accessibilityElement(children: .contain)
                .accessibilityLabel(label)
        } else {
            content
        }
    }
}

private struct SubtitleModifier: ViewModifier {
    func body(content: Content) -> some View {
        if Repro.on("subtitle") {
            content.navigationSubtitle("3 items")
        } else {
            content
        }
    }
}

private struct SearchModifier: ViewModifier {
    @Binding var query: String

    func body(content: Content) -> some View {
        if Repro.on("searchable") {
            content.searchable(text: $query, prompt: "Search")
        } else {
            content
        }
    }
}

private struct ToolbarMenuModifier: ViewModifier {
    func body(content: Content) -> some View {
        if Repro.on("toolbarMenu") {
            content.toolbar {
                ToolbarItem {
                    Menu {
                        Button("One") {}
                        Button("Two") {}
                    } label: {
                        Label("More", systemImage: "ellipsis.circle")
                    }
                }
            }
        } else {
            content
        }
    }
}

private struct ToolbarPickerModifier: ViewModifier {
    @Binding var mode: Int

    func body(content: Content) -> some View {
        if Repro.on("toolbarPicker") {
            content.toolbar {
                ToolbarItem {
                    Picker("Mode", selection: $mode) {
                        Text("Rule").tag(0)
                        Text("Global").tag(1)
                    }
                    .pickerStyle(.menu)
                }
            }
        } else {
            content
        }
    }
}

private struct WindowModifier: ViewModifier {
    func body(content: Content) -> some View {
        if Repro.on("minFrame") {
            content.frame(minWidth: 900, minHeight: 560)
        } else {
            content
        }
    }
}

private struct SwitchStyleModifier: ViewModifier {
    func body(content: Content) -> some View {
        if Repro.on("toggleSwitch") {
            content.toggleStyle(.switch)
        } else {
            content
        }
    }
}

private struct SchemeModifier: ViewModifier {
    func body(content: Content) -> some View {
        if Repro.on("colorScheme") {
            content.preferredColorScheme(.light)
        } else {
            content
        }
    }
}

private struct SheetsModifier: ViewModifier {
    func body(content: Content) -> some View {
        if Repro.on("sheets") {
            content
                .sheet(isPresented: .constant(false)) { Text("Sheet") }
                .sheet(isPresented: .constant(false)) { Text("Other sheet") }
        } else {
            content
        }
    }
}

private struct OverlayModifier: ViewModifier {
    let query: String

    func body(content: Content) -> some View {
        if Repro.on("overlay") {
            content.overlay {
                if query == "never shown" {
                    Text("Overlay")
                }
            }
        } else {
            content
        }
    }
}

/// The sidebar's status row in four forms: statusInset (a `safeAreaInset` with a dot, text and a switch), statusInsetNoToggle
/// (the inset without the switch), statusInsetToggleOnly (the inset with only the switch) and statusVStack (the same row
/// below the list in a stack, no inset).
private struct StatusInsetModifier: ViewModifier {
    @Binding var connected: Bool

    private var row: some View {
        HStack {
            Image(systemName: "circle.fill")
            Text("Connected")
            Spacer()
            Toggle("Connection", isOn: $connected)
                .labelsHidden()
                .toggleStyle(.switch)
        }
        .padding(10)
    }

    func body(content: Content) -> some View {
        if Repro.on("statusInset") {
            content.safeAreaInset(edge: .bottom) {
                row
            }
        } else if Repro.on("statusInsetNoToggle") {
            content.safeAreaInset(edge: .bottom) {
                HStack {
                    Image(systemName: "circle.fill")
                    Text("Connected")
                    Spacer()
                }
                .padding(10)
            }
        } else if Repro.on("statusInsetToggleOnly") {
            content.safeAreaInset(edge: .bottom) {
                Toggle("Connection", isOn: $connected)
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .padding(10)
            }
        } else if Repro.on("statusVStack") {
            VStack(spacing: 0) {
                content
                row
            }
        } else {
            content
        }
    }
}

/// The switch-only inset (statusInsetToggleOnly) with the Toggle written in other ways, one switch each:
/// toggleVisibleLabel (no labelsHidden), toggleEmptyTitleA11y (empty title and an accessibility label),
/// toggleHiddenA11y (labelsHidden and an accessibility label), toggleClosureLabelHidden (label in a closure, hidden),
/// toggleInForm (the hidden-label switch inside a Form) and toggleCheckbox (hidden label, default style).
private struct ToggleVariantModifier: ViewModifier {
    @Binding var connected: Bool

    func body(content: Content) -> some View {
        if let variant = LayoutToggle.active(row: false) {
            content.safeAreaInset(edge: .bottom) {
                LayoutToggle(variant: variant, isOn: $connected)
                    .padding(10)
            }
        } else if Repro.on("toggleVisibleLabel") {
            content.safeAreaInset(edge: .bottom) {
                Toggle("Connection", isOn: $connected)
                    .toggleStyle(.switch)
                    .padding(10)
            }
        } else if Repro.on("toggleEmptyTitleA11y") {
            content.safeAreaInset(edge: .bottom) {
                Toggle("", isOn: $connected)
                    .accessibilityLabel("Connection")
                    .toggleStyle(.switch)
                    .padding(10)
            }
        } else if Repro.on("toggleEmptyViewLabelA11y") {
            content.safeAreaInset(edge: .bottom) {
                Toggle(isOn: $connected) {
                    EmptyView()
                }
                .accessibilityLabel("Connection")
                .toggleStyle(.switch)
                .padding(10)
            }
        } else if Repro.on("toggleHiddenA11y") {
            content.safeAreaInset(edge: .bottom) {
                Toggle("Connection", isOn: $connected)
                    .labelsHidden()
                    .accessibilityLabel("Connection")
                    .toggleStyle(.switch)
                    .padding(10)
            }
        } else if Repro.on("toggleClosureLabelHidden") {
            content.safeAreaInset(edge: .bottom) {
                Toggle(isOn: $connected) {
                    Text("Connection")
                }
                .labelsHidden()
                .toggleStyle(.switch)
                .padding(10)
            }
        } else if Repro.on("toggleInForm") {
            content.safeAreaInset(edge: .bottom) {
                Form {
                    Toggle("Connection", isOn: $connected)
                        .labelsHidden()
                        .toggleStyle(.switch)
                }
                .formStyle(.grouped)
                .frame(height: 80)
            }
        } else if Repro.on("toggleCheckbox") {
            content.safeAreaInset(edge: .bottom) {
                Toggle("Connection", isOn: $connected)
                    .labelsHidden()
                    .padding(10)
            }
        } else {
            content
        }
    }
}

/// A line of text in an inset at the foot of the detail area, like the pages' status bars.
private struct DetailInsetModifier: ViewModifier {
    func body(content: Content) -> some View {
        if Repro.on("detailInset") {
            content.safeAreaInset(edge: .bottom, spacing: 0) {
                Text("3 items")
                    .padding(8)
            }
        } else {
            content
        }
    }
}

private struct SidebarToolbarModifier: ViewModifier {
    func body(content: Content) -> some View {
        if Repro.on("sidebarToolbar") {
            content.toolbar {
                ToolbarItem {
                    Button {} label: {
                        Label("Import", systemImage: "plus")
                    }
                }
            }
        } else {
            content
        }
    }
}

// MARK: - Toggle layout variants

/// The switch written six ways, to find a form the accessibility audit passes whose layout equals the hidden-label form's.
/// Each keeps `.toggleStyle(.switch)` and the accessibility label; the control is findable by `repro-toggle`.
private struct LayoutToggle: View {
    static let variants = [
        "toggleLabelsHiddenRef", "toggleEmptyTitle", "toggleZeroWidthText", "toggleClearZero", "toggleEmptyTitleFixed",
        "toggleHiddenTextZero", "toggleLabelsHiddenRepresentation", "toggleLabelsHiddenRepresentationEmpty",
    ]

    /// The variant named by the switches, in the sidebar (`<name>`) or in a row of the detail (`<name>InRow`).
    static func active(row: Bool) -> String? {
        variants.first { Repro.on($0 + (row ? "InRow" : "")) }
    }

    let variant: String
    @Binding var isOn: Bool

    var body: some View {
        control
            .accessibilityIdentifier("repro-toggle")
    }

    @ViewBuilder
    private var control: some View {
        switch variant {
        case "toggleLabelsHiddenRef":
            Toggle("Connection", isOn: $isOn)
                .labelsHidden()
                .accessibilityLabel("Connection")
                .toggleStyle(.switch)
        case "toggleEmptyTitle":
            Toggle("", isOn: $isOn)
                .accessibilityLabel("Connection")
                .toggleStyle(.switch)
        case "toggleZeroWidthText":
            Toggle(isOn: $isOn) {
                Text("").frame(width: 0)
            }
            .accessibilityLabel("Connection")
            .toggleStyle(.switch)
        case "toggleClearZero":
            Toggle(isOn: $isOn) {
                Color.clear.frame(width: 0, height: 0)
            }
            .accessibilityLabel("Connection")
            .toggleStyle(.switch)
        case "toggleEmptyTitleFixed":
            Toggle("", isOn: $isOn)
                .fixedSize()
                .accessibilityLabel("Connection")
                .toggleStyle(.switch)
        case "toggleLabelsHiddenRepresentation":
            // The reference picture; the accessibility tree is the clean form's.
            Toggle("Connection", isOn: $isOn)
                .labelsHidden()
                .toggleStyle(.switch)
                .accessibilityRepresentation {
                    Toggle("Connection", isOn: $isOn)
                        .toggleStyle(.switch)
                }
        case "toggleLabelsHiddenRepresentationEmpty":
            Toggle("Connection", isOn: $isOn)
                .labelsHidden()
                .toggleStyle(.switch)
                .accessibilityRepresentation {
                    Toggle("", isOn: $isOn)
                        .accessibilityLabel("Connection")
                        .toggleStyle(.switch)
                }
        default:
            Toggle(isOn: $isOn) {
                Text("Connection").hidden().frame(width: 0)
            }
            .accessibilityLabel("Connection")
            .toggleStyle(.switch)
        }
    }
}

// MARK: - Control variants

/// The detail page replaced by one control written one way (the switches below, each alone). Not used when none is on.
private struct ControlVariantPage: View {
    static let flags = [
        "menuPickerLabelsHidden", "menuPickerVisibleLabel", "segmentedPickerLabelsHidden", "textFieldVerticalAxis",
        "textFieldVerticalAxisLabelsHidden", "textFieldVerticalAxisInForm", "textFieldSingleLineInForm",
        "textFieldPlainStyle", "textFieldPlainStyleFocused", "secureFieldInForm", "pickerInForm",
        "buttonFocused", "listFocused", "secureFieldFocused", "textFieldRoundedFocusedInSheet",
        "progressLinearSmall", "progressLinearNoLabel", "menuPickerFixedSize", "segmentedFixedSize", "toolbarMenuLabel",
        "safeAreaStatusBarText",
    ] + LayoutToggle.variants.map { $0 + "InRow" }

    static var active: String? {
        flags.first { Repro.on($0) }
    }

    let flag: String
    @State private var choice = 0
    @State private var text = ""
    @State private var secret = ""
    @State private var sheet = false
    @State private var on = true
    @FocusState private var focused: Bool

    private var options: some View {
        Group {
            Text("Rule").tag(0)
            Text("Global").tag(1)
            Text("Direct").tag(2)
        }
    }

    @ViewBuilder
    var body: some View {
        if flag.hasSuffix("InRow") {
            // A table-like row: a name and the switch at the trailing edge.
            HStack {
                Text("Name")
                Spacer()
                LayoutToggle(variant: String(flag.dropLast("InRow".count)), isOn: $on)
            }
            .padding()
            .frame(width: 360)
        } else {
            variantBody
        }
    }

    @ViewBuilder
    private var variantBody: some View {
        switch flag {
        case "progressLinearSmall":
            VStack {
                ProgressView(value: 0.4)
                    .progressViewStyle(.linear)
                    .controlSize(.small)
                    .frame(width: 120)
                    .accessibilityLabel("Used")
            }
        case "progressLinearNoLabel":
            VStack {
                ProgressView(value: 0.4)
                    .progressViewStyle(.linear)
                    .controlSize(.small)
                    .frame(width: 120)
            }
        case "menuPickerFixedSize":
            VStack {
                Picker("Node", selection: $choice) { options }
                    .pickerStyle(.menu)
                    .labelsHidden()
                    .fixedSize()
            }
        case "segmentedFixedSize":
            VStack {
                Picker("Mode", selection: $choice) { options }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
            }
        case "toolbarMenuLabel":
            VStack {
                Text("Page")
            }
            .toolbar {
                ToolbarItem {
                    Menu {
                        Button("Reset") {}
                    } label: {
                        Label("More", systemImage: "ellipsis.circle")
                    }
                }
            }
        case "safeAreaStatusBarText":
            VStack {
                Text("Page")
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .safeAreaInset(edge: .bottom, spacing: 0) {
                Text("3 items")
                    .padding(8)
            }
        case "buttonFocused":
            VStack {
                Button("Go") {}
                    .focused($focused)
            }
            .onAppear {
                focused = true
            }
        case "listFocused":
            List {
                Text("One")
                Text("Two")
            }
            .focused($focused)
            .onAppear {
                focused = true
            }
        case "secureFieldFocused":
            VStack {
                SecureField("Password", text: $secret)
                    .focused($focused)
            }
            .onAppear {
                focused = true
            }
        case "textFieldRoundedFocusedInSheet":
            Text("Page")
                .onAppear {
                    sheet = true
                }
                .sheet(isPresented: $sheet) {
                    Form {
                        TextField("Reason", text: $text)
                            .textFieldStyle(.roundedBorder)
                            .focused($focused)
                    }
                    .padding()
                    .frame(width: 360, height: 200)
                    .onAppear {
                        focused = true
                    }
                }
        case "menuPickerLabelsHidden":
            VStack {
                Picker("Node", selection: $choice) { options }
                    .pickerStyle(.menu)
                    .labelsHidden()
                    .fixedSize()
            }
        case "menuPickerVisibleLabel":
            VStack {
                Picker("Node", selection: $choice) { options }
                    .pickerStyle(.menu)
                    .fixedSize()
            }
        case "segmentedPickerLabelsHidden":
            VStack {
                Picker("Mode", selection: $choice) { options }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
            }
        case "textFieldVerticalAxis":
            VStack {
                TextField("Reason", text: $text, axis: .vertical)
                    .lineLimit(3...6)
            }
        case "textFieldVerticalAxisLabelsHidden":
            VStack {
                TextField("Reason", text: $text, axis: .vertical)
                    .lineLimit(3...6)
                    .labelsHidden()
            }
        case "textFieldVerticalAxisInForm":
            Form {
                TextField("Reason", text: $text, axis: .vertical)
                    .lineLimit(3...6)
            }
            .formStyle(.grouped)
        case "textFieldSingleLineInForm":
            Form {
                TextField("Name", text: $text)
            }
            .formStyle(.grouped)
        case "textFieldPlainStyle":
            VStack {
                TextField("Search", text: $text)
                    .textFieldStyle(.plain)
            }
        case "textFieldPlainStyleFocused":
            VStack {
                TextField("Search", text: $text)
                    .textFieldStyle(.plain)
                    .focused($focused)
            }
            .onAppear {
                focused = true
            }
        case "secureFieldInForm":
            Form {
                SecureField("Password", text: $secret)
            }
            .formStyle(.grouped)
        default:
            Form {
                Picker("Mode", selection: $choice) { options }
            }
            .formStyle(.grouped)
        }
    }
}

// MARK: - Content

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

private struct ReproCell: View {
    let text: String

    var body: some View {
        if Repro.on("cellContain") {
            Text(text)
                .accessibilityElement(children: .contain)
        } else {
            Text(text)
        }
    }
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
                    .modifier(ContainerModifier(flag: "labeledContainer", label: "Content"))
                    .modifier(DetailInsetModifier())
                    .modifier(SubtitleModifier())
                    .modifier(SearchModifier(query: $query))
                    .modifier(ToolbarMenuModifier())
                    .modifier(ToolbarPickerModifier(mode: $mode))
            }
        }
        .modifier(WindowModifier())
        .modifier(SwitchStyleModifier())
        .modifier(SchemeModifier())
        .modifier(SheetsModifier())
        .modifier(OverlayModifier(query: query))
    }

    private var sidebar: some View {
        sidebarList
            .listStyle(.sidebar)
            .modifier(StatusInsetModifier(connected: $first))
            .modifier(ToggleVariantModifier(connected: $first))
            .modifier(SidebarToolbarModifier())
            .modifier(ContainerModifier(flag: "labeledContainer", label: "Sidebar"))
    }

    private var sidebarList: some View {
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
    }

    @ViewBuilder
    private var detail: some View {
        switch selection ?? .form {
        case .form:
            if let flag = ControlVariantPage.active {
                ControlVariantPage(flag: flag)
                    .navigationTitle("Form")
            } else {
                formPage
                    .navigationTitle("Form")
            }
        case .table:
            Table(rows) {
                TableColumn("Name") { ReproCell(text: $0.name) }
                TableColumn("Value") { ReproCell(text: $0.value) }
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

    private var formPage: some View {
        Form {
            Toggle("First setting", isOn: $first)
            Toggle("Second setting", isOn: $second)
            LabeledContent("Name", value: "Value")
        }
        .formStyle(.grouped)
    }
}
