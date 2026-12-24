import UIKit

/// An app without a window. UIKit has the `main`.
@main
final class App: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        printChecks(100)
        exit(0)
    }
}
