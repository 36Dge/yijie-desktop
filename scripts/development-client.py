"""Fixed local development client: HMR, incremental builds, original daily data.

Private deployment interface v4. Source preflight, canonical incremental builds;
fixed macOS dev bundle/HMR, no installer, backup, migration or model dispatch.
"""
import argparse
import hashlib
import json
import importlib.util
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import feat164_primary as primary
import feat162_build_cache as build_cache
import development_preflight as preflight

ROOT = Path(__file__).resolve().parents[1]


def paths(root, home):
    output = root / ".local/development"
    return {
        "output": output, "target": output / "target", "worker_target": output / "worker-target",
        "native": home / "Library/Application Support/com.yijie.ai/demo-fast-v1",
        "host": root / ".local/demo-fast/host-home", "runtime": root / ".local/demo-fast/codex-home",
    }


def stopped(root):
    rows = subprocess.check_output(["ps", "-axo", "comm="], text=True).splitlines()
    names = {"yijie-desktop", "yijie-agent-host", "yijie-mcp-worker", "yijie-artifact-mcp", "codex"}
    primary.require(not any(Path(row).name in names and str(root.parent) + "/" in row for row in rows),
                    "请先通过易界菜单或 ⌘Q 正常退出客户端，再运行 pnpm client:dev。")


def check(root=ROOT, home=None):
    home = home or Path.home()
    primary.require(root.resolve(strict=True) == root and (root / ".git").is_dir(), "原主工作目录不可用。")
    selected = paths(root, home)
    # Original Homes only. A fresh DB requires the explicit v6 reset receipt.
    for key in ("native", "host", "runtime"):
        primary.directory(selected[key])
    database = selected["native"] / "chat/conversations.db"
    receipt = selected["output"] / "trace-v6-reset.json"
    primary.require(receipt.is_file() and receipt.resolve(strict=True) == receipt,
                    "缺少已授权的新格式重置记录，未创建空白数据库。")
    data = json.loads(receipt.read_text())
    primary.require(data.get("schemaVersion") == 1 and data.get("nativeFormat") == 6 and data.get("sseVersion") == 13 and data.get("ipcVersion") == 6,
                    "新格式重置记录不可用。")
    for relative in (("chat/conversations.db",) if database.exists() else ()) + ("secrets/chat-sqlcipher-v1.secret",):
        file = selected["native"] / relative
        primary.require(file.is_file() and file.resolve(strict=True) == file, "原客户端数据或密钥文件不可用。")
    stopped(root)
    return selected


def workflow_ready(root=ROOT):
    source = root / "scripts/feat164-daily-deployment.py"
    spec = importlib.util.spec_from_file_location("development_workflow_ready", source)
    daily = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(daily)
    daily.workflow_ready({"workflow": {"infra_root": str(root.parent / "yijie-infra")}})


def workflow_session(action, *, include_web=True):
    controller = ROOT.parent / "yijie-infra/scripts/workflow-session.py"
    web = ROOT.parent / "yijie-infra/scripts/builtin-web-session.py"
    if action == "stop":
        subprocess.run([sys.executable,"-B",str(web),"stop"],cwd=web.parent.parent,check=True)
    subprocess.run([sys.executable, "-B", str(controller), action], cwd=controller.parent.parent, check=True)
    if action == "ensure" and include_web:
        subprocess.run([sys.executable,"-B",str(web),"ensure"],cwd=web.parent.parent,check=True)


def supported_go(root, env):
    minimum = re.search(r"^go (\d+)\.(\d+)\.(\d+)$", (root.parent / "yijie-agent-host/go.mod").read_text(), re.M)
    primary.require(minimum is not None, "Host Go 版本声明不可用。")
    required = tuple(map(int, minimum.groups()))
    installed = shutil.which("go", path=env["PATH"])
    # Prefer the project's exact installed toolchain so an unrelated Homebrew
    # patch update does not select a new shared Rust cache bucket on each start.
    exact = Path.home() / ("go/pkg/mod/golang.org/toolchain@v0.0.1-go" + ".".join(minimum.groups()) + ".darwin-arm64/bin/go")
    candidates = ([exact] if exact.is_file() else []) + ([Path(installed)] if installed else []) + sorted(
        Path.home().glob("go/pkg/mod/golang.org/toolchain@*.darwin-arm64/bin/go"), reverse=True)
    for candidate in candidates:
        result = subprocess.run([str(candidate), "env", "GOVERSION"], env=env, capture_output=True, text=True)
        match = re.fullmatch(r"go(\d+)\.(\d+)\.(\d+)", result.stdout.strip())
        if result.returncode == 0 and match and tuple(map(int, match.groups())) >= required:
            return str(candidate.parent)
    raise ValueError("缺少项目要求的已安装 Go 工具链；未下载或替换任何程序。")


def environment(root, environ, tool_search_meter=False, document_meter=False, media_meter=False):
    # Never inherit model URLs, credentials, Homes, TAURI_CONFIG or old generation
    # selectors. Public feature flags come from the canonical shell profile.
    env = primary.build_environment(environ)
    env["PATH"] = supported_go(root, env) + os.pathsep + env["PATH"]
    selected = paths(root, Path(env["HOME"]))
    interaction = environ.get("YIJIE_FEAT169_INTERACTION_TOOLS", "true")
    primary.require(interaction in ("true", "false"), "Invalid interaction tool selector.")
    tool_search = environ.get("YIJIE_FEAT170_TOOL_SEARCH", "true" if interaction == "true" else "false")
    primary.require(tool_search in ("true", "false"), "Invalid tool search selector.")
    primary.require(tool_search == "false" or interaction == "true", "Tool search requires interaction tools.")
    result = {**env, "YIJIE_FEAT170_TOOL_SEARCH": tool_search, "YIJIE_FEAT169_INTERACTION_TOOLS": interaction, "YIJIE_DEVELOPMENT_CLIENT": "true",
              "CARGO_TARGET_DIR": str(selected["target"]), "YIJIE_WORKER_TARGET_DIR": str(selected["worker_target"])}
    native_skills = environ.get("YIJIE_FEAT174_NATIVE_SKILLS", "true")
    primary.require(native_skills in ("true", "false"), "Invalid native Skill selector.")
    primary.require(native_skills == "false" or interaction == "true", "Native Skills require the compatible interaction Runtime.")
    result["YIJIE_FEAT174_NATIVE_SKILLS"] = native_skills
    video = environ.get("YIJIE_FEAT173_VIDEO_MCP", "true")
    primary.require(video in ("true", "false"), "Invalid builtin video selector.")
    result["YIJIE_FEAT173_VIDEO_MCP"] = video
    result["YIJIE_WEB_LOCAL_CREDENTIAL_FILE"] = str(root.parent / "yijie-infra/environments/local/generated/builtin-web/native.json")
    documents = environ.get("YIJIE_FEAT171_DOCUMENT_RUNTIME", "false")
    primary.require(documents in ("true", "false"), "Invalid document runtime selector.")
    if documents == "true":
        primary.require(interaction == "true", "Document runtime requires native interaction tools.")
        receipt = json.loads((root / ".local/document-bundles/current.json").read_text())
        bundle = Path(receipt["bundle_root"])
        primary.require(bundle.resolve(strict=True) == bundle and bundle.is_dir(), "Document bundle unavailable.")
        state_id = hashlib.sha256(str(selected["native"]).encode()).hexdigest()[:16]
        state = Path("/private/tmp") / ("yijie-documents-" + str(os.geteuid()) + "-" + state_id)
        state.mkdir(mode=0o700, exist_ok=True)
        primary.directory(state)
        result.update(YIJIE_FEAT171_DOCUMENT_RUNTIME="true", YIJIE_DOCUMENT_BUNDLE_DIR=str(bundle),
                      YIJIE_DOCUMENT_BUNDLE_SHA256=receipt["manifest_sha256"], YIJIE_DOCUMENT_STATE_ROOT=str(state))
    if tool_search_meter or document_meter or media_meter:
        primary.require(sum((tool_search_meter, document_meter, media_meter)) == 1, "Choose one acceptance scope.")
        primary.require(documents == "true" if document_meter else tool_search == "true", "Verification requires its enabled profile.")
        # Explicit UI acceptance only. Reuse the existing fixed, bounded meter;
        # no ambient URL or provider credential is admitted by this selector.
        result["YIJIE_FEAT172_MEDIA_METER" if media_meter else "YIJIE_FEAT171_DOCUMENT_METER" if document_meter else "YIJIE_FEAT170_TOOL_SEARCH_METER"] = "true"
        result["YIJIE_PERMISSION_VERIFICATION_BASE_URL"] = "http://127.0.0.1:18083/v1"
    return result


def start(bundle_for_ui=False, tool_search_meter=False, document_meter=False, media_meter=False, skill_acceptance=None,build_only=False,market_acceptance=None,real_model=False):
    primary.require(not (tool_search_meter or document_meter or media_meter) or bundle_for_ui, "Acceptance meter requires start-ui.")
    selected = check()
    if market_acceptance is not None:
        primary.require(bundle_for_ui and skill_acceptance is None and re.fullmatch(r"[a-z0-9][a-z0-9-]{0,47}",market_acceptance) is not None,"Market acceptance requires an isolated start-ui label.")
        primary.require(not (tool_search_meter or document_meter or media_meter),"Market acceptance owns its model peer selector.")
        tool_search_meter = not real_model
    else:
        primary.require(not real_model,"Real model selector belongs only to market acceptance.")
    env = environment(ROOT, os.environ, tool_search_meter=tool_search_meter, document_meter=document_meter, media_meter=media_meter)
    if market_acceptance is not None:
        acceptance=ROOT/".local/market-local-acceptance"/market_acceptance
        for name in ("host-home","codex-home"):
            directory=acceptance/name;directory.mkdir(parents=True,mode=0o700,exist_ok=True);primary.directory(directory)
        env.update(YIJIE_MARKET_LOCAL_ACCEPTANCE=market_acceptance,VITE_YIJIE_MARKET_LOCAL_ACCEPTANCE=market_acceptance,YIJIE_BUILTIN_WEB_ENABLED="false")
    if build_only:
        env["YIJIE_DEVELOPMENT_BUILD_ONLY"]="true"
    if skill_acceptance is not None:
        primary.require(bundle_for_ui and re.fullmatch(r"[a-z0-9][a-z0-9-]{0,47}", skill_acceptance) is not None, "Skill acceptance requires start-ui and a simple run label.")
        primary.require(env.get("YIJIE_FEAT174_NATIVE_SKILLS") == "true", "Skill acceptance requires the native Skill candidate.")
        acceptance = ROOT / ".local/skill-market-acceptance" / skill_acceptance
        for name in ("host-home", "codex-home"):
            directory = acceptance / name
            directory.mkdir(parents=True, mode=0o700, exist_ok=True)
            primary.directory(directory)
        env["YIJIE_FEAT174_ACCEPTANCE"] = skill_acceptance
        env["VITE_YIJIE_FEAT174_ACCEPTANCE"] = "true"
    if bundle_for_ui:
        env["YIJIE_DEVELOPMENT_UI_BUNDLE"] = "true"
    cache = build_cache.discover(ROOT, env)
    env.update(build_cache.validate(ROOT, cache))
    for folder in (ROOT / ".local", selected["output"], selected["output"] / "bin"):
        folder.mkdir(mode=0o700, exist_ok=True)
        primary.directory(folder)
    # Reuse the existing bounded Cargo intermediates. One owner, including
    # during the live App session; no concurrent rebuild can replace its files.
    with build_cache.acquire(ROOT, cache):
        command = ["/bin/bash", str(ROOT / "scripts/run-local-demo-fast.sh"), "--development", "--kimi-k31-daily"]
        def pending(_signal, _frame):
            print("请通过易界菜单或 ⌘Q 正常退出；开发入口不会强制终止客户端或服务。", flush=True)
        previous = {sig: signal.signal(sig, pending) for sig in (signal.SIGINT, signal.SIGTERM)}
        try:
            env["YIJIE_DEVELOPMENT_STARTUP_ID"] = preflight.prepare(ROOT, env, cache)
            # The executor opens its immutable worker artifact at startup. Start
            # it from the launcher after the canonical worker build.
            workflow_session("ensure", include_web=False)
            workflow_ready()
            child = subprocess.Popen(command, cwd=ROOT, env=env, start_new_session=True)
            code = child.wait()
            # The service controller checks that the App and Host have exited.
            # A failed/unfinished cleanup never escalates to a process kill.
            workflow_session("stop")
            if code != 0:
                preflight.failure(ROOT)
            return code
        except (ValueError, OSError, subprocess.CalledProcessError):
            preflight.failure(ROOT)
            raise
        finally:
            for sig, handler in previous.items():
                signal.signal(sig, handler)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["start", "start-ui", "build", "check", "ready", "services-start", "services-stop"], default="start", nargs="?")
    parser.add_argument("--tool-search-meter", action="store_true",
                        help="Explicit FEAT-170 UI acceptance through the existing fixed loopback meter.")
    parser.add_argument("--document-meter", action="store_true",
                        help="Approved FEAT-171 UI acceptance through the fixed budget meter.")
    parser.add_argument("--media-meter", action="store_true", help="Approved FEAT-172 media acceptance through the fixed request-count meter.")
    parser.add_argument("--skill-acceptance", metavar="RUN_LABEL", help="Normal Skill UI acceptance in separate Native/Host/Runtime data; never resets daily data.")
    parser.add_argument("--market-acceptance",metavar="RUN_LABEL",help="Explicit local connector acceptance with isolated Native/Host/Runtime data.")
    parser.add_argument("--real-model",action="store_true",help="Use an explicitly authorized real model only in market acceptance; default uses the fixed local protocol peer.")
    args = parser.parse_args()
    if (Path.home()/"Library/Application Support/ai.yijie.feat178/environment/active-account-cutover.json").exists():
        if args.action in ("start","start-ui"):
            return subprocess.run([sys.executable,"-B",str(ROOT/"scripts/login-local.py"),"--account-candidate"],cwd=ROOT).returncode
        if args.action=="build":
            return subprocess.run([sys.executable,"-B",str(ROOT/"scripts/login-local.py"),"--account-candidate","--build-only"],cwd=ROOT).returncode
        if args.action in ("ready","services-start"):
            return subprocess.run([sys.executable,"-B",str(ROOT.parent/"yijie-infra/scripts/account-workflows.py")],check=False).returncode
        if args.action=="services-stop":
            return subprocess.run([sys.executable,"-B",str(ROOT/"scripts/login-local.py"),"--account-candidate","--stop"],cwd=ROOT).returncode
        if args.action=="check":
            print("日常入口已绑定本机签名账号客户端。")
            return 0

    primary.require(not (args.tool_search_meter or args.document_meter or args.media_meter) or args.action == "start-ui", "Acceptance meter requires start-ui.")
    if args.action == "check":
        check()
        print("Fixed development data roots verified; no database opened.")
        return 0
    if args.action == "ready":
        workflow_ready()
        web=ROOT.parent / "yijie-infra/scripts/builtin-web-session.py"
        subprocess.run([sys.executable,"-B",str(web),"ready"],cwd=web.parent.parent,check=True)
        print("Existing authenticated workflow and builtin web are ready.")
        return 0
    if args.action in ("services-start","services-stop"):
        workflow_session("ensure" if args.action=="services-start" else "stop")
        return 0
    return start(bundle_for_ui=args.action == "start-ui", tool_search_meter=args.tool_search_meter, document_meter=args.document_meter, media_meter=args.media_meter, skill_acceptance=args.skill_acceptance,build_only=args.action=="build",market_acceptance=args.market_acceptance,real_model=args.real_model)


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        print("开发客户端未启动；原数据保持。" + (str(error) if isinstance(error, ValueError) else "请检查本地依赖与启动日志。"), file=sys.stderr)
        raise SystemExit(1)
