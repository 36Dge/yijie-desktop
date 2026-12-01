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
import subprocess
import sys
import uuid
import tempfile
from personal_signing import SigningRequired, desktop_identity, sign_desktop

ROOT=Path(__file__).resolve().parents[1]
API=ROOT.parent/"yijie-api"
HOST=ROOT.parent/"yijie-agent-host"
SPEC=importlib.util.spec_from_file_location("personal_infra",ROOT.parent/"yijie-infra/scripts/personal-local.py")
infra=importlib.util.module_from_spec(SPEC);SPEC.loader.exec_module(infra)
BUILD=ROOT/".local/feat178"
CANDIDATE=ROOT/".local/feat179"

@functools.lru_cache(maxsize=1)
def model_runtime():
    """Select only the exact multi-model Runtime already pinned by this checkout."""
    lock=json.loads((ROOT/"contracts/runtime-kimi-k31-pro.candidate.json").read_text())["authority"]
    candidates=ROOT.parent/"yijie-codex/.yijie/build"
    for manifest in sorted(candidates.glob("*/aarch64-apple-darwin/runtime-manifest.json")):
        if manifest.is_symlink() or hashlib.sha256(manifest.read_bytes()).hexdigest()!=lock["runtime_manifest_sha256"]:
            continue
        binary=manifest.with_name("codex")
        if not binary.is_file() or binary.resolve()!=binary: continue
        with binary.open("rb") as stream:
            if hashlib.file_digest(stream,"sha256").hexdigest()==lock["runtime_artifact"]["sha256"]:
                return binary,manifest
    return None

@functools.lru_cache(maxsize=1)
def expert_resources():
    if not model_runtime():return None
    pin=json.loads((ROOT/"contracts/experts-assets-feat164.candidate.json").read_text())
    manifest=ROOT.parent/"yijie-connectors/bin/market-worker/current.json"
    if not manifest.is_file():return None
    for bundle in [ROOT/".local/feat164-kimi-k31/skill-packages-experts",ROOT.parent/"yijie-skills/dist/skills-experts-feat164-s4"]:
        if all((bundle/name).is_file() and hashlib.sha256((bundle/name).read_bytes()).hexdigest()==pin[key]
               for name,key in [("bundle-manifest.json","manifest_sha256"),("authority.json","authority_sha256")]):
            return bundle,manifest
    return None

def app_env(build=BUILD):
    e=infra.env()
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
    if model_runtime():
        e.update(VITE_YIJIE_CHAT_MODELS_ENABLED="true",VITE_YIJIE_KIMI_K31_PRO_CANDIDATE="true",
                 YIJIE_CHAT_MODELS_ENABLED="true",YIJIE_KIMI_K31_PRO_CANDIDATE="true")
    if resources:=expert_resources():
        e.update(VITE_YIJIE_EXPERTS_ENABLED="true",YIJIE_PERSONAL_EXPERTS_ENABLED="true",
                 VITE_YIJIE_FEAT174_NATIVE_SKILLS="true",YIJIE_FEAT174_NATIVE_SKILLS="true",
                 YIJIE_MARKET_WORKER_MANIFEST=str(resources[1]))
    return e

def desktop_build(build=BUILD):
    e=app_env(build)
    features=["--features","kimi-k31-pro-candidate"] if model_runtime() else []
    config=json.loads((ROOT/"src-tauri/tauri.personal-local.conf.json").read_text())
    if build == CANDIDATE:
        config["build"] = {"beforeBuildCommand": "pnpm exec vite build --outDir .local/feat179/frontend",
                           "frontendDist": "../.local/feat179/frontend"}
    if resources:=expert_resources():
        config["bundle"]={"resources":{str(resources[0]):"skill-packages-experts"}}
    subprocess.run(["pnpm","exec","tauri","build","--debug","--bundles","app","--no-sign",*features,"--config",json.dumps(config)],cwd=ROOT,env=e,check=True)
    bundle=build/"cargo/debug/bundle/macos/易界账号验证.app"
    if not bundle.is_dir(): raise infra.LocalError("独立账号 App 构建输出缺失。")
    return bundle

def build_host(build=BUILD):
    p=HOST/".local"/build.name/"desktop-host";p.parent.mkdir(parents=True,exist_ok=True)
    subprocess.run(["go","build","-trimpath","-o",str(p),"./cmd/desktop-host"],cwd=HOST,check=True)
    return p

def runtime_paths():
    # Read only the reproducible Runtime candidate already used by this workspace.
    # The model credential is passed as its managed path to Host, never read here.
    keys=HOST/".local/secrets"
    selected=model_runtime()
    if selected:
        binary,manifest=selected
        result=dict(YIJIE_PERSONAL_RUNTIME_BINARY=str(binary),YIJIE_PERSONAL_RUNTIME_MANIFEST=str(manifest),
                    YIJIE_PERSONAL_MODEL_KEY_FILE=str(keys/"minimax-api-key"))
        if (keys/"kimi-api-key").is_file():result["YIJIE_PERSONAL_KIMI_KEY_FILE"]=str(keys/"kimi-api-key")
        return result
    lock=json.loads((ROOT/"contracts/runtime-input-only.candidate.json").read_text())
    root=ROOT.parent/"yijie-codex/.yijie/build/input-only/aarch64-apple-darwin"
    for name,expected in (("codex",lock["runtime_artifact"]["sha256"]),("runtime-manifest.json",lock["runtime_manifest_sha256"])):
        with (root/name).open("rb") as artifact:
            if hashlib.file_digest(artifact,"sha256").hexdigest()!=expected:
                raise infra.LocalError("账号客户端的固定 Runtime 校验未通过。")
    return dict(YIJIE_PERSONAL_RUNTIME_BINARY=str(root/"codex"),YIJIE_PERSONAL_RUNTIME_MANIFEST=str(root/"runtime-manifest.json"),
                YIJIE_PERSONAL_MODEL_KEY_FILE=str(HOST/".local/secrets/minimax-api-key"))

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

def run_account_app(app,env,operator_root=None):
    # Only the owned native client inherits the socket. It requests its leaf
    # after the API has authenticated the workspace and returned both UUIDs.
    operator,client=socket.socketpair()
    with operator,client:
        env=dict(env,YIJIE_PERSONAL_OPERATOR_FD=str(client.fileno()))
        with subprocess.Popen([str(app)],env=env,pass_fds=(client.fileno(),)) as process:
            client.close()
            with operator.makefile("rwb",buffering=0) as channel:
                request=channel.readline(160)
                if request:
                    try:
                        data=json.loads(request)
                        if set(data)!={"user_id","tenant_id"}:raise ValueError
                        user,tenant=(uuid.UUID(data[name]) for name in ("user_id","tenant_id"))
                        if not user.int or not tenant.int:raise ValueError
                        instance=host_identity(user,tenant,operator_root)
                        channel.write((instance+"\n").encode())
                    except (ValueError,OSError,infra.LocalError,subprocess.CalledProcessError):
                        with contextlib.suppress(OSError):channel.write(b"unavailable\n")
            return process.wait()

def browser_trust():
    test=subprocess.run(["security","verify-cert","-q","-p","ssl","-s","localhost","-c",str(infra.STATE/"edge/server.pem")],capture_output=True)
    if test.returncode:raise infra.LocalError("浏览器尚未信任专属本地 CA。请使用 pnpm tauri:login-local --trust 确认，仅信任 localhost。")

class SmsConfigurationCancelled(Exception):
    pass

def configure(binary, *, action="setup"):
    result=subprocess.run([binary,action],env=infra.env())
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
    parser.add_argument("--account-candidate", action="store_true", help="Use the isolated FEAT-179 account build")
    parser.add_argument("--verification-sms-limit", dest="verification_sms_limit", type=int, choices=[0,1], default=None,
                        help="Optional maximum provider dispatch attempts for this whole account verification (ledger runs default to 0)")
    args=parser.add_mutually_exclusive_group()
    args.add_argument("--qualify-ledger",nargs=2,type=uuid.UUID,metavar=("RECEIVER_LOGIN","OPERATOR_PROOF"),help="Observe an isolated source-ledger transfer through the signed account client")
    args.add_argument("--renew-sms-budget", metavar="YYYY-MM", help="Allocate the configured cap for the named UTC month")
    for flag in ["prepare","build-only","configure","sms-status","authorize-sms","diagnose-sms","trust","status","stop","qualify"]:
        args.add_argument("--"+flag,action="store_true")
    opts=parser.parse_args()
    os.umask(0o077)
    if opts.verification_sms_limit is not None and (not opts.account_candidate or any((opts.prepare, opts.configure, opts.renew_sms_budget, opts.build_only, opts.status, opts.stop, opts.trust, opts.authorize_sms, opts.diagnose_sms, opts.sms_status))):
        parser.error("--verification-sms-limit requires an account client launch")
    if opts.qualify_ledger:
        if not opts.account_candidate: parser.error("--qualify-ledger requires --account-candidate")
        opts.qualify=True
    if opts.status or opts.trust:
        what="status" if opts.status else "trust"
        subprocess.run([sys.executable,"-B",str(ROOT.parent/"yijie-infra/scripts/personal-local.py"),what],check=True);return
    if opts.renew_sms_budget and not opts.account_candidate:
        parser.error("SMS allocations require --account-candidate")
    if opts.account_candidate and not infra.STATE.is_dir() and not (opts.prepare or opts.configure):
        raise infra.LocalError("账号服务尚未配置，请联系维护人员准备登录环境。")
    if not infra.STATE.is_dir():
        if opts.stop:
            raise infra.LocalError("本机没有此账号环境。")
        infra.prepare()
    with (infra.STATE/"client.lock").open("a") as lock:
        try: fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError: raise infra.LocalError("账号客户端正在使用此环境，请先正常退出。")
        return run_locked(opts)

def run_locked(opts):
    if opts.stop:
        infra.compose("stop","-t","-1")
        return
    build = CANDIDATE if opts.account_candidate else BUILD
    if opts.account_candidate:
        api, adapter = infra.build_account_candidate()
    else:
        infra.build()
        api, adapter = infra.BUILD/"personal-local", infra.BUILD/"personal-sms"
    if opts.sms_status or opts.authorize_sms or opts.diagnose_sms:
        if opts.diagnose_sms:
            return subprocess.run([adapter,"diagnose"],env=infra.env()).returncode
        if opts.authorize_sms:
            result=subprocess.run([adapter,"authorize"],env=infra.env())
            if result.returncode:sys.exit(result.returncode)
        sys.exit(sms_status(adapter).returncode)
    if not (opts.prepare or opts.build_only or opts.configure or opts.renew_sms_budget):
        desktop_identity()
    infra.prepare()
    if opts.build_only:
        build_host(build);desktop_build(build);return
    if opts.prepare:
        infra.db(api);infra.idp();return
    if opts.qualify_ledger:
        # The SMS identity DB stays in place; the API migrates a fresh rehearsal schema.
        infra.check_database_identity("account-db","yijie_personal","yijie_personal_178")
    else:
        infra.db(api)
    if opts.configure:
        configure(adapter,action="configure-open" if opts.account_candidate else "configure");return
    if opts.renew_sms_budget:
        subprocess.run([adapter,"renew-budget",opts.renew_sms_budget],env=infra.env(),check=True);return
    browser_trust()
    infra.idp()
    status=sms_status(adapter)
    if status.returncode==4 and opts.account_candidate:
        raise infra.LocalError("短信登录尚未配置，请联系维护人员配置账号服务。")
    if status.returncode==4:configure(adapter)
    else:status.check_returncode()
    app=sign_desktop(desktop_build(build),build/"signed")
    host=build_host(build)
    runtime={}
    if not opts.qualify:
        try:runtime=runtime_paths()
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
                else ["serve-open" if opts.account_candidate else "serve"])
    api_args=["serve"]
    if opts.qualify_ledger:
        api_args=["serve-ledger-rehearsal",run_id,*(str(x) for x in opts.qualify_ledger)]
        (receipt_dir/"native").mkdir(mode=0o700)
    with service(api,api_args,infra.env(),cwd=API if opts.qualify_ledger else None) as api,service(adapter,sms_args,infra.env()) as sms:
        infra.wait_url("https://localhost:19443/ready")
        if api.poll() is not None or sms.poll() is not None:raise infra.LocalError("账号 API 或短信适配器未能启动。")
        while True:
            with host.open("rb") as hf: host_digest=hashlib.file_digest(hf,"sha256").hexdigest()
            e=app_env(build);e.update(YIJIE_PERSONAL_HOST_BINARY=str(host),YIJIE_PERSONAL_HOST_SHA256=host_digest)
            e.update(runtime)
            if opts.qualify:
                e.update(YIJIE_PERSONAL_QUALIFICATION="true",YIJIE_PERSONAL_RUN=run_id,
                         YIJIE_PERSONAL_QUALIFY_SECONDS=str(seconds))
                if opts.account_candidate:
                    e["YIJIE_ACCOUNT_OBSERVE_LOGIN"] = "true"
            if opts.qualify_ledger: e["YIJIE_ACCOUNT_LEDGER_REHEARSAL"]="true"
            code=run_account_app(app,e,receipt_dir if opts.qualify_ledger else None)
            if opts.qualify:
                if code not in (0,87):
                    return 8  # cause unknown until diagnosed
                break
            if code!=87:
                if code:raise infra.LocalError("账号客户端异常退出。")
                break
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
        return qualification_result(receipt_dir,run_id,account_login=opts.account_candidate)

if __name__=="__main__":
    try:sys.exit(main())
    except SmsConfigurationCancelled as e:
        print(e,file=sys.stderr);sys.exit(2)
    except (SigningRequired,infra.LocalError) as e:
        print(e,file=sys.stderr);sys.exit(3)
    except (subprocess.CalledProcessError,OSError) as e:
        print("FEAT-178 本地启动未完成。请检查上方的构建、签名或服务状态。",file=sys.stderr);sys.exit(1)
