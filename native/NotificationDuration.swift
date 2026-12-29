import Foundation

// Use the same localized units, precision and rounding as BASIC. The caller
// owns the returned NSString. No surface or notification state crosses here.
@_cdecl("wb_notification_duration")
public func notificationDuration(_ nanoseconds: UInt64) -> UnsafeRawPointer {
    let text = Duration.nanoseconds(nanoseconds).formatted(.units(
        allowed: [.hours, .minutes, .seconds, .milliseconds],
        width: .abbreviated, fractionalPart: .hide
    ))
    return UnsafeRawPointer(Unmanaged.passRetained(text as NSString).toOpaque())
}
