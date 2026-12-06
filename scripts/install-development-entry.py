"""Build/update the small, fixed local launcher; never package the desktop app."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import uuid
from daily_product import APP_BUNDLE_NAME, PRODUCT_NAME

ROOT = Path(__file__).resolve().parents[1]
IDENTIFIER = "ai.yijie.development-entry"


def recorded(app):
    receipt = json.loads((app.parent / "build.json").read_text())
    executable = app / "Contents/MacOS/YijieDevelopmentEntry"
    return (app.resolve(strict=True) == app and receipt.get("project") == str(ROOT)
            and receipt.get("identifier") == IDENTIFIER
            and hashlib.sha256(executable.read_bytes()).hexdigest() == receipt.get("binary_sha256")
            and plistlib.loads((app / "Contents/Info.plist").read_bytes()).get("YijieProjectRoot") == str(ROOT))


def owned_shortcut(link, builds):
    if not link.is_symlink():
        return False
    try:
        target = link.resolve(strict=True)
        legacy = ROOT / ".local/development/launcher/易界.app"
        return (target == legacy or target.parent.parent == builds) and recorded(target)
    except (OSError, ValueError, KeyError):
        return False


def install(prepare=False):
    python = shutil.which("python3")
    pnpm = shutil.which("pnpm")
    if not python or not pnpm:
        raise ValueError("Python/pnpm must already be installed")
    docker = next(p for p in [Path.home() / "Applications/Docker.app", Path("/Applications/Docker.app")]
                  if (p / "Contents/Resources/bin/docker").is_file())
    tool_paths = list(dict.fromkeys([str(Path(pnpm).parent), str(Path(python).parent),
                                   str(Path.home() / ".cargo/bin"), "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"]))
    info = {"CFBundleIdentifier": IDENTIFIER, "CFBundleExecutable": "YijieDevelopmentEntry",
            "CFBundleName": PRODUCT_NAME, "CFBundleDisplayName": PRODUCT_NAME, "CFBundlePackageType": "APPL",
            "CFBundleURLTypes": [{"CFBundleURLName": IDENTIFIER + ".browser-return", "CFBundleTypeRole": "Viewer",
                                  "CFBundleURLSchemes": ["yijie", "yijie-account"]}],
            "CFBundleVersion": "1", "CFBundleShortVersionString": "1.0", "CFBundleIconFile": "icon.icns",
            "NSHighResolutionCapable": True, "LSMinimumSystemVersion": "13.0", "LSMultipleInstancesProhibited": True,
            "NSSupportsAutomaticTermination": False, "NSSupportsSuddenTermination": False,
            "YijieProjectRoot": str(ROOT), "YijiePython": python, "YijieDockerApp": str(docker),
            "YijieToolPath": os.pathsep.join(tool_paths)}
    source = ROOT / "scripts/development-entry.swift"
    config = plistlib.dumps(info, sort_keys=True)
    digest = hashlib.sha256(source.read_bytes() + config).hexdigest()
    output = ROOT / ".local/development/launcher-builds" / digest
    app = output / APP_BUNDLE_NAME
    receipt = output / "build.json"
    executable = app / "Contents/MacOS/YijieDevelopmentEntry"
    if app.exists():
        old = json.loads(receipt.read_text())
        if old.get("source_sha256") != digest or not recorded(app):
            raise ValueError("Existing launcher is not the recorded project output; left untouched")
    else:
        old = {}
    output.mkdir(parents=True, exist_ok=True)
    if old.get("source_sha256") != digest:
        executable.parent.mkdir(parents=True, exist_ok=True)
        (app / "Contents/Resources").mkdir(exist_ok=True)
        temporary = output / "YijieDevelopmentEntry.building"
        subprocess.run(["xcrun", "swiftc", "-O", "-module-cache-path", str(output / "module-cache"),
                        str(source), "-o", str(temporary)], check=True)
        temporary.replace(executable)
        (app / "Contents/Info.plist").write_bytes(config)
        shutil.copyfile(ROOT / "src-tauri/icons/icon.icns", app / "Contents/Resources/icon.icns")
        receipt.write_text(json.dumps({"project": str(ROOT), "identifier": IDENTIFIER, "source_sha256": digest,
                                       "binary_sha256": hashlib.sha256(executable.read_bytes()).hexdigest()}, indent=2) + "\n")
    if prepare:
        return app
    directories = [Path.home() / "Applications", Path.home() / "Desktop"]
    links = [directory / APP_BUNDLE_NAME for directory in directories]
    for link in links:
        if (link.exists() or link.is_symlink()) and not owned_shortcut(link, output.parent):
            raise ValueError("Existing user entry left untouched: " + str(link))
    for link in links:
        if link.is_symlink() and link.resolve() == app:
            continue
        temporary = link.with_name(".yijie-entry-" + uuid.uuid4().hex)
        temporary.symlink_to(app, target_is_directory=True)
        try:
            os.replace(temporary, link)
        finally:
            temporary.unlink(missing_ok=True)
    # Retire only old project-owned aliases, after both new shortcuts are ready.
    for directory in directories:
        old_link = directory / "易界.app"
        if owned_shortcut(old_link, output.parent):
            old_link.unlink()
    print("Fixed launcher installed:", links[-1])
    print("Only this project-owned launcher was built; no desktop package or data copy.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--prepare", action="store_true")
    mode.add_argument("--register-browser-return", action="store_true",
                      help="Register the normal launcher for browser returns after the account client exits")
    args = parser.parse_args()
    if args.register_browser_return:
        app = install(prepare=True)
        subprocess.run(["/usr/bin/swift", ROOT / "scripts/register-account-return.swift", ROOT, app], check=True)
    elif args.prepare:
        install(prepare=True)
        print("启动入口已构建。")
    else:
        install()
