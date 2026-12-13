import AppKit
import EventKit
import Foundation

final class HandsAppDelegate: NSObject, NSApplicationDelegate {
    private let args: [String]
    private var lastActivity = Date()

    init(args: [String]) {
        self.args = args
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let idleSeconds = Double(argValue("--idle-seconds") ?? "300") ?? 300.0
        let homePath = resolveHomePath()
        let sockPath = (homePath as NSString).appendingPathComponent("core.sock")
        let tokenPath = (homePath as NSString).appendingPathComponent("core.token")

        Task.detached {
            await self.pollLoop(socketPath: sockPath, tokenPath: tokenPath, idleSeconds: idleSeconds)
            exit(0)
        }
    }

    private func argValue(_ flag: String) -> String? {
        guard let idx = args.firstIndex(of: flag), idx + 1 < args.count else { return nil }
        return args[idx + 1]
    }

    private func resolveHomePath() -> String {
        if let explicit = argValue("--home"), !explicit.isEmpty {
            return explicit
        }
        if let envHome = ProcessInfo.processInfo.environment["NUNCHIRO_HOME"], !envHome.isEmpty {
            return envHome
        }
        return (NSHomeDirectory() as NSString).appendingPathComponent(".nunchiro")
    }

    private func currentVersion() -> String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.1.0"
    }

    private func currentGrantedCapabilities() -> [String] {
        var granted: [String] = []
        if EKEventStore.authorizationStatus(for: .event) == .fullAccess {
            granted.append("com.apple.iCal")
        }
        if EKEventStore.authorizationStatus(for: .reminder) == .fullAccess {
            granted.append("com.apple.reminders")
        }
        granted.append("com.apple.shortcuts")
        return granted
    }

    private func pollLoop(socketPath: String, tokenPath: String, idleSeconds: Double) async {
        while true {
            if Date().timeIntervalSince(lastActivity) >= idleSeconds {
                return
            }
            guard let token = try? String(contentsOfFile: tokenPath, encoding: .utf8)
                .trimmingCharacters(in: .whitespacesAndNewlines),
                  !token.isEmpty else {
                try? await Task.sleep(nanoseconds: 500_000_000)
                continue
            }
            let client = CoreClient(socketPath: socketPath, token: token)
            let pollReq: [String: Any] = [
                "op": "hands_next",
                "helper_version": currentVersion(),
                "granted_apps": currentGrantedCapabilities(),
            ]
            do {
                let reply = try client.send(request: pollReq, timeoutSeconds: 15)
                if let job = reply["job"] as? [String: Any],
                   let id = job["id"] as? UInt64 ?? (job["id"] as? Int).map({ UInt64($0) }),
                   let op = job["op"] as? String {
                    lastActivity = Date()
                    let jobArgs = job["args"] as? [String: Any] ?? [:]
                    let doneReq = await executeJob(id: id, op: op, args: jobArgs)
                    _ = try? client.send(request: doneReq, timeoutSeconds: 10)
                    lastActivity = Date()
                }
            } catch {
                try? await Task.sleep(nanoseconds: 500_000_000)
            }
        }
    }

    private func executeJob(id: UInt64, op: String, args: [String: Any]) async -> [String: Any] {
        do {
            let result: [String: Any]
            switch op {
            case "calendar_list":
                result = try await CalendarBridge.list(args: args)
            case "calendar_get":
                result = try await CalendarBridge.get(args: args)
            case "calendar_create":
                result = try await CalendarBridge.create(args: args)
            case "calendar_move":
                result = try await CalendarBridge.move(args: args)
            case "reminders_list":
                result = try await RemindersBridge.list(args: args)
            case "reminder_add":
                result = try await RemindersBridge.add(args: args)
            case "reminder_complete":
                result = try await RemindersBridge.complete(args: args)
            case "notes_search":
                result = try NotesBridge.search(args: args)
            case "notes_read":
                result = try NotesBridge.read(args: args)
            case "shortcut_list":
                result = try ShortcutsBridge.list()
            case "shortcut_run":
                result = try ShortcutsBridge.run(args: args)
            default:
                throw HelperError.message("hands_unsupported_op: unsupported bridge op `\(op)`")
            }
            return [
                "op": "hands_done",
                "id": id,
                "ok": true,
                "result": result,
            ]
        } catch {
            return [
                "op": "hands_done",
                "id": id,
                "ok": false,
                "error": error.localizedDescription,
            ]
        }
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let delegate = HandsAppDelegate(args: CommandLine.arguments)
app.delegate = delegate
app.run()
