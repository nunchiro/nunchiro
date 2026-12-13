import Carbon
import Foundation

/// Read-only Apple Notes bridge using compiled in-process Apple Events (NSAppleScript +
/// NSAppleEventDescriptor subroutine parameters). Never invokes `osascript`, never interpolates
/// user input into AppleScript source, and exposes zero write operations in v1.
enum NotesBridge {
    private static let searchSource = """
    on searchNotes(q, maxHits)
        set sep to character id 31
        set recSep to character id 30
        set outText to ""
        set hitCount to 0
        tell application id "com.apple.Notes"
            repeat with f in folders
                set fName to name of f
                repeat with n in notes of f
                    if hitCount >= maxHits then exit repeat
                    set nTitle to name of n
                    set nBody to plaintext of n
                    ignoring case
                        set matched to (nTitle contains q) or (nBody contains q)
                    end ignoring
                    if matched then
                        set nId to id of n
                        set snippet to nBody
                        if (length of snippet) > 240 then
                            set snippet to text 1 thru 240 of snippet
                        end if
                        set row to nId & sep & nTitle & sep & fName & sep & snippet
                        if outText is "" then
                            set outText to row
                        else
                            set outText to outText & recSep & row
                        end if
                        set hitCount to hitCount + 1
                    end if
                end repeat
                if hitCount >= maxHits then exit repeat
            end repeat
        end tell
        return outText
    end searchNotes
    """

    private static let readSource = """
    on readNote(noteId)
        set sep to character id 31
        tell application id "com.apple.Notes"
            set n to first note whose id is noteId
            set nId to id of n
            set nTitle to name of n
            set nBody to plaintext of n
            set fName to name of container of n
            return nId & sep & nTitle & sep & fName & sep & nBody
        end tell
    end readNote
    """

    static func search(args: [String: Any]) throws -> [String: Any] {
        guard let query = args["query"] as? String, !query.isEmpty else {
            throw HelperError.message("notes_search: missing `query`")
        }
        let rawLimit = (args["limit"] as? Int) ?? 20
        let limit = max(1, min(rawLimit, 50))
        let out = try callSubroutine(
            source: searchSource,
            handler: "searchNotes",
            parameters: [
                NSAppleEventDescriptor(string: query),
                NSAppleEventDescriptor(int32: Int32(limit)),
            ]
        )
        var notes: [[String: Any]] = []
        if !out.isEmpty {
            let records = out.split(separator: "\u{1E}", omittingEmptySubsequences: true)
            for rec in records {
                let cols = rec.split(separator: "\u{1F}", maxSplits: 3, omittingEmptySubsequences: false)
                if cols.count == 4 {
                    notes.append([
                        "id": String(cols[0]),
                        "title": String(cols[1]),
                        "folder": String(cols[2]),
                        "snippet": String(cols[3]),
                    ])
                }
            }
        }
        return ["notes": notes]
    }

    static func read(args: [String: Any]) throws -> [String: Any] {
        guard let noteId = args["note_id"] as? String, !noteId.isEmpty else {
            throw HelperError.message("notes_read: missing `note_id`")
        }
        let out = try callSubroutine(
            source: readSource,
            handler: "readNote",
            parameters: [NSAppleEventDescriptor(string: noteId)]
        )
        let cols = out.split(separator: "\u{1F}", maxSplits: 3, omittingEmptySubsequences: false)
        guard cols.count == 4 else {
            throw HelperError.message("notes_read: unexpected Notes payload")
        }
        return [
            "note": [
                "id": String(cols[0]),
                "title": String(cols[1]),
                "folder": String(cols[2]),
                "body": String(cols[3]),
            ]
        ]
    }

    private static func callSubroutine(
        source: String,
        handler: String,
        parameters: [NSAppleEventDescriptor]
    ) throws -> String {
        guard let script = NSAppleScript(source: source) else {
            throw HelperError.message("notes: failed to initialize compiled AppleScript")
        }
        var compileErr: NSDictionary?
        guard script.compileAndReturnError(&compileErr) else {
            let msg = compileErr?[NSAppleScript.errorMessage] as? String ?? "compile error"
            throw HelperError.message("notes: \(msg)")
        }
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
        return result.stringValue ?? ""
    }
}
