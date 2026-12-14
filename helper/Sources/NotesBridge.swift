import Carbon
import Foundation

/// Read-only Apple Notes bridge using cached, compiled in-process Apple Events (`NSAppleScript` +
/// structured `NSAppleEventDescriptor` lists on `@MainActor`). Never invokes `osascript`, never
/// interpolates user input into AppleScript source, excludes "Recently Deleted", avoids O(N)
/// per-note IPC loops via `whose` filtering, and exposes zero write operations in v1.
@MainActor
enum NotesBridge {
    private static let searchSource = """
    on searchNotes(q, maxHits)
        set rows to {}
        set hitCount to 0
        tell application id "com.apple.Notes"
            set liveFolders to folders whose name is not "Recently Deleted"
            repeat with f in liveFolders
                if hitCount >= maxHits then exit repeat
                set fName to name of f
                set matchedNotes to (notes of f whose name contains q or plaintext contains q)
                repeat with n in matchedNotes
                    if hitCount >= maxHits then exit repeat
                    set nId to id of n
                    set nTitle to name of n
                    set nBody to plaintext of n
                    set snippet to nBody
                    if (length of snippet) > 240 then
                        set snippet to text 1 thru 240 of snippet
                    end if
                    set end of rows to {nId, nTitle, fName, snippet}
                    set hitCount to hitCount + 1
                end repeat
            end repeat
        end tell
        return rows
    end searchNotes
    """

    private static let readSource = """
    on readNote(noteId)
        tell application id "com.apple.Notes"
            set n to first note whose id is noteId
            set fName to name of container of n
            if fName is "Recently Deleted" then
                error "note is in Recently Deleted" number -1728
            end if
            return {id of n, name of n, fName, plaintext of n}
        end tell
    end readNote
    """

    private static var compiledSearch: NSAppleScript?
    private static var compiledRead: NSAppleScript?

    static func search(args: [String: Any]) throws -> [String: Any] {
        guard let query = args["query"] as? String, !query.isEmpty else {
            throw HelperError.message("notes_search: missing `query`")
        }
        let rawLimit = (args["limit"] as? Int) ?? 20
        let limit = max(1, min(rawLimit, 50))
        let script = try cachedScript(cache: &compiledSearch, source: searchSource)
        let desc = try callSubroutine(
            script: script,
            handler: "searchNotes",
            parameters: [
                NSAppleEventDescriptor(string: query),
                NSAppleEventDescriptor(int32: Int32(limit)),
            ]
        )
        var notes: [[String: Any]] = []
        let count = desc.numberOfItems
        if count > 0 {
            for idx in 1...count {
                guard let row = desc.atIndex(idx), row.numberOfItems >= 4 else { continue }
                notes.append([
                    "id": row.atIndex(1)?.stringValue ?? "",
                    "title": row.atIndex(2)?.stringValue ?? "",
                    "folder": row.atIndex(3)?.stringValue ?? "",
                    "snippet": row.atIndex(4)?.stringValue ?? "",
                ])
            }
        }
        return ["notes": notes]
    }

    static func read(args: [String: Any]) throws -> [String: Any] {
        guard let noteId = args["note_id"] as? String, !noteId.isEmpty else {
            throw HelperError.message("notes_read: missing `note_id`")
        }
        let script = try cachedScript(cache: &compiledRead, source: readSource)
        let desc = try callSubroutine(
            script: script,
            handler: "readNote",
            parameters: [NSAppleEventDescriptor(string: noteId)]
        )
        guard desc.numberOfItems >= 4 else {
            throw HelperError.message("notes_read: unexpected Notes descriptor")
        }
        return [
            "note": [
                "id": desc.atIndex(1)?.stringValue ?? "",
                "title": desc.atIndex(2)?.stringValue ?? "",
                "folder": desc.atIndex(3)?.stringValue ?? "",
                "body": desc.atIndex(4)?.stringValue ?? "",
            ]
        ]
    }

    private static func cachedScript(cache: inout NSAppleScript?, source: String) throws -> NSAppleScript {
        if let existing = cache {
            return existing
        }
        guard let script = NSAppleScript(source: source) else {
            throw HelperError.message("notes: failed to initialize compiled AppleScript")
        }
        var compileErr: NSDictionary?
        guard script.compileAndReturnError(&compileErr) else {
            let msg = compileErr?[NSAppleScript.errorMessage] as? String ?? "compile error"
            throw HelperError.message("notes: \(msg)")
        }
        cache = script
        return script
    }

    private static func callSubroutine(
        script: NSAppleScript,
        handler: String,
        parameters: [NSAppleEventDescriptor]
    ) throws -> NSAppleEventDescriptor {
        let paramList = NSAppleEventDescriptor.list()
        for (idx, param) in parameters.enumerated() {
            paramList.insert(param, at: idx + 1)
        }
        let event = NSAppleEventDescriptor(
            eventClass: AEEventClass(kASAppleScriptSuite),
            eventID: AEEventID(kASSubroutineEvent),
            targetDescriptor: NSAppleEventDescriptor.null(),
            returnID: AEReturnID(kAutoGenerateReturnID),
            transactionID: AETransactionID(kAnyTransactionID)
        )
        event.setParam(NSAppleEventDescriptor(string: handler), forKeyword: AEKeyword(keyASSubroutineName))
        event.setParam(paramList, forKeyword: AEKeyword(keyDirectObject))

        var runErr: NSDictionary?
        let result = script.executeAppleEvent(event, error: &runErr)
        if let err = runErr {
            let num = err[NSAppleScript.errorNumber] as? Int ?? 0
            let msg = err[NSAppleScript.errorMessage] as? String ?? err.description
            if num == Int(errAEEventNotPermitted) {
                throw HelperError.message("hands_permission_denied: Notes Automation permission denied (\(msg))")
            }
            throw HelperError.message("notes: \(msg)")
        }
        return result
    }
}
