import UIKit

@main
class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        let win = UIWindow(frame: UIScreen.main.bounds)
        let vc = UIViewController()
        vc.view.backgroundColor = .systemBackground

        let label = UILabel(frame: CGRect(x: 24, y: 120, width: 260, height: 32))
        label.text = "Noyce iOS Sample"
        label.accessibilityIdentifier = "sample_title"
        vc.view.addSubview(label)

        let button = UIButton(type: .system)
        button.frame = CGRect(x: 24, y: 180, width: 160, height: 44)
        button.setTitle("Tap Me", for: .normal)
        button.accessibilityIdentifier = "tap_me_btn"
        vc.view.addSubview(button)

        win.rootViewController = vc
        win.makeKeyAndVisible()
        self.window = win
        return true
    }
}
