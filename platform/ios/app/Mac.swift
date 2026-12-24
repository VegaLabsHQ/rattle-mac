import AppKit

/// The same app for a Mac, without a window or an icon.
@main
final class App: NSObject, NSApplicationDelegate {
    static func main() {
        let app = NSApplication.shared
        let own = App()
        app.delegate = own
        app.setActivationPolicy(.prohibited)
        app.run()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        printChecks(100)
        exit(0)
    }
}
