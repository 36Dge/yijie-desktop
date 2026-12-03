import AppKit
import CoreServices

// Content-addressed development bundles share an identifier. Launch Services can
// keep naming an older copy in the browser even after registering the new one.
guard CommandLine.arguments.count == 3 else { exit(2) }
let project = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true).standardizedFileURL
let current = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true).standardizedFileURL
let identifier = "ai.yijie.feat178.desktop"
let workspace = NSWorkspace.shared
let signedRoots = ["feat178", "feat179"].map {
    project.appendingPathComponent(".local/\($0)/signed", isDirectory: true).path
}
func projectBuild(_ url: URL) -> Bool {
    let generation = url.deletingLastPathComponent()
    return url.pathExtension == "app"
        && url.resolvingSymlinksInPath().path == url.path
        && signedRoots.contains(generation.deletingLastPathComponent().path)
        && generation.lastPathComponent.range(of: "^[0-9a-f]{64}$", options: .regularExpression) != nil
        && Bundle(url: url)?.bundleIdentifier == identifier
}
guard projectBuild(current), LSRegisterURL(current as CFURL, true) == noErr else { exit(1) }
let link = URL(string: "yijie-account://login/return")!
if let preferred = workspace.urlForApplication(toOpen: link),
   preferred.path != current.path, projectBuild(preferred) {
    let running = Set(NSRunningApplication.runningApplications(withBundleIdentifier: identifier)
        .compactMap { $0.bundleURL?.standardizedFileURL.path })
    let stale = workspace.urlsForApplications(withBundleIdentifier: identifier)
        .filter { $0.path != current.path && !running.contains($0.path) && projectBuild($0) }
    if !stale.isEmpty {
        let registry = Process()
        registry.executableURL = URL(fileURLWithPath: "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister")
        registry.arguments = ["-u"] + stale.map(\.path)
        try registry.run()
        registry.waitUntilExit()
        guard registry.terminationStatus == 0, LSRegisterURL(current as CFURL, true) == noErr else { exit(1) }
    }
}
