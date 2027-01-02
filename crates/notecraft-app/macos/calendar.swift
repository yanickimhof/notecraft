// The events of the macOS calendars between two instants, as JSON on the standard output.
// Read only: nothing here creates, changes or removes an event.
//
// Usage: notecraft-calendar <from> <to>   (seconds since 1970)
// Built by scripts/bundle-macos.sh and run by NøteCraft, which shows its own permission text.

import EventKit
import Foundation

func answer(_ object: [String: Any]) -> Never {
    let data = (try? JSONSerialization.data(withJSONObject: object)) ?? Data()
    FileHandle.standardOutput.write(data)
    exit(0)
}

let arguments = CommandLine.arguments
guard arguments.count == 3, let from = Double(arguments[1]), let to = Double(arguments[2]), from < to else {
    exit(2)
}

var granted = false
let done = DispatchSemaphore(value: 0)
let handler: (Bool, Error?) -> Void = { ok, _ in
    granted = ok
    done.signal()
}
let asking = EKEventStore()
if #available(macOS 14.0, *) {
    asking.requestFullAccessToEvents(completion: handler)
} else {
    asking.requestAccess(to: .event, completion: handler)
}
done.wait()
if !granted {
    answer(["status": "denied"])
}

// a store made after the permission was given sees the calendars
let store = EKEventStore()
let predicate = store.predicateForEvents(
    withStart: Date(timeIntervalSince1970: from), end: Date(timeIntervalSince1970: to), calendars: nil)
let events: [[String: Any]] = store.events(matching: predicate).compactMap { event in
    let declined = event.attendees?.contains { $0.isCurrentUser && $0.participantStatus == .declined } ?? false
    if event.status == .canceled || declined {
        return nil
    }
    return [
        "title": event.title ?? "",
        "start": Int(event.startDate.timeIntervalSince1970),
        "end": Int(event.endDate.timeIntervalSince1970),
        "all_day": event.isAllDay,
    ]
}
answer(["status": "ok", "events": events])
