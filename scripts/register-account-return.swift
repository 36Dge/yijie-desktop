import AppKit
import CoreServices

guard CommandLine.arguments.count == 3 else { exit(2) }
let project = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true).standardizedFileURL
let current = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true).standardizedFileURL
let identifier = "ai.yijie.feat178.desktop"
let entryIdentifier = "ai.yijie.development-entry"
let workspace = NSWorkspace.shared
let links = ["yijie-account://login/return", "yijie://connectors/return"].map { URL(string: $0)! }
let signedRoots = ["feat178", "feat179"].map {
    project.appendingPathComponent(".local/\($0)/signed").path
}

func generationBundle(_ url: URL, in roots: [String]) -> Bundle? {
    let generation = url.deletingLastPathComponent()
    guard url.pathExtension == "app", url.resolvingSymlinksInPath().path == url.path,
          roots.contains(generation.deletingLastPathComponent().path),
          generation.lastPathComponent.range(of: "^[0-9a-f]{64}$", options: .regularExpression) != nil
    else { return nil }
    return Bundle(url: url)
}

func signedAccountBuild(_ url: URL) -> Bool {
    guard let bundle = generationBundle(url, in: signedRoots) else { return false }
    return bundle.bundleIdentifier == identifier && bundle.executableURL?.lastPathComponent == "yijie-desktop"
}

func projectReturnEntry(_ url: URL) -> Bool {
    let builds = project.appendingPathComponent(".local/development/launcher-builds").path
    guard let bundle = generationBundle(url, in: [builds]), bundle.bundleIdentifier == entryIdentifier,
          bundle.object(forInfoDictionaryKey: "YijieProjectRoot") as? String == project.path,
          bundle.executableURL?.lastPathComponent == "YijieDevelopmentEntry",
          let types = bundle.object(forInfoDictionaryKey: "CFBundleURLTypes") as? [[String: Any]]
    else { return false }
    let schemes = types.flatMap { $0["CFBundleURLSchemes"] as? [String] ?? [] }
    return links.allSatisfy { schemes.contains($0.scheme!) }
}

func running(_ url: URL, identifier: String) -> Bool {
    NSRunningApplication.runningApplications(withBundleIdentifier: identifier)
        .contains { $0.bundleURL?.standardizedFileURL.path == url.path }
}

// The old daily client and the unsigned Tauri staging bundles also claim the
// connector scheme. Their paths come from the two canonical build scripts.
func inactiveProjectBuild(_ url: URL) -> Bool {
    guard url.resolvingSymlinksInPath().path == url.path,
          let bundle = Bundle(url: url), let id = bundle.bundleIdentifier,
          !running(url, identifier: id)
    else { return false }
    if signedAccountBuild(url) || projectReturnEntry(url) { return true }
    guard bundle.executableURL?.lastPathComponent == "yijie-desktop",
          ["易界.app", "易界 AI.app"].contains(url.lastPathComponent) else { return false }
    let directory = url.deletingLastPathComponent().path
    if id == "com.yijie.ai" {
        return directory == project.appendingPathComponent(".local/development/target/debug/bundle/macos").path
    }
    return id == identifier && ["feat178", "feat179"].contains {
        directory == project.appendingPathComponent(".local/\($0)/cargo/debug/bundle/macos").path
    }
}

let startingAccount = signedAccountBuild(current)
guard startingAccount || projectReturnEntry(current),
      LSRegisterURL(current as CFURL, true) == noErr else { exit(1) }

func routesToClient(_ url: URL?) -> Bool {
    guard let url = url?.standardizedFileURL else { return false }
    if url.path == current.path { return true }
    guard projectReturnEntry(url) else { return false }
    // Launch Services may reuse an already running copy of the launcher.
    // An older launcher without open-URL support cannot relay browser clicks.
    let entries = NSRunningApplication.runningApplications(withBundleIdentifier: entryIdentifier)
    return (startingAccount || running(url, identifier: entryIdentifier))
        && entries.allSatisfy { $0.bundleURL.map(projectReturnEntry) == true }
}

var removed = Set<String>()
for link in links {
    // Another stale generation may become preferred after removing the first.
    while let preferred = workspace.urlForApplication(toOpen: link)?.standardizedFileURL,
          !routesToClient(preferred), inactiveProjectBuild(preferred),
          removed.insert(preferred.path).inserted {
        let registry = Process()
        registry.executableURL = URL(fileURLWithPath: "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister")
        registry.arguments = ["-u", preferred.path]
        try registry.run()
        registry.waitUntilExit()
        guard registry.terminationStatus == 0, LSRegisterURL(current as CFURL, true) == noErr else { exit(1) }
    }
}
for link in links where !routesToClient(workspace.urlForApplication(toOpen: link)) {
    FileHandle.standardError.write(Data("易界 AI 的 \(link.scheme!) 返回链接未关联到当前客户端入口。\n".utf8))
    exit(1)
}
