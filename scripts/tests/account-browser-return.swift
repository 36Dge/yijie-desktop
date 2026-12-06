// Run on macOS with the daily client open (--running) or normally closed
// (--closed). This probe opens only the connector's fixed window-return URL.
import AppKit
import ApplicationServices

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

func require(_ condition: Bool, _ message: String) {
    if !condition { fail(message) }
}

func waitFor(_ seconds: TimeInterval, _ condition: () -> Bool) -> Bool {
    let deadline = Date(timeIntervalSinceNow: seconds)
    while !condition() && Date() < deadline {
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.1))
    }
    return condition()
}

let mode = CommandLine.arguments.dropFirst()
guard mode == ["--running"] || mode == ["--closed"] else { exit(2) }
let cold = mode == ["--closed"]
let workspace = NSWorkspace.shared
let link = URL(string: "yijie://connectors/return")!
let accountID = "ai.yijie.feat178.desktop"
let entryID = "ai.yijie.development-entry"
let project = URL(fileURLWithPath: #filePath).standardizedFileURL
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
func accounts() -> [NSRunningApplication] {
    NSRunningApplication.runningApplications(withBundleIdentifier: accountID)
}
let before = accounts()
require(cold ? before.isEmpty : before.count == 1, "客户端当前状态与测试模式不符。")
require(AXIsProcessTrusted(), "无法读取键盘焦点，本次窗口验证未执行。")
guard let handler = workspace.urlForApplication(toOpen: link), let bundle = Bundle(url: handler) else {
    fail("连接器返回链接没有登记的应用。")
}
let launcher = bundle.bundleIdentifier == entryID
    && bundle.object(forInfoDictionaryKey: "YijieProjectRoot") as? String == project.path
require(launcher || (!cold && handler.standardizedFileURL.path == before.first?.bundleURL?.standardizedFileURL.path),
        "连接器返回链接指向了其他应用。")

if !cold {
    let browserURL = workspace.urlForApplication(toOpen: URL(string: "https://example.com")!)
    guard let id = browserURL.flatMap({ Bundle(url: $0)?.bundleIdentifier }),
          let browser = NSRunningApplication.runningApplications(withBundleIdentifier: id).first else {
        fail("请先打开默认浏览器。")
    }
    _ = browser.activate(options: [])
    require(waitFor(5) { workspace.frontmostApplication?.processIdentifier == browser.processIdentifier },
            "浏览器未进入前台。")
}
require(workspace.open(link), "系统未打开连接器返回链接。")
require(waitFor(cold ? 300 : 8) {
    let running = accounts()
    guard running.count == 1, let account = running.first, !account.isHidden,
          cold || account.processIdentifier == before.first?.processIdentifier,
          workspace.frontmostApplication?.processIdentifier == account.processIdentifier else { return false }
    let element = AXUIElementCreateApplication(account.processIdentifier)
    var main: CFTypeRef?
    var focused: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, kAXMainWindowAttribute as CFString, &main) == .success
        && AXUIElementCopyAttributeValue(element, kAXFocusedWindowAttribute as CFString, &focused) == .success
        && main != nil && focused != nil && CFEqual(main, focused)
}, "账号主窗口未取得键盘焦点。")
print(cold ? "正常启动并聚焦账号主窗口。" : "已切回原进程的主窗口。")
