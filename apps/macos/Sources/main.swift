import AppKit

// Farloop's Mac app. It is the system's default http/https handler, so every link
// any program opens arrives here. Ordinary links are passed straight to the browser the
// person chose. A link that could be a CLI login is first shown to the daemon, which
// decides whether it goes to the phone.
//
// It starts as a menu bar item. Its main window puts it in the Dock while it is open.

let application = NSApplication.shared
let delegate = AppDelegate()
application.delegate = delegate
application.setActivationPolicy(.accessory)
application.run()
