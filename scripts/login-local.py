#!/usr/bin/env python3
"""Launch the signed local SMS account client with its operator-managed services."""
import argparse
import contextlib
import fcntl
import functools
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import ssl
from urllib.request import urlopen
import subprocess
import sys
import uuid
import tempfile
import time
from account_dev_ui import account_dev_ui
from workflow_showcase import editor_environment
from daily_product import APP_BUNDLE_NAME, media_environment
from personal_signing import SigningRequired, desktop_identity, sign_desktop, sign_new_host, verified_host_hash

ROOT=Path(__file__).resolve().parents[1]
API=ROOT.parent/"yijie-api"
HOST=ROOT.parent/"yijie-agent-host"
SPEC=importlib.util.spec_from_file_location("personal_infra",ROOT.parent/"yijie-infra/scripts/personal-local.py")
infra=importlib.util.module_from_spec(SPEC);SPEC.loader.exec_module(infra)
BUILD=ROOT/".local/feat178"
CANDIDATE=ROOT/".local/feat179"

@functools.lru_cache(maxsize=1)
def model_runtime():
    """Resolve the same content-addressed Runtime used by the daily skill profile."""
    lock=json.loads((ROOT/"contracts/runtime-skill-marketplace.candidate.json").read_text())
    builds=ROOT.parent/"yijie-codex"
    root=builds/lock["runtime_relative_path"]
    if not root.resolve().is_relative_to(builds/".yijie/build") or root.resolve()!=root:
        raise infra.LocalError("账号 Runtime 路径与日常发行清单不符。")
    executable,manifest=root/"codex",root/"runtime-manifest.json"
    for path,expected in ((executable,lock["runtime_artifact"]["sha256"]), (manifest,lock["runtime_manifest_sha256"])):
        if not path.is_file() or path.resolve()!=path:
            raise infra.LocalError("缺少日常版的账号 Runtime 构建。")
        with path.open("rb") as stream:
            if hashlib.file_digest(stream,"sha256").hexdigest()!=expected:
                raise infra.LocalError("账号 Runtime 版本与日常发行清单不符。")
    return executable,manifest

@functools.lru_cache(maxsize=1)
def expert_resources():
    pin=json.loads((ROOT/"contracts/experts-assets-feat164.candidate.json").read_text())
    manifest=ROOT.parent/"yijie-connectors/bin/market-worker/current.json"
    if not manifest.is_file():raise infra.LocalError("缺少连接器目录对应的工作进程。")
    for bundle in [ROOT/".local/feat164-kimi-k31/skill-packages-experts",ROOT.parent/"yijie-skills/dist/skills-experts-feat164-s4"]:
        if all((bundle/name).is_file() and hashlib.sha256((bundle/name).read_bytes()).hexdigest()==pin[key]
               for name,key in [("bundle-manifest.json","manifest_sha256"),("authority.json","authority_sha256")]):
            return bundle,manifest
    raise infra.LocalError("缺少与日常发行清单匹配的专家资源。")

def app_env(build=BUILD):
    e=infra.env()
    e.update(media_environment(ROOT))
    e["YIJIE_PLATFORM_PRIVATE_ROOTS"] = json.dumps([str(path) for path in (
        Path.home()/"Library/Application Support/com.yijie.ai",
        ROOT/".local/demo-fast", HOST/".local/secrets",
        ROOT.parent/"yijie-infra/environments/local/generated",
    )])
    if build == CANDIDATE:
        e["VITE_YIJIE_ACCOUNT_CANDIDATE"] = "true"
    e.update(VITE_YIJIE_ENV="local",VITE_YIJIE_LOGIN_PROFILE="phone_sms",VITE_YIJIE_CHAT_LOCAL_UI_ENABLED="true",
             VITE_YIJIE_AUTHORITATIVE_PERMISSION_UI_ENABLED="true",VITE_YIJIE_SKILL_MARKETPLACE_UI_ENABLED="true",
             VITE_YIJIE_MARKET_CONNECTORS_ENABLED="true",YIJIE_MARKET_CONNECTORS_ENABLED="true",YIJIE_DESKTOP_NATIVE_AUTH_ENABLED="true",
             YIJIE_DESKTOP_AUTH_ENVIRONMENT="local-integration",YIJIE_DESKTOP_OIDC_ISSUER=infra.ISSUER,
             YIJIE_DESKTOP_OIDC_CLIENT_ID="yijie-personal-desktop",YIJIE_DESKTOP_API_ORIGIN="https://localhost:19443",
             YIJIE_DESKTOP_LOCAL_CA_PEM_PATH=str(infra.STATE/"ca.pem"),
             YIJIE_DESKTOP_LOCAL_CA_SHA256=(infra.STATE/"ca.sha256").read_text().strip(),
             CARGO_TARGET_DIR=str(build/"cargo"))
    for k,end in [("AUTHORIZATION_ENDPOINT","auth"),("TOKEN_ENDPOINT","token"),("JWKS_URI","certs"),("REVOCATION_ENDPOINT","revoke")]:
        e["YIJIE_DESKTOP_OIDC_"+k]=infra.ISSUER+"/protocol/openid-connect/"+end
    e.update(VITE_YIJIE_CHAT_MODELS_ENABLED="true",VITE_YIJIE_KIMI_K31_PRO_CANDIDATE="true",
             YIJIE_CHAT_MODELS_ENABLED="true",YIJIE_KIMI_K31_PRO_CANDIDATE="true",
             YIJIE_FEAT169_NATIVE_TOOLS="true",YIJIE_FEAT169_INTERACTION_TOOLS="true",YIJIE_FEAT170_TOOL_SEARCH="true",
             VITE_YIJIE_INTERACTION_TOOLS="true",VITE_YIJIE_NATIVE_SKILL_INPUT_ENABLED="true",
             YIJIE_RUNTIME_PERMISSIONS_ENABLED="true",VITE_YIJIE_RUNTIME_PERMISSIONS_ENABLED="true")
    if resources:=expert_resources():
        e.update(VITE_YIJIE_EXPERTS_ENABLED="true",YIJIE_PERSONAL_EXPERTS_ENABLED="true",
                 VITE_YIJIE_FEAT174_NATIVE_SKILLS="true",YIJIE_FEAT174_NATIVE_SKILLS="true",
                 YIJIE_MARKET_WORKER_MANIFEST=str(resources[1]))
    return e

def desktop_build(build=BUILD, *, hot_reload=False):
    e=app_env(build)
    model_runtime()
    features=["--features","kimi-k31-pro-candidate"]
    config=json.loads((ROOT/"src-tauri/tauri.personal-local.conf.json").read_text())
    if hot_reload:
        # Frontend files come from the owned Vite process. Keep a minimal local
        # index for the Tauri bundle and the existing signed application origin.
        features = ["--features", "kimi-k31-pro-candidate,personal-dev-hmr"]
        config["build"] = {"beforeBuildCommand": "", "frontendDist": ["../index.html"]}
        config["app"]["security"]["csp"]["connect-src"] += " ws://127.0.0.1:1421"
    elif build == CANDIDATE:
        config["build"] = {"beforeBuildCommand": "pnpm exec vite build --outDir .local/feat179/frontend",
                           "frontendDist": "../.local/feat179/frontend"}
    resources=expert_resources()
    subprocess.run(["node","scripts/sync-native-skill-resources.mjs","--check"],cwd=ROOT,check=True)
    config["bundle"]["resources"]={str(resources[0]):"skill-packages-experts",
                                   str(ROOT/".local/skill-marketplace"):"skill-marketplace",
                                   str(ROOT/".local/skill-packages"):"skill-packages"}
    subprocess.run(["pnpm","exec","tauri","build","--debug","--bundles","app","--no-sign",*features,"--config",json.dumps(config)],cwd=ROOT,env=e,check=True)
    bundle=build/"cargo/debug/bundle/macos"/APP_BUNDLE_NAME
    if not bundle.is_dir(): raise infra.LocalError("独立账号 App 构建输出缺失。")
    return bundle

def build_host(build=BUILD):
    parent=HOST/".local"/build.name/"builds"
    parent.mkdir(mode=0o700,parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=parent) as temp:
        candidate=Path(temp)/"desktop-host"
        subprocess.run(["go","build","-trimpath","-buildvcs=false","-o",candidate,"./cmd/desktop-host"],cwd=HOST,check=True)
        requirement, code_hash = sign_new_host(candidate)
        # Build both halves of the private media bridge from this checkout.
        # The legacy development receipt can refer to an older adapter.
        media_dir=Path(temp)/"media"
        subprocess.run(["/bin/bash",HOST/"scripts/build-artifact-adapter.sh",media_dir],cwd=HOST,check=True)
        media=media_dir/"yijie-artifact-mcp"
        receipt=json.loads((media_dir/"yijie-artifact-mcp.build.json").read_text())
        recorded=receipt["sha256"]
        if receipt["collection"]!="successful-cargo-compiler-artifact" or media.resolve()!=media or not media.is_file():
            raise infra.LocalError("本次构建缺少可核验的媒体工具制品。")
        with media.open("rb") as f:
            if hashlib.file_digest(f,"sha256").hexdigest()!=recorded:raise infra.LocalError("媒体工具与本次构建记录不同。")
        dest=parent/hashlib.sha256((code_hash+requirement+recorded).encode()).hexdigest()/"desktop-host"
        dest.parent.mkdir(mode=0o700,exist_ok=True)
        try: os.link(candidate,dest)
        except FileExistsError:
            if dest.resolve(strict=True)!=dest or not dest.is_file():raise infra.LocalError("账号 Host 制品路径异常。")
            if verified_host_hash(dest, requirement) != code_hash:
                raise infra.LocalError("账号 Host 制品版本不符。")
        install_media_adapter(media, dest.parent, Path(temp), recorded)
        return dest

def install_media_adapter(source, dest, staging, digest):
    checksum = source.with_suffix(".sha256")
    expected = (digest + "\n").encode("ascii")
    if checksum.resolve() != checksum or checksum.read_bytes() != expected:
        raise infra.LocalError("日常媒体工具的发布校验文件不匹配。")
    for path in (source, checksum):
        target = dest / path.name
        if not target.exists():
            copy = staging / path.name
            shutil.copy2(path, copy)
            try:
                os.link(copy, target)
            except FileExistsError:
                pass
        if target.resolve() != target or not target.is_file():
            raise infra.LocalError("账号媒体工具安装路径异常。")
        if path == checksum:
            valid = target.read_bytes() == expected
        else:
            with target.open("rb") as data:
                valid = hashlib.file_digest(data, "sha256").hexdigest() == digest
        if not valid:
            raise infra.LocalError("账号媒体工具与日常发布清单不符。")


def personal_web_service(runtime):
    root=infra.STATE/"web"
    source=ROOT.parent/"yijie-infra/scripts/builtin-web-session.py"
    sp=importlib.util.spec_from_file_location("account_web_certificates",source)
    module=importlib.util.module_from_spec(sp);sp.loader.exec_module(module)
    if not root.exists():
        with tempfile.TemporaryDirectory(dir=infra.STATE) as temporary:
            stage=Path(temporary)/"web";stage.mkdir(mode=0o700)
            module.certificates(stage);stage.rename(root)
    if root.resolve()!=root or root.stat().st_uid!=os.getuid() or root.stat().st_mode & 0o077:
        raise infra.LocalError("账号网页服务目录保护状态不符。")
    binroot=ROOT.parent/"yijie-connectors/.local/feat179/web"
    binroot.mkdir(mode=0o700,parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(dir=binroot) as temp:
        binary=Path(temp)/"web-executor"
        subprocess.run(["go","build","-trimpath","-buildvcs=false","-o",binary,"./cmd/web-executor"],cwd=ROOT.parent/"yijie-connectors",check=True)
        with binary.open("rb") as f: sha=hashlib.file_digest(f,"sha256").hexdigest()
        dest=binroot/sha/"web-executor";dest.parent.mkdir(mode=0o700,exist_ok=True)
        try: os.link(binary,dest)
        except FileExistsError:
            if dest.resolve()!=dest:raise infra.LocalError("网页执行器制品路径异常。")
            with dest.open("rb") as f:
                if hashlib.file_digest(f,"sha256").hexdigest()!=sha:raise infra.LocalError("网页执行器制品版本不符。")
    key=runtime.get("YIJIE_PERSONAL_KIMI_KEY_FILE")
    if not key: return None
    e=infra.env()
    e.update(YIJIE_WEB_EXECUTOR_ADDRESS="127.0.0.1:19449",YIJIE_WEB_API_ORIGIN="https://127.0.0.1:19450",
             YIJIE_WEB_SERVICE_CERT_FILE=str(root/"web-executor.pem"),YIJIE_WEB_SERVICE_KEY_FILE=str(root/"web-executor.key"),
             YIJIE_WEB_SERVICE_CA_FILE=str(root/"ca.pem"),YIJIE_WEB_WORKER_MANIFEST=str(ROOT.parent/"yijie-connectors/bin/market-worker/current.json"),
             YIJIE_WEB_KIMI_KEY_FILE=key)
    return dest,e

def runtime_paths(use_operator_store=False):
    # Read only the reproducible Runtime candidate already used by this workspace.
    # The model credential is passed as its managed path to Host, never read here.
    keys=infra.STATE/"providers"
    if use_operator_store and not (infra.STATE/"active-account-cutover.json").exists():
        keys.mkdir(mode=0o700,exist_ok=True)
        for name in ("minimax-api-key","kimi-api-key"):
            old=HOST/".local/secrets"/name;dest=keys/name
            if name=="kimi-api-key" and not old.exists():continue
            if old.resolve()!=old or not old.is_file() or old.stat().st_uid!=os.getuid() or old.stat().st_mode & 0o077 or not 0<old.stat().st_size<=8192:
                raise infra.LocalError("原模型服务凭据的本机保护状态异常。")
            if dest.exists():
                if dest.resolve()!=dest or dest.stat().st_uid!=os.getuid() or dest.stat().st_mode & 0o077 or dest.read_bytes()!=old.read_bytes():raise infra.LocalError("账号模型凭据与原配置不符。")
            else:
                with dest.open("xb") as f:f.write(old.read_bytes());f.flush();os.fsync(f.fileno())

    binary,manifest=model_runtime()
    result=dict(YIJIE_PERSONAL_RUNTIME_BINARY=str(binary),YIJIE_PERSONAL_RUNTIME_MANIFEST=str(manifest),
                YIJIE_PERSONAL_MODEL_KEY_FILE=str(keys/"minimax-api-key"))
    if (keys/"kimi-api-key").is_file():result["YIJIE_PERSONAL_KIMI_KEY_FILE"]=str(keys/"kimi-api-key")
    return result

def host_identity(user,tenant,operator_root=None):
    installation=uuid.UUID(json.loads((infra.STATE/"installation.json").read_text())["id"])
    key=str(uuid.uuid5(installation,f"account-host/{user}/{tenant}"))
    base=(operator_root or infra.STATE)/"host-identities";base.mkdir(mode=0o700,exist_ok=True)
    dest=base/key;dest.mkdir(mode=0o700,exist_ok=True)
    if dest.is_symlink() or dest.stat().st_uid != os.getuid() or dest.stat().st_mode & 0o077:
        raise infra.LocalError("账号 Host 的专属凭据目录不可用。")
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        stage=Path(tmp)
        issue_leaf(key,stage)
        for name in ("host.key","host.pem"):
            os.replace(stage/name,dest/name)
    return key

def issue_leaf(key,dest):
    # The CA stays in the operator directory. Only a leaf identity is passed
    # to this process generation of the account Host.
    infra.quiet(["openssl","req","-new","-newkey","rsa:2048","-nodes","-subj","/CN=Yijie account Host",
                 "-keyout",dest/"host.key","-out",dest/"host.csr"])
    infra.plain(dest/"client.ext","basicConstraints=critical,CA:FALSE\nextendedKeyUsage=clientAuth\nsubjectAltName=URI:spiffe://yijie.local/feat-178/host/"+key+"\n")
    infra.quiet(["openssl","x509","-req","-in",dest/"host.csr","-CA",infra.STATE/"ca.pem","-CAkey",infra.STATE/"ca.key",
                 "-set_serial","0x"+secrets.token_hex(15),"-days","1","-sha256","-extfile",dest/"client.ext","-out",dest/"host.pem"])
    (dest/"host.csr").unlink();(dest/"client.ext").unlink()

def serve_host_bindings(channel, issue_identity):
    while request := channel.readline(160):
        try:
            data = json.loads(request)
            if set(data) != {"user_id", "tenant_id"}:
                raise ValueError
            user, tenant = (uuid.UUID(data[name]) for name in ("user_id", "tenant_id"))
            if not user.int or not tenant.int:
                raise ValueError
            reply = issue_identity(user, tenant) + "\n"
        except (ValueError, OSError, infra.LocalError, subprocess.CalledProcessError):
            reply = "unavailable\n"
        channel.write(reply.encode())

def run_account_app(app,env,operator_root=None):
    # Only the owned native client inherits the socket. It requests its leaf
    # after the API has authenticated the workspace and returned both UUIDs.
    operator,client=socket.socketpair()
    with operator,client:
        env=dict(env,YIJIE_PERSONAL_OPERATOR_FD=str(client.fileno()))
        with subprocess.Popen([str(app)], cwd=ROOT, env=env, pass_fds=(client.fileno(),)) as process:
            client.close()
            with operator.makefile("rwb",buffering=0) as channel:
                try:
                    serve_host_bindings(channel, functools.partial(host_identity, operator_root=operator_root))
                except (BrokenPipeError, ConnectionResetError):
                    pass  # The client closed its endpoint during normal shutdown.
            return process.wait()

def browser_trust():
    test=subprocess.run(["security","verify-cert","-q","-p","ssl","-s","localhost","-c",str(infra.STATE/"edge/server.pem")],capture_output=True)
    if test.returncode:raise infra.LocalError("浏览器尚未信任专属本地 CA。请使用 pnpm tauri:login-local --trust 确认，仅信任 localhost。")

class SmsConfigurationCancelled(Exception):
    pass

def configure(binary):
    result=subprocess.run([binary,"configure-open"],env=infra.env())
    if result.returncode==2:raise SmsConfigurationCancelled("已取消短信配置，未发送短信。")
    result.check_returncode()
    # Use a fresh, noninteractive process, just as the next start would.
    sms_status(binary).check_returncode()

def sms_status(binary):
    result = subprocess.run([binary,"status"],env=infra.env())
    if result.returncode == 3:
        raise infra.LocalError("短信工具无法静默读取登录钥匙串。解锁后可用 --authorize-sms 为当前构建授权。")
    return result

def qualification_result(directory, run, *, account_login=False):
    if (directory/"timeout.json").is_file():
        return 7
    if account_login:
        try:
            proof=json.loads((directory/"account-login.json").read_text())
            if proof["run"] != run or proof["route"] != "/chat" or not all(
                uuid.UUID(proof[key]).int for key in ("user_id","tenant_id")
            ):
                return 4
            if type(proof["revision"]) is not int or type(proof["balance_hundredths"]) is not int:
                return 4
            return 0 if proof["revision"] >= 1 and (proof["revision"] != 1 or proof["balance_hundredths"] == 3000) else 5
        except FileNotFoundError:
            return 1
        except (OSError, KeyError, TypeError, ValueError):
            return 4
    if (directory/"opening-balance.json").is_file():
        return 5
    proof_file = directory/"binding.json"
    if not proof_file.is_file():
        return 1
    try:
        proof = json.loads(proof_file.read_text())
    except (ValueError, OSError):
        return 4
    expected = dict(run=run, route="/chat", fresh_sms=True, workspace=True, protected_storage=True,
                    balance_hundredths=3000, host_bound=True, native_turn_started=False)
    return 0 if proof == expected else 6

@contextlib.contextmanager
def service(binary,args,e,*,cwd=None):
    process=subprocess.Popen([str(binary),*args],env=e,cwd=cwd)
    try:yield process
    finally:
        if process.poll() is None:process.terminate()
        # Both owned services handle SIGTERM and finish their normal shutdown.
        process.wait()

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--account-candidate", action="store_true", help="Compatibility alias for the standard personal account build")
    parser.add_argument("--verification-sms-limit", dest="verification_sms_limit", type=int, choices=[0,1], default=None,
                        help="Optional maximum provider dispatch attempts for this whole account verification (ledger runs default to 0)")
    parser.add_argument("--verify-transfer",type=uuid.UUID,help="Display the separately funded isolated ledger preview in this actual signed-in workspace")
    args=parser.add_mutually_exclusive_group()
    args.add_argument("--first-full-access-acceptance", action="store_true",
                      help="Run the signed development client with fresh local chat data and real account/model services")
    args.add_argument("--qualify-ledger",nargs=2,type=uuid.UUID,metavar=("RECEIVER_LOGIN","OPERATOR_PROOF"),help="Observe an isolated source-ledger transfer through the signed account client")
    for flag in ["prepare","build-only","configure","sms-status","authorize-sms","diagnose-sms","check-media-credential","authorize-media-credential","trust","status","stop","qualify"]:
        args.add_argument("--"+flag,action="store_true")
    parser.add_argument("--ready", action="store_true", help="Check the running account API and its database without starting services")
    opts=parser.parse_args()
    os.umask(0o077)
    if opts.first_full_access_acceptance and (opts.verify_transfer or opts.verification_sms_limit is not None):
        parser.error("--first-full-access-acceptance uses the standard signed account and model services")
    if opts.verify_transfer and (opts.qualify or opts.qualify_ledger or opts.verification_sms_limit not in (0,1)):
        parser.error("--verify-transfer requires the normal account client and an explicit verification SMS budget")
    if opts.verification_sms_limit is not None and any((opts.prepare, opts.configure, opts.build_only, opts.status, opts.stop, opts.trust, opts.authorize_sms, opts.diagnose_sms, opts.sms_status, opts.check_media_credential, opts.authorize_media_credential)):
        parser.error("--verification-sms-limit requires an account client launch")
    if opts.qualify_ledger:
        opts.qualify=True
    if opts.ready:
        try:
            ctx=ssl.create_default_context(cafile=str(infra.STATE/"ca.pem"))
            with urlopen("https://localhost:19443/ready",context=ctx,timeout=3) as response:
                return 0 if response.status == 204 else 1
        except (OSError,ValueError):
            return 1
    if opts.status or opts.trust:
        what="status" if opts.status else "trust"
        subprocess.run([sys.executable,"-B",str(ROOT.parent/"yijie-infra/scripts/personal-local.py"),what],check=True);return
    if not infra.STATE.is_dir():
        if opts.stop:
            raise infra.LocalError("本机没有此账号环境。")
        if not (opts.prepare or opts.configure):
            raise infra.LocalError("账号服务尚未配置，请联系维护人员准备短信登录环境。")
        infra.prepare()
    if opts.check_media_credential or opts.authorize_media_credential:
        with build_lock(CANDIDATE):
            host=build_host(CANDIDATE)
        env=dict(infra.env(), **media_environment(ROOT), YIJIE_AGENT_HOST_HOME=str(infra.STATE))
        flag="--authorize-media-credential" if opts.authorize_media_credential else "--check-media-credential"
        return subprocess.run([host,flag],env=env).returncode
    if opts.build_only:
        with build_lock(CANDIDATE):
            build_host(CANDIDATE)
            desktop_build(CANDIDATE)
        return
    with (infra.STATE/"client.lock").open("a") as lock:
        deadline = time.monotonic() + (30 if opts.stop else 0)
        while True:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                if time.monotonic() >= deadline:
                    raise infra.LocalError("账号客户端正在使用此环境，请先正常退出。")
                time.sleep(0.2)
        return run_locked(opts)

@contextlib.contextmanager
def build_lock(build):
    build.mkdir(mode=0o700,parents=True,exist_ok=True)
    with (build/"build.lock").open("a") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX)
        yield

def run_locked(opts):
    if opts.stop:
        infra.compose("stop","-t","-1")
        return
    build = CANDIDATE
    api, adapter = infra.build_account_candidate()
    if opts.sms_status or opts.authorize_sms or opts.diagnose_sms:
        if opts.diagnose_sms:
            return subprocess.run([adapter,"diagnose"],env=infra.env()).returncode
        if opts.authorize_sms:
            result=subprocess.run([adapter,"authorize"],env=infra.env())
            if result.returncode:sys.exit(result.returncode)
        sys.exit(sms_status(adapter).returncode)
    if not (opts.prepare or opts.build_only or opts.configure):
        desktop_identity()
    infra.prepare()
    if opts.prepare:
        infra.db(api);infra.idp();return
    if opts.qualify_ledger:
        # The SMS identity DB stays in place; the API migrates a fresh rehearsal schema.
        infra.check_database_identity("account-db","yijie_personal","yijie_personal_178")
    else:
        infra.db(api)
    if opts.configure:
        configure(adapter);return
    browser_trust()
    infra.idp()
    status=sms_status(adapter)
    if status.returncode==4:
        raise infra.LocalError("短信登录尚未配置，请联系维护人员配置账号服务。")
    status.check_returncode()
    hot_reload = not opts.qualify and not opts.verify_transfer and opts.verification_sms_limit is None
    with build_lock(build):
        app=sign_desktop(desktop_build(build, hot_reload=hot_reload),build/"signed")
        host=build_host(build)
    if subprocess.run(["/usr/bin/swift", ROOT/"scripts/register-account-return.swift", ROOT, app.parents[2]]).returncode:
        print("暂未更新易界 AI 的浏览器返回链接关联。", file=sys.stderr)
    runtime={}
    if not opts.qualify:
        try:runtime=runtime_paths(use_operator_store=bool(opts.verify_transfer))
        except (OSError,infra.LocalError):print("账号 Runtime 暂不可用，仍可登录并查看个人工作空间。",file=sys.stderr)
    run_id = str(uuid.UUID(os.environ["FEAT178_QUALIFICATION_RUN_ID"])) if opts.qualify and "FEAT178_QUALIFICATION_RUN_ID" in os.environ else str(uuid.uuid4())
    receipt_dir=infra.STATE/"qualification"/run_id
    if opts.qualify:
        seconds = int(os.environ.get("FEAT178_QUALIFICATION_SECONDS", "900"))
        if not 1 <= seconds <= 3600:
            raise infra.LocalError("账号验证时限必须在 1 至 3600 秒之间。")
        receipt_dir.mkdir(mode=0o700,parents=True)
        print("本轮联通验证标识 "+run_id,flush=True)
    bounded_sms = opts.qualify_ledger or opts.verification_sms_limit is not None
    if bounded_sms and not opts.qualify:
        receipt_dir.mkdir(mode=0o700,parents=True)
    sms_args = (["serve-ledger-rehearsal",run_id,str(opts.verification_sms_limit or 0)] if bounded_sms
                else ["serve-open"])
    api_args=["serve"]
    if opts.qualify_ledger:
        api_args=["serve-ledger-rehearsal",run_id,*(str(x) for x in opts.qualify_ledger)]
        (receipt_dir/"native").mkdir(mode=0o700)
    api_env=infra.env()
    cutover_env={}
    if not opts.qualify:
        try:
            api_env.update(editor_environment())
        except (OSError, ValueError, KeyError) as error:
            print(f"工作流示例画布尚未安装或校验失败：{error}", file=sys.stderr)
    if opts.verify_transfer:
        api_env["YIJIE_ACCOUNT_PREVIEW_RUN"]=str(opts.verify_transfer)
        cutover_env.update(YIJIE_ACCOUNT_PREVIEW_RUN=str(opts.verify_transfer),YIJIE_ACCOUNT_CUTOVER_RUN=str(opts.verify_transfer))
    publication=contextlib.nullcontext()
    active=infra.STATE/"active-account-cutover.json"
    if active.is_file() and not opts.qualify and not opts.first_full_access_acceptance:
        marker=json.loads(active.read_text())
        transfer=str(uuid.UUID(marker["run"]))
        work=infra.STATE/"migrations"/transfer
        if not (work/"published.json").is_file():
            cutover_env["YIJIE_ACCOUNT_CUTOVER_RUN"]=transfer
            publication=service(api,["publish-cutover",transfer],infra.env(),cwd=API)
    executor=contextlib.nullcontext()
    if not opts.qualify and (web:=personal_web_service(runtime)):
        api_env["YIJIE_PERSONAL_WEB"]="true"
        executor=service(web[0],[],web[1])
    client_env = dict(app_env(build))
    if not (opts.qualify or bounded_sms or opts.first_full_access_acceptance):
        client_env["YIJIE_PERSONAL_DAILY_SESSION"] = "true"
    if opts.first_full_access_acceptance:
        # Keep the normal directory depth. The Host still denies the entire
        # signed application's data root, including the daily account data.
        base = Path.home() / "Library/Application Support/ai.yijie.feat178.desktop"
        if base.resolve() != base:
            raise infra.LocalError("账号数据根目录不可用。")
        base.mkdir(mode=0o700, parents=True, exist_ok=True)
        folder = base / f"first-full-access-{run_id}"
        folder.mkdir(mode=0o700, exist_ok=False)
        client_env.update(YIJIE_FIRST_FULL_ACCESS_RUN=run_id, VITE_YIJIE_FIRST_FULL_ACCESS_RUN=run_id)
        print(f"首次完全访问验收 · 新建空资料目录 {folder}", flush=True)
    frontend = account_dev_ui(ROOT, client_env) if hot_reload else contextlib.nullcontext({})
    with (
        frontend as ui_env,
        publication,
        executor,
        service(api, api_args, api_env, cwd=API if opts.qualify_ledger or opts.verify_transfer else None) as api,
        service(adapter, sms_args, infra.env()) as sms,
    ):
        infra.wait_url("https://localhost:19443/ready")
        if api.poll() is not None or sms.poll() is not None:raise infra.LocalError("账号 API 或短信适配器未能启动。")
        with host.open("rb") as hf: host_digest=hashlib.file_digest(hf,"sha256").hexdigest()
        e=dict(client_env, YIJIE_PERSONAL_HOST_BINARY=str(host), YIJIE_PERSONAL_HOST_SHA256=host_digest)
        e.update(runtime)
        e.update(cutover_env)
        e.update(ui_env)
        if opts.qualify:
            e.update(YIJIE_PERSONAL_QUALIFICATION="true",YIJIE_PERSONAL_RUN=run_id,
                     YIJIE_PERSONAL_QUALIFY_SECONDS=str(seconds))
            e["YIJIE_ACCOUNT_OBSERVE_LOGIN"] = "true"
        if opts.qualify_ledger: e["YIJIE_ACCOUNT_LEDGER_REHEARSAL"]="true"
        code=run_account_app(app,e,receipt_dir if opts.qualify_ledger else None)
        if code:
            if opts.qualify:
                return 8  # cause unknown until diagnosed
            raise infra.LocalError("账号客户端异常退出。")
    if client_env.get("YIJIE_PERSONAL_DAILY_SESSION") == "true":
        # A browser tab can outlive the session. A bare signed executable has
        # no operator connection, so cold returns must enter the normal launcher.
        if subprocess.run([sys.executable, "-B", ROOT/"scripts/install-development-entry.py",
                           "--register-browser-return"]).returncode:
            print("易界 AI 已退出，浏览器返回链接的冷启动入口暂未登记。", file=sys.stderr)
    if opts.qualify:
        # Both child services have completed their normal shutdown here.
        infra.plain(receipt_dir/"normal-exit.json",json.dumps({"run":run_id,"normal_exit":True,"exit_code":code})+"\n")
        if opts.qualify_ledger:
            released = receipt_dir/"ledger-keys-released.json"
            database = receipt_dir/"ledger-cleanup.json"
            if (not released.is_file() or json.loads(released.read_text())!={"run":run_id,"released":True} or
                not database.is_file() or json.loads(database.read_text())!={"run":run_id,"schema_released":True}):
                raise infra.LocalError("演练资源尚未完成正常清理。")
            for name in ("native","host-identities"):
                owned=receipt_dir/name
                if owned.is_dir() and owned.resolve(strict=True)==owned: shutil.rmtree(owned)
            if (receipt_dir/"timeout.json").exists():
                verdict = 7
            elif (receipt_dir/"ledger-error.json").exists():
                verdict = 5
            else:
                verdict = 0 if all((receipt_dir/name).is_file() for name in ("ledger-readback.json","ledger-rendered.json")) else 1
            infra.plain(receipt_dir/"ledger-verdict.json",json.dumps({"run":run_id,"launcher_code":verdict})+"\n")
            return verdict
        return qualification_result(receipt_dir,run_id,account_login=True)

if __name__=="__main__":
    try:sys.exit(main())
    except SmsConfigurationCancelled as e:
        print(e,file=sys.stderr);sys.exit(2)
    except (SigningRequired,infra.LocalError) as e:
        print(e,file=sys.stderr);sys.exit(3)
    except (subprocess.CalledProcessError,OSError) as e:
        print("FEAT-178 本地启动未完成。请检查上方的构建、签名或服务状态。",file=sys.stderr);sys.exit(1)
