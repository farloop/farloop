import Foundation

/// One sign-in that went through this phone, for the Recent list on the home screen.
///
/// It holds the site's host, the command's name (its first word, without arguments), the
/// computer, the result and the time. Never an address, a code or a `state`.
struct PastSignIn: Codable, Identifiable, Equatable {
    enum Result: String, Codable {
        case signedIn
        case denied
        case expired
        /// The command stopped waiting before the sign-in reached it.
        case stopped
        case rejected
        case failed
    }

    var id = UUID()
    let host: String
    let command: String
    let computer: String
    let result: Result
    let time: Date
}

/// The Recent list, kept on this phone only, in the app's ordinary preferences. It is
/// not a secret and not part of the pairing, so it does not belong in the Keychain.
enum History {
    /// How many are kept, newest first.
    static let kept = 20
    /// How many the home screen shows.
    static let shown = 5

    private static let key = "recentSignIns"

    static func load() -> [PastSignIn] {
        guard let data = UserDefaults.standard.data(forKey: key) else { return [] }
        return (try? JSONDecoder().decode([PastSignIn].self, from: data)) ?? []
    }

    static func store(_ list: [PastSignIn]) {
        if list.isEmpty {
            UserDefaults.standard.removeObject(forKey: key)
        } else if let data = try? JSONEncoder().encode(list) {
            UserDefaults.standard.set(data, forKey: key)
        }
    }
}
