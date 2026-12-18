import EventKit
import Foundation

enum RemindersBridge {
    static func ensureAccess(store: EKEventStore) async throws {
        let status = EKEventStore.authorizationStatus(for: .reminder)
        if status == .fullAccess { return }
        if status == .denied || status == .restricted {
            throw HelperError.message("hands_permission_denied: Reminders full access denied for Nunchiro Hands")
        }
        let granted = try await store.requestFullAccessToReminders()
        if !granted {
            throw HelperError.message("hands_permission_denied: Reminders full access not granted")
        }
    }

    static func list(args: [String: Any]) async throws -> [String: Any] {
        let store = EKEventStore()
        try await ensureAccess(store: store)
        let includeCompleted = (args["include_completed"] as? Bool) ?? false
        let targetLists: [EKCalendar]?
        if let listName = args["list"] as? String {
            let matched = store.calendars(for: .reminder).filter { $0.title == listName }
            guard !matched.isEmpty else {
                throw HelperError.message("reminders_list: list not found: \(listName)")
            }
            targetLists = matched
        } else {
            targetLists = nil
        }
        let pred = includeCompleted
            ? store.predicateForReminders(in: targetLists)
            : store.predicateForIncompleteReminders(withDueDateStarting: nil, ending: nil, calendars: targetLists)
        let items: [EKReminder] = await withCheckedContinuation { cont in
            store.fetchReminders(matching: pred) { fetched in
                cont.resume(returning: fetched ?? [])
            }
        }
        return ["reminders": items.map(serializeReminder)]
    }

    static func add(args: [String: Any]) async throws -> [String: Any] {
        let store = EKEventStore()
        try await ensureAccess(store: store)
        guard let title = args["title"] as? String, !title.isEmpty else {
            throw HelperError.message("reminder_add: missing `title`")
        }
        let reminder = EKReminder(eventStore: store)
        reminder.title = title
        if let notes = args["notes"] as? String { reminder.notes = notes }
        if let dueStr = args["due"] as? String {
            guard let dueDate = CalendarBridge.parseISO(dueStr) else {
                throw HelperError.message("reminder_add: invalid `due` timestamp")
            }
            reminder.dueDateComponents = Calendar.current.dateComponents(
                [.year, .month, .day, .hour, .minute, .second, .timeZone],
                from: dueDate
            )
        }
        if let listName = args["list"] as? String {
            guard let list = store.calendars(for: .reminder).first(where: { $0.title == listName }) else {
                throw HelperError.message("reminder_add: list not found: \(listName)")
            }
            reminder.calendar = list
        } else {
            reminder.calendar = store.defaultCalendarForNewReminders()
        }
        // The owner can have stopped the helper while this job waited for access or read the store.
        try ActGate.shared.refuseIfEnding("reminder_add")
        try store.save(reminder, commit: true)
        return ["reminder": serializeReminder(reminder)]
    }

    static func complete(args: [String: Any]) async throws -> [String: Any] {
        let store = EKEventStore()
        try await ensureAccess(store: store)
        guard let reminderId = args["reminder_id"] as? String, !reminderId.isEmpty else {
            throw HelperError.message("reminder_complete: missing `reminder_id`")
        }
        guard let reminder = store.calendarItem(withIdentifier: reminderId) as? EKReminder else {
            throw HelperError.message("reminder_complete: reminder not found")
        }
        // Exact-card pre-mutation verification of title and list.
        if let expectedTitle = args["title"] as? String {
            guard (reminder.title ?? "") == expectedTitle else {
                throw HelperError.message(
                    "reminder_complete: title mismatch (expected `\(expectedTitle)`, found `\(reminder.title ?? "")`)"
                )
            }
        }
        if let expectedList = args["list"] as? String {
            guard reminder.calendar.title == expectedList else {
                throw HelperError.message(
                    "reminder_complete: list mismatch (expected `\(expectedList)`, found `\(reminder.calendar.title)`)"
                )
            }
        }
        reminder.isCompleted = true
        reminder.completionDate = Date()
        // The owner can have stopped the helper while this job waited for access or read the store.
        try ActGate.shared.refuseIfEnding("reminder_complete")
        try store.save(reminder, commit: true)
        return ["reminder": serializeReminder(reminder)]
    }

    private static func serializeReminder(_ r: EKReminder) -> [String: Any] {
        var row: [String: Any] = [
            "id": r.calendarItemIdentifier,
            "title": r.title ?? "",
            "completed": r.isCompleted,
            "list": r.calendar.title,
        ]
        if let due = r.dueDateComponents?.date {
            row["due"] = CalendarBridge.formatISO(due)
        }
        if let notes = r.notes, !notes.isEmpty {
            row["notes"] = notes
        }
        return row
    }
}
