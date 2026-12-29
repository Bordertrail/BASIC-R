// App Intents requires Swift declarations. All live targets are resolved in
// the workbench on the main thread at execution time, never from entity text.
import AppIntents
import Foundation
import UniformTypeIdentifiers

enum ShortcutFailure: Error, LocalizedError, CustomLocalizedStringResourceConvertible {
    case appUnavailable, surfaceNotFound, permissionDenied, readOnly, unavailable

    init(_ status: WBIntentStatus) {
        switch status {
        case .appUnavailable: self = .appUnavailable
        case .surfaceNotFound: self = .surfaceNotFound
        case .permissionDenied: self = .permissionDenied
        case .readOnly: self = .readOnly
        default: self = .unavailable
        }
    }

    var localizedStringResource: LocalizedStringResource {
        let zh = Locale.preferredLanguages.first?.hasPrefix("zh") == true
        switch self {
        case .appUnavailable:
            return zh ? "BASIC-R 尚未完成初始化。" : "BASIC-R isn't properly initialized."
        case .surfaceNotFound:
            return zh ? "终端已不存在。" : "The terminal no longer exists."
        case .permissionDenied:
            return zh ? "BASIC-R 不允许快捷指令访问。" : "BASIC-R doesn't allow Shortcuts."
        case .readOnly:
            return zh ? "终端处于只读模式。" : "The terminal is read-only."
        case .unavailable:
            return zh ? "BASIC-R 无法完成此操作。" : "BASIC-R could not complete the request."
        }
    }
    var errorDescription: String? { String(localized: localizedStringResource) }
}
typealias Row = [String:String]
@MainActor
private func request(_ op: String, _ target: TerminalEntity? = nil, _ fields: [String:Any] = [:]) async throws -> [Row] {
    var args = fields
    args["op"] = op
    args["id"] = target?.id
    return try await withCheckedThrowingContinuation { reply in
        wb_intent_request(args) { result, status in
            if status == .success, let result { reply.resume(returning:result) }
            else { reply.resume(throwing:ShortcutFailure(status)) }
        }
    }
}

struct TerminalEntity: AppEntity {
    static let typeDisplayRepresentation = TypeDisplayRepresentation(name:"Terminal")
    static let defaultQuery = TerminalQuery()
    let id: String
    @Property(title:"Title") var title: String
    @Property(title:"Working Directory") var workingDirectory: String?
    @Property(title:"PID") var pid: Int?
    @Property(title:"TTY") var tty: String?
    @Property(title:"Kind") var kind: Kind
    @MainActor var displayRepresentation: DisplayRepresentation {
        var result = DisplayRepresentation(title:"\(title)")
        if let data = wb_intent_thumbnail(id) { result.image = .init(data:data) }
        return result
    }
    // PTY startup can publish the title and directory after the window exists.
    // Wait up to one second, following only the exact newly-created surface.
    @MainActor static func created(_ row:Row) async throws -> Self {
        var current = row
        let target = Self(row)
        let deadline = ContinuousClock.now.advanced(by:.seconds(1))
        while current["ready"] != "1" && ContinuousClock.now < deadline {
            try await Task.sleep(nanoseconds:50_000_000)
            guard let update = try await request("entity",target).first else {
                throw ShortcutFailure.unavailable
            }
            current = update
        }
        return Self(current)
    }
    init(_ row:Row) {
        id = row["id"]!
        title = row["title"] ?? "Terminal"
        workingDirectory = row["directory"]
        pid = row["pid"].flatMap(Int.init)
        tty = row["tty"]
        kind = row["kind"] == "quick" ? .quick : .normal
    }
}
struct TerminalQuery: EnumerableEntityQuery, EntityStringQuery {
    func allEntities() async throws -> [TerminalEntity] { try await request("list").map(TerminalEntity.init) }
    func entities(for identifiers:[String]) async throws -> [TerminalEntity] {
        let wanted = Set(identifiers.compactMap(UUID.init(uuidString:)))
        return try await allEntities().filter { terminal in
            UUID(uuidString:terminal.id).map(wanted.contains) ?? false
        }
    }
    func entities(matching string:String) async throws -> [TerminalEntity] {
        try await allEntities().filter { $0.title.localizedCaseInsensitiveContains(string) }
    }
    func suggestedEntities() async throws -> [TerminalEntity] { try await allEntities() }
}
@available(macOS 14.0, *)
struct CommandEntity: AppEntity {
    static let typeDisplayRepresentation = TypeDisplayRepresentation(name:"Command Palette Command")
    static let defaultQuery = CommandQuery()
    let id:String
    @Property(title:"Title") var title:String
    @Property(title:"Description") var description:String
    @Property(title:"Action") var action:String
    var displayRepresentation:DisplayRepresentation { DisplayRepresentation(title:"\(title)",subtitle:"\(description)") }
    // BASIC stores the UUID separately from the case-sensitive action key.
    // A key may itself contain colons. Preserve everything after the first.
    static func splitID(_ id: String) -> (UUID, String)? {
        let parts = id.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[1].isEmpty,
              let terminal = UUID(uuidString: String(parts[0])) else { return nil }
        return (terminal, String(parts[1]))
    }
    init(_ target:String,_ row:Row){
        id=target+":"+row["id"]!
        title=row["title"]!
        description=row["description"] ?? ""
        action=row["action"]!
    }
}
@available(macOS 14.0, *)
struct CommandQuery: EntityQuery {
    @IntentParameterDependency<CommandPaletteIntent>(\.$terminal) var intent
    @MainActor func suggestedEntities() async throws -> [CommandEntity] {
        try await suggestions(for: intent?.terminal)
    }
    @MainActor func suggestions(for selected: TerminalEntity?) async throws -> [CommandEntity] {
        guard let selected,
              let target = try await TerminalQuery().entities(for: [selected.id]).first else { return [] }
        return try await request("commands").map { CommandEntity(target.id, $0) }
    }
    @MainActor func entities(for identifiers: [String]) async throws -> [CommandEntity] {
        let ids = identifiers.compactMap(CommandEntity.splitID)
        guard !ids.isEmpty else { return [] }
        let requested = Set(ids.map { $0.0 })
        let live = try await TerminalQuery().entities(for: requested.map(\.uuidString))
        let valid = Set(live.compactMap { UUID(uuidString: $0.id) })
        guard !valid.isEmpty else { return [] }
        let rows = try await request("commands")
        return ids.compactMap { terminal, key in
            guard valid.contains(terminal), let row = rows.first(where: { $0["id"] == key }) else { return nil }
            return CommandEntity(terminal.uuidString, row)
        }
    }
}
@available(macOS 15.0, *)
struct NewTerminalIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { .background }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = false
    static let title:LocalizedStringResource = "New Terminal"
    static let description = IntentDescription("Create a new terminal.")
    @Parameter(title:"Location", description:"The location that the terminal should be created.", default:.window) var location: NewTerminalLocation
    @Parameter(title:"Command", description:"Command to execute within your configured shell.") var command:String?
    @Parameter(title:"Working Directory", description:"The working directory to open in the terminal.", supportedContentTypes:[.folder]) var workingDirectory:IntentFile?
    @Parameter(title:"Environment Variables", description:"Environment variables in `KEY=VALUE` format.",default:[]) var env:[String]
    @Parameter(title:"Parent Terminal", description:"The terminal to inherit the base configuration from.") var parent: TerminalEntity?
    @MainActor func perform() async throws -> some IntentResult & ReturnsValue<TerminalEntity?> {
        let url = workingDirectory?.fileURL
        if workingDirectory != nil && url?.isFileURL != true { throw ShortcutFailure.unavailable }
        let folder = url.map { $0.hasDirectoryPath ? $0 : $0.deletingLastPathComponent() }
        // Pass the requested command through the configured shell after startup.
        let initial = command.flatMap { $0.isEmpty ? nil : $0 + "; exit\n" } ?? ""
        let rows = try await request(location.rawValue,parent,["initialInput":initial,"workingDirectory":folder?.path ?? "","environmentVariables":env.filter { $0.contains("=") }])
        guard let row = rows.first else { return .result(value:nil) }
        return .result(value:try await TerminalEntity.created(row))
    }
}
struct QuickTerminalIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { .background }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = false
    static let title:LocalizedStringResource = "Open the Quick Terminal"
    static let description = IntentDescription("Open the Quick Terminal. If it is already open, then do nothing.")
    @MainActor func perform() async throws -> some IntentResult & ReturnsValue<[TerminalEntity]> {
        let rows = try await request("quick")
        if rows.first?["newQuick"] == "1", let row = rows.first {
            let primary = try await TerminalEntity.created(row)
            return .result(value:[primary] + rows.dropFirst().map(TerminalEntity.init))
        }
        return .result(value:rows.map(TerminalEntity.init))
    }
}
struct GetTerminalDetailsIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { .background }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = false
    static let title:LocalizedStringResource = "Get Details of Terminal"
    @Parameter(title:"Detail", description:"The detail to extract about a terminal.") var detail: TerminalDetail
    @Parameter(title:"Terminal", description:"The terminal to extract information about.") var terminal: TerminalEntity
    static var parameterSummary: some ParameterSummary { Summary("Get \(\.$detail) from \(\.$terminal)") }
    @MainActor func perform() async throws -> some IntentResult & ReturnsValue<String?> {
        switch detail {
        case .title, .workingDirectory:
            // These two properties belong to the entity selected by the
            // workflow. Still check permission on every execution.
            _ = try await request("authorizeDetails")
            return .result(value: detail == .title ? terminal.title : terminal.workingDirectory)
        case .visibleText, .allContents, .selectedText:
            return .result(value:try await request(detail.rawValue,terminal).first?["value"])
        }
    }
}
@available(macOS 14.0, *)
struct CommandPaletteIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { .background }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = false
    static let title:LocalizedStringResource = "Invoke Command Palette Action"
    @Parameter(title:"Terminal", description:"The terminal to base available commands from.") var terminal:TerminalEntity
    @Parameter(title:"Command", description:"The command to invoke.", optionsProvider:CommandQuery()) var command:CommandEntity
    @MainActor func perform() async throws -> some IntentResult & ReturnsValue<Bool> {
        guard let (id, key) = CommandEntity.splitID(command.id),
              id == UUID(uuidString: terminal.id) else { throw ShortcutFailure.unavailable }
        let fields = ["action": command.action, "commandID": id.uuidString + ":" + key]
        return .result(value: try await request("palette", terminal, fields).first?["value"] == "1")
    }
}
struct KeybindIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { [.background, .foreground] }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = true
    static let title:LocalizedStringResource = "Invoke a Keybind Action"
    @Parameter(title:"Terminal", description:"The terminal to invoke the action on.") var terminal:TerminalEntity
    @Parameter(title:"Action", description:"The keybind action to invoke. This can be any valid keybind action you could put in a configuration file.") var action:String
    @MainActor func perform() async throws -> some IntentResult & ReturnsValue<Bool> {
        .result(value:try await request("binding",terminal,["action":action]).first?["value"] == "1")
    }
}
struct FocusTerminalIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { .background }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = false
    static let title:LocalizedStringResource = "Focus Terminal"
    static let description = IntentDescription("Move focus to an existing terminal.")
    @Parameter(title:"Terminal", description:"The terminal to focus.") var terminal:TerminalEntity
    @MainActor func perform() async throws -> some IntentResult {
        _ = try await request("focus",terminal)
        return .result()
    }
}
struct CloseTerminalIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { .background }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = false
    static let title:LocalizedStringResource = "Close Terminal"
    static let description = IntentDescription("Close an existing terminal.")
    @Parameter(title:"Terminal", description:"The terminal to close.") var terminal:TerminalEntity
    @MainActor func perform() async throws -> some IntentResult {
        _ = try await request("close",terminal)
        return .result()
    }
}
struct InputTextIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { [.background, .foreground] }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = true
    static let title:LocalizedStringResource = "Input Text to Terminal"
    @Parameter(title:"Text", description:"The text to input to the terminal. The text will be inputted as if it was pasted.", inputOptions:String.IntentInputOptions(capitalizationType:.none,multiline:true,autocorrect:false,smartQuotes:false,smartDashes:false)) var text:String
    @Parameter(title:"Terminal", description:"The terminal to scope this action to.") var terminal:TerminalEntity
    @MainActor func perform() async throws -> some IntentResult {
        _ = try await request("text",terminal,["text":text])
        return .result()
    }
}
struct KeyEventIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { [.background, .foreground] }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = true
    static let title:LocalizedStringResource = "Send Keyboard Event to Terminal"
    static let description = IntentDescription("Simulate a keyboard event. This will not handle text encoding; use the 'Input Text' action for that.")
    @Parameter(title:"Key", description:"The key to send to the terminal.",default:.enter) var key: Key
    @Parameter(title:"Modifier(s)", description:"The modifiers to send with the key event.", default:[]) var mods:[KeyEventMods]
    @Parameter(title:"Event Type", description:"A key press or release.", default:.press) var action:Action
    @Parameter(title:"Terminal", description:"The terminal to scope this action to.") var terminal:TerminalEntity
    @MainActor func perform() async throws -> some IntentResult {
        _ = try await request("key",terminal,["key":key.rawValue,"modifiers":mods.map(\.rawValue).joined(separator:","),"action":action.rawValue])
        return .result()
    }
}
struct MouseButtonIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { [.background, .foreground] }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = true
    static let title:LocalizedStringResource = "Send Mouse Button Event to Terminal"
    @Parameter(title:"Button", description:"The mouse button to press or release.",default:.left) var button:MouseButton
    @Parameter(title:"Action", description:"Whether to press or release the button.",default:.press) var action:MouseState
    @Parameter(title:"Modifier(s)", description:"The modifiers to send with the mouse event.",default:[]) var mods:[KeyEventMods]
    @Parameter(title:"Terminal", description:"The terminal to scope this action to.") var terminal:TerminalEntity
    @MainActor func perform() async throws -> some IntentResult {
        _ = try await request("button",terminal,["button":button.rawValue,"modifiers":mods.map(\.rawValue).joined(separator:","),"action":action.rawValue])
        return .result()
    }
}
struct MousePosIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { [.background, .foreground] }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = true
    static let title:LocalizedStringResource = "Send Mouse Position Event to Terminal"
    static let description = IntentDescription("Send a mouse position event to the terminal. This reports the cursor position for mouse tracking.")
    @Parameter(title:"X Position", description:"The horizontal position of the mouse cursor in pixels.",default:0) var x:Double
    @Parameter(title:"Y Position", description:"The vertical position of the mouse cursor in pixels.",default:0) var y:Double
    @Parameter(title:"Modifier(s)", description:"The modifiers to send with the mouse position event.",default:[]) var mods:[KeyEventMods]
    @Parameter(title:"Terminal", description:"The terminal to scope this action to.") var terminal:TerminalEntity
    @MainActor func perform() async throws -> some IntentResult {
        _ = try await request("position",terminal,["x":x,"y":y,"modifiers":mods.map(\.rawValue).joined(separator:",")])
        return .result()
    }
}
struct MouseScrollIntent: AppIntent {
#if compiler(>=6.2)
    @available(macOS 26.0, *)
    static var supportedModes: IntentModes { [.background, .foreground] }
#endif
    @available(macOS, obsoleted: 26.0)
    static let openAppWhenRun = true
    static let title:LocalizedStringResource = "Send Mouse Scroll Event to Terminal"
    static let description = IntentDescription("Send a mouse scroll event to the terminal with configurable precision and momentum.")
    @Parameter(title:"X Scroll Delta", description:"The horizontal scroll amount.",default:0) var x:Double
    @Parameter(title:"Y Scroll Delta", description:"The vertical scroll amount.",default:0) var y:Double
    @Parameter(title:"High Precision", description:"Whether this is a high-precision scroll event (e.g., from trackpad).",default:false) var precision:Bool
    @Parameter(title:"Momentum Phase", description:"The momentum phase for inertial scrolling.",default:Momentum.none) var momentum:Momentum
    @Parameter(title:"Terminal", description:"The terminal to scope this action to.") var terminal:TerminalEntity
    @MainActor func perform() async throws -> some IntentResult {
        _ = try await request("scroll",terminal,["x":x,"y":y,"precision":precision,"momentum":momentum.rawValue])
        return .result()
    }
}

#if WB_FIXTURES
@MainActor private var probe = 0
@MainActor private var fixtureTarget: TerminalEntity?
@MainActor private func validateIntent(_ phase:Int32) async throws {
    // Exercise the public AppIntent wrappers, including AppIntent parameter
    // conversion, rather than passing a preconstructed dictionary to the bridge.
    func close(_ terminal: TerminalEntity) async throws {
        let close = CloseTerminalIntent()
        close.terminal = terminal
        _ = try await close.perform()
    }
    if phase == 1 {
        let details = GetTerminalDetailsIntent()
        details.terminal = TerminalEntity(["id":UUID().uuidString,"title":"denied"])
        details.detail = .title
        do {
            _ = try await details.perform()
            throw ShortcutFailure.unavailable
        } catch ShortcutFailure.permissionDenied {
            FileHandle.standardError.write(Data("Intents snapshot_denied=true\n".utf8))
        }
        do { _ = try await TerminalQuery().allEntities() }
        catch ShortcutFailure.permissionDenied {
            FileHandle.standardError.write(Data("Intents permission_denied=true\n".utf8))
            return
        }
        throw ShortcutFailure.unavailable
    }
    if phase == 3 {
        guard let terminal = fixtureTarget else { throw ShortcutFailure.unavailable }
        if #available(macOS 14.0, *) {
            let query = CommandQuery()
            let live = try await query.entities(for: [terminal.id + ":text", terminal.id + ":reset_font_size"])
            guard live.map(\.action) == ["text:👻", "reset_font_size"],
                  try await query.suggestions(for: terminal).allSatisfy({ !$0.action.hasPrefix("text:WB:") })
                else { throw ShortcutFailure.unavailable }
            FileHandle.standardError.write(Data("Intents palette_reload=true retired_hidden=true live_target=true\n".utf8))
        }
        let write = InputTextIntent()
        write.terminal = terminal
        write.text = "LOCKED-INPUT"
        do { _ = try await write.perform() }
        catch ShortcutFailure.readOnly {
            FileHandle.standardError.write(Data("Intents readonly_error=true\n".utf8))
            return
        }
        throw ShortcutFailure.unavailable
    }
    if phase == 5 {
        guard let terminal = fixtureTarget, let dir = terminal.workingDirectory else { throw ShortcutFailure.unavailable }
        let first: TerminalEntity
        if #available(macOS 15.0, *) {
            let create = NewTerminalIntent()
            create.location = .window
            create.env = ["RW_VALUE=first","RW_VALUE=second=42"]
            create.workingDirectory = IntentFile(fileURL: URL(fileURLWithPath:dir,isDirectory:true),type:.folder)
            create.command = "echo \"$RW_VALUE\"; exec /bin/cat"
            create.parent = nil
            let result = try await create.perform()
            guard let value = result.value ?? nil else { throw ShortcutFailure.unavailable }
            first = value
            FileHandle.standardError.write(Data("Intents perform window=true\n".utf8))
        } else {
            let window = try await request("window",nil,["workingDirectory":dir,"environmentVariables":["RW_VALUE=first","RW_VALUE=second=42"],"initialInput":"echo \"$RW_VALUE\"; exec /bin/cat\n"])
            guard let row = window.first else { throw ShortcutFailure.unavailable }
            first = try await TerminalEntity.created(row)
        }
        guard first.pid.map({$0 > 0}) == true, first.workingDirectory == dir,
            first.tty?.isEmpty == false else { throw ShortcutFailure.unavailable }
        FileHandle.standardError.write(Data("Intents async_refresh=true pid=true tty=true cwd=true\n".utf8))
        probe = 6
        try await Task.sleep(nanoseconds:500_000_000)
        guard try await request("allContents",first).first?["value"]?.contains("second=42") == true else { throw ShortcutFailure.unavailable }
        probe = 7
        let tab = try await request("tab",first,["workingDirectory":dir,"command":"/bin/cat"])
        guard let next = tab.first, next["id"] != first.id else { throw ShortcutFailure.unavailable }
        probe = 8
        let second = TerminalEntity(next)
        try await Task.sleep(nanoseconds:400_000_000)
        guard try await request("workingDirectory",second).first?["value"] == dir else { throw ShortcutFailure.unavailable }
        try await close(second)
        try await close(first)
        return
    }
    if phase == 4 {
        let quick = try await QuickTerminalIntent().perform()
        guard let first = quick.value?.first, first.kind == .quick,
              let directory = fixtureTarget?.workingDirectory else { throw ShortcutFailure.unavailable }
        let repeated = try await QuickTerminalIntent().perform()
        guard repeated.value?.map(\.id) == quick.value?.map(\.id) else { throw ShortcutFailure.unavailable }
        FileHandle.standardError.write(Data("Intents perform quick=true quick_repeat=true\n".utf8))
        probe = 11
        try await Task.sleep(nanoseconds:350_000_000)
        guard let normal = fixtureTarget, wb_fixture_intent_target(normal.id, 2) else {
            throw ShortcutFailure.unavailable
        }
        FileHandle.standardError.write(Data("Intents preferred_parent=true quick_excluded=true\n".utf8))
        // Only the new test split receives input. The command reads it as
        // data and does not source shell startup files or print its environment.
        let split = try await request("split:right", first, [
            "workingDirectory":directory,
            "environmentVariables":["GHOSTTY_QUICK_TERMINAL=override", "WB_QUICK_BASE=kept"],
            "initialInput":"QUICK-INTENT\n",
            "command":"/bin/sh -c 'IFS= read -r line && test \"$line\" = QUICK-INTENT && test \"$GHOSTTY_QUICK_TERMINAL\" = 1 && test \"$WB_QUICK_BASE\" = kept && echo QUICK-INTENT-OK; exec /bin/cat'"
        ])
        guard let leaf = split.first, leaf["id"] != first.id, leaf["kind"] == "quick" else {
            throw ShortcutFailure.unavailable
        }
        let child = TerminalEntity(leaf)
        probe = 12
        for _ in 0..<12 {
            try await Task.sleep(nanoseconds:75_000_000)
            if try await request("visibleText", child).first?["value"]?.contains("QUICK-INTENT-OK") == true {
                guard try await request("workingDirectory", child).first?["value"] == directory,
                      try await request("visibleText", first).first?["value"]?.contains("QUICK-INTENT") == false
                else { throw ShortcutFailure.unavailable }
                _ = try await request("close", child)
                FileHandle.standardError.write(Data("Intents quick_split_env=true quick_split_input=true isolated=true\n".utf8))
                return
            }
        }
        throw ShortcutFailure.unavailable
    }
    let entities = try await TerminalQuery().allEntities()
    guard let terminal = entities.first, terminal.pid != nil, !terminal.id.isEmpty else { throw ShortcutFailure.unavailable }
    fixtureTarget = terminal
    probe = 2
    guard !(try await request("commands")).isEmpty else { throw ShortcutFailure.unavailable }
    let focus = FocusTerminalIntent()
    focus.terminal = terminal
    _ = try await focus.perform()
    probe = 3
    let input = InputTextIntent()
    input.terminal = terminal
    input.text = "SHORTCUT-中文"
    _ = try await input.perform()
    let key = KeyEventIntent()
    key.terminal = terminal
    key.key = .enter
    key.mods = []
    key.action = .press
    _ = try await key.perform()
    key.action = .release
    _ = try await key.perform()
    try await Task.sleep(nanoseconds:350_000_000)
    let details = GetTerminalDetailsIntent()
    details.terminal = terminal
    let select = KeybindIntent()
    select.terminal = terminal
    select.action = "select_all"
    guard try await select.perform().value == true else { throw ShortcutFailure.unavailable }
    for detail: TerminalDetail in [.visibleText, .allContents, .title, .workingDirectory, .selectedText] {
        details.detail = detail
        let result = try await details.perform()
        let expected: String?
        switch detail {
        case .title: expected = terminal.title
        case .workingDirectory: expected = terminal.workingDirectory
        default: expected = try await request(detail.rawValue,terminal).first?["value"]
        }
        guard let value = result.value ?? nil, value == expected else { throw ShortcutFailure.unavailable }
        if detail == .visibleText || detail == .allContents || detail == .selectedText {
            guard value.contains("SHORTCUT-中文") else { throw ShortcutFailure.unavailable }
        }
    }
    FileHandle.standardError.write(Data("Intents selection_nonempty=true unicode=true\n".utf8))
    FileHandle.standardError.write(Data("Intents perform key_pair=true details=5 text=true focus=true\n".utf8))
    if let directory = terminal.workingDirectory, !directory.isEmpty, !terminal.title.localizedCaseInsensitiveContains(directory) {
        guard try await !TerminalQuery().entities(matching:directory).contains(where:{$0.id == terminal.id})
            else { throw ShortcutFailure.unavailable }
    }
    guard let image = wb_intent_thumbnail(terminal.id),
          image.starts(with:[137,80,78,71,13,10,26,10]),
          terminal.displayRepresentation.image != nil,
          wb_intent_thumbnail(UUID().uuidString) == nil,
          try await TerminalQuery().entities(for:[terminal.id,terminal.id.lowercased(),"missing"]).count == 1
          else { throw ShortcutFailure.unavailable }
    FileHandle.standardError.write(Data("Intents thumbnail=true live=true uuid=true duplicate_removed=true\n".utf8))
    probe = 4
    let split = try await request("split:right",terminal,["command":"/bin/cat"])
    guard let row = split.first, row["id"] != terminal.id else { throw ShortcutFailure.unavailable }
    let child = TerminalEntity(row)
    probe = 5
    try await Task.sleep(nanoseconds:350_000_000)
    if #available(macOS 14.0, *) {
        probe = 9
        let entries = try await request("commands")
        guard let row = entries.first(where: { $0["action"] == "reset_font_size" }) else { throw ShortcutFailure.unavailable }
        let item = CommandEntity(terminal.id,row)
        let query = CommandQuery()
        let lower = terminal.id.lowercased() + ":" + row["id"]!
        let suggestions = try await query.suggestions(for: terminal)
        let sibling = try await query.suggestions(for: child)
        guard suggestions.count == entries.count, sibling.count == entries.count else {
            throw ShortcutFailure.unavailable
        }
        var mixed: [String] = []
        var expected: [Row] = []
        for (n,entry) in entries.enumerated() {
            let key = entry["id"]!
            for (id,option) in [(terminal.id,suggestions[n]),(child.id,sibling[n])] {
                guard option.id == id + ":" + key, option.title == entry["title"],
                      option.description == entry["description"], option.action == entry["action"]
                else { throw ShortcutFailure.unavailable }
                mixed.append(option.id)
                // BASIC resolves a saved action key to the first matching
                // palette entry, even when variants have different arguments.
                expected.append(entries.first(where: { $0["id"] == key })!)
            }
        }
        let all = try await query.entities(for: mixed)
        guard all.map(\.id) == mixed, zip(all,expected).allSatisfy({ $0.action == $1["action"] })
        else { throw ShortcutFailure.unavailable }
        FileHandle.standardError.write(Data("Intents two_lists=true order=true keys=true count=\(entries.count)\n".utf8))
        let restored = try await query.entities(for: [lower, "bad", ":" + item.id, terminal.id + ":", item.id])
        guard restored.map(\.id) == [item.id,item.id],
              restored.allSatisfy({ $0.action == item.action }),
              suggestions.contains(where: { $0.id == item.id }),
              suggestions.allSatisfy({ $0.id.hasPrefix(terminal.id + ":") }),
              try await query.suggestions(for: nil).isEmpty,
              CommandEntity.splitID(terminal.id + ":desk:one")?.1 == "desk:one"
        else { throw ShortcutFailure.unavailable }
        FileHandle.standardError.write(Data("Intents commands normalized=true ordered=true suggestions=true malformed=true\n".utf8))
        let invoke = CommandPaletteIntent()
        invoke.command = item
        invoke.terminal = child
        var refused = false
        do { _ = try await invoke.perform() } catch ShortcutFailure.unavailable { refused = true }
        guard refused else { throw ShortcutFailure.unavailable }
        invoke.terminal = terminal
        let result = try await invoke.perform()
        guard result.value == true else { throw ShortcutFailure.unavailable }
        // Keep the action harmless, but present an ID absent from the menu.
        var retired = row
        retired["id"] = UUID().uuidString
        invoke.command = CommandEntity(terminal.id,retired)
        do {
            _ = try await invoke.perform()
            throw ShortcutFailure.appUnavailable
        } catch ShortcutFailure.unavailable {}
        FileHandle.standardError.write(Data("Intents stale_action=true wrong_terminal=true performed=true\n".utf8))
        // Ghostty stores only the action tag in an entity ID. A live choice
        // keeps its argument, but resolving its saved ID picks the first match.
        probe = 13
        let choices = sibling.filter { $0.id == child.id + ":text" && $0.action.hasPrefix("text:WB:") }
        guard choices.map(\.title) == ["1 自定义", "2 自定义"],
              choices.map(\.description) == ["第一个", "第二个"],
              choices.map(\.action) == ["text:WB:ONE", "text:WB:TWO"] else {
            throw ShortcutFailure.unavailable
        }
        probe = 14
        let saved = try await query.entities(for: [choices[1].id, terminal.id + ":TEXT", terminal.id + ":text"])
        guard saved.map(\.id) == [child.id + ":text", terminal.id + ":text"],
              saved.allSatisfy({ $0.action == "text:👻" }) else { throw ShortcutFailure.unavailable }
        probe = 15
        invoke.terminal = child
        for (choice, expectedText) in [(choices[1], "WB:TWO"), (saved[0], "WB:TWO👻")] {
            invoke.command = choice
            guard try await invoke.perform().value == true else { throw ShortcutFailure.unavailable }
            for _ in 0..<20 {
                try await Task.sleep(nanoseconds:25_000_000)
                if try await request("visibleText", child).first?["value"]?.contains(expectedText) == true { break }
            }
            guard try await request("visibleText", child).first?["value"]?.contains(expectedText) == true,
                  let parentText = try await request("visibleText", terminal).first?["value"],
                  !parentText.contains("WB:"), !parentText.contains("👻")
                else { throw ShortcutFailure.unavailable }
        }
        FileHandle.standardError.write(Data("Intents custom_unicode=true live_second=true saved_first=true case_sensitive=true sibling_clean=true\n".utf8))
        probe = 10
        let binding = KeybindIntent()
        binding.terminal = terminal
        binding.action = "reset_font_size"
        guard try await binding.perform().value == true else { throw ShortcutFailure.unavailable }
        let position = MousePosIntent()
        position.terminal = terminal
        position.x = 12
        position.y = 10
        position.mods = []
        _ = try await position.perform()
        let button = MouseButtonIntent()
        button.terminal = terminal
        button.button = .left
        button.mods = []
        for action: MouseState in [.press, .release] {
            button.action = action
            _ = try await button.perform()
        }
        let scroll = MouseScrollIntent()
        scroll.terminal = terminal
        scroll.x = 0
        scroll.y = 1
        scroll.precision = false
        scroll.momentum = .none
        _ = try await scroll.perform()
        FileHandle.standardError.write(Data("Intents perform keybind=true position=true button_pair=true scroll=true palette=true\n".utf8))
    }
    guard wb_fixture_intent_target(child.id, 0) else { throw ShortcutFailure.unavailable }
    try await close(child)
    FileHandle.standardError.write(Data("Intents perform close=true\n".utf8))
    guard wb_intent_thumbnail(child.id) == nil, wb_fixture_intent_target(child.id, 1) else {
        throw ShortcutFailure.unavailable
    }
    details.terminal = child
    for property: TerminalDetail in [.title, .workingDirectory] {
        details.detail = property
        let saved = try await details.perform().value ?? nil
        guard saved == (property == .title ? child.title : child.workingDirectory)
            else { throw ShortcutFailure.unavailable }
    }
    for property: TerminalDetail in [.visibleText, .allContents, .selectedText] {
        details.detail = property
        do {
            _ = try await details.perform()
            throw ShortcutFailure.unavailable
        } catch ShortcutFailure.surfaceNotFound {}
    }
    FileHandle.standardError.write(Data("Intents closed_snapshot=true live_text_rejected=3\n".utf8))
    if #available(macOS 14.0, *) {
        let query = CommandQuery()
        guard try await query.entities(for: [child.id + ":reset_font_size"]).isEmpty,
              try await query.suggestions(for: child).isEmpty else { throw ShortcutFailure.unavailable }
        FileHandle.standardError.write(Data("Intents commands stale=true\n".utf8))
    }
    do { _ = try await request("visibleText",child) }
    catch ShortcutFailure.surfaceNotFound {
        FileHandle.standardError.write(Data("Intents queued_stale=true sibling_live=true terminal_missing=true\n".utf8))
        return
    }
    throw ShortcutFailure.unavailable
}
@_cdecl("wb_intent_probe")
@MainActor public func intentProbe(_ phase:Int32) -> Int32 {
    if phase != 0 {
        probe = 1
        Task { @MainActor in
            do { try await validateIntent(phase); probe = 100 }
            catch { probe = -probe }
        }
    }
    return Int32(probe)
}
#endif
