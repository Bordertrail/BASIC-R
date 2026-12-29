import Foundation

@main
struct NotificationDurationTest {
    static func main() {
        let values: [UInt64] = [0, 499_999, 500_000, 999_999, 1_000_000, 1_999_999_999,
                                 2_200_000_000, 62_001_000_000, 3_600_234_567_899, .max]
        for value in values {
            let actual = Unmanaged<NSString>.fromOpaque(notificationDuration(value)).takeRetainedValue() as String
            let expected = Duration.nanoseconds(value).formatted(
                .units(allowed: [.hours, .minutes, .seconds, .milliseconds],
                       width: .abbreviated, fractionalPart: .hide))
            precondition(actual == expected && !actual.isEmpty)
            print("Notification duration", Locale.current.identifier, value, actual)
        }
    }
}
