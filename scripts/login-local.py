#!/usr/bin/env python3
"""Launch the separately signed FEAT-178 account client; never launch the Demo."""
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
TARGET=BUILD/"cargo"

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

def app_env():
    e=infra.env()
    e.update(VITE_YIJIE_ENV="local",VITE_YIJIE_LOGIN_PROFILE="phone_sms",VITE_YIJIE_CHAT_LOCAL_UI_ENABLED="true",
             VITE_YIJIE_AUTHORITATIVE_PERMISSION_UI_ENABLED="true",YIJIE_DESKTOP_NATIVE_AUTH_ENABLED="true",
             YIJIE_DESKTOP_AUTH_ENVIRONMENT="local-integration",YIJIE_DESKTOP_OIDC_ISSUER=infra.ISSUER,
             YIJIE_DESKTOP_OIDC_CLIENT_ID="yijie-personal-desktop",YIJIE_DESKTOP_API_ORIGIN="https://localhost:19443",
             YIJIE_DESKTOP_LOCAL_CA_PEM_PATH=str(infra.STATE/"ca.pem"),
             YIJIE_DESKTOP_LOCAL_CA_SHA256=(infra.STATE/"ca.sha256").read_text().strip(),
             CARGO_TARGET_DIR=str(TARGET))
    for k,end in [("AUTHORIZATION_ENDPOINT","auth"),("TOKEN_ENDPOINT","token"),("JWKS_URI","certs"),("REVOCATION_ENDPOINT","revoke")]:
        e["YIJIE_DESKTOP_OIDC_"+k]=infra.ISSUER+"/protocol/openid-connect/"+end
    if model_runtime():
        e.update(VITE_YIJIE_CHAT_MODELS_ENABLED="true",VITE_YIJIE_KIMI_K31_PRO_CANDIDATE="true",
                 YIJIE_CHAT_MODELS_ENABLED="true",YIJIE_KIMI_K31_PRO_CANDIDATE="true")
    if resources:=expert_resources():
        e.update(VITE_YIJIE_EXPERTS_ENABLED="true",YIJIE_PERSONAL_EXPERTS_ENABLED="true",
                 YIJIE_MARKET_WORKER_MANIFEST=str(resources[1]))
    return e

def desktop_build():
    e=app_env()
    features=["--features","kimi-k31-pro-candidate"] if model_runtime() else []
    config=json.loads((ROOT/"src-tauri/tauri.personal-local.conf.json").read_text())
    if resources:=expert_resources():
        config["bundle"]={"resources":{str(resources[0]):"skill-packages-experts"}}
    subprocess.run(["pnpm","exec","tauri","build","--debug","--bundles","app","--no-sign",*features,"--config",json.dumps(config)],cwd=ROOT,env=e,check=True)
    bundle=TARGET/"debug/bundle/macos/易界账号验证.app"
    if not bundle.is_dir(): raise infra.LocalError("独立账号 App 构建输出缺失。")
    return bundle

def build_host():
    p=HOST/".local/feat178/desktop-host";p.parent.mkdir(parents=True,exist_ok=True)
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

def host_identity(user,tenant):
    installation=uuid.UUID(json.loads((infra.STATE/"installation.json").read_text())["id"])
    key=str(uuid.uuid5(installation,f"account-host/{user}/{tenant}"))
    base=infra.STATE/"host-identities";base.mkdir(mode=0o700,exist_ok=True)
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

def run_account_app(app,env):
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
                        instance=host_identity(user,tenant)
                        channel.write((instance+"\n").encode())
                    except (ValueError,OSError,infra.LocalError,subprocess.CalledProcessError):
                        with contextlib.suppress(OSError):channel.write(b"unavailable\n")
            return process.wait()

def browser_trust():
    test=subprocess.run(["security","verify-cert","-q","-p","ssl","-s","localhost","-c",str(infra.STATE/"edge/server.pem")],capture_output=True)
    if test.returncode:raise infra.LocalError("浏览器尚未信任专属本地 CA。请使用 pnpm tauri:login-local --trust 确认，仅信任 localhost。")

class SmsConfigurationCancelled(Exception):
    pass

def configure(binary, *, rotate=False):
    result=subprocess.run([binary,"configure" if rotate else "setup"],env=infra.env())
    if result.returncode==2:raise SmsConfigurationCancelled("已取消短信配置，未发送短信。")
    result.check_returncode()
    # Use a fresh, noninteractive process, just as the next start would.
    sms_status(binary).check_returncode()

def sms_status(binary):
    result = subprocess.run([binary,"status"],env=infra.env())
    if result.returncode == 3:
        raise infra.LocalError("短信工具无法静默读取登录钥匙串。解锁后可用 --authorize-sms 为当前构建授权。")
    return result

def qualification_result(directory, run):
    if (directory/"timeout.json").is_file():
        return 7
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
def service(binary,args,e):
    process=subprocess.Popen([str(binary),*args],env=e)
    try:yield process
    finally:
        if process.poll() is None:process.terminate()
        # Both owned services handle SIGTERM and finish their normal shutdown.
        process.wait()

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    args=parser.add_mutually_exclusive_group()
    for flag in ["prepare","build-only","configure","sms-status","authorize-sms","diagnose-sms","trust","status","stop","qualify"]:
        args.add_argument("--"+flag,action="store_true")
    opts=parser.parse_args()
    os.umask(0o077)
    if opts.status or opts.stop or opts.trust:
        what="status" if opts.status else "stop" if opts.stop else "trust"
        subprocess.run([sys.executable,"-B",str(ROOT.parent/"yijie-infra/scripts/personal-local.py"),what],check=True);return
    adapter=infra.BUILD/"personal-sms"
    if opts.sms_status or opts.authorize_sms or opts.diagnose_sms:
        infra.build()
        if opts.diagnose_sms:
            return subprocess.run([adapter,"diagnose"],env=infra.env()).returncode
        if opts.authorize_sms:
            result=subprocess.run([adapter,"authorize"],env=infra.env())
            if result.returncode:sys.exit(result.returncode)
        sys.exit(sms_status(adapter).returncode)
    if not (opts.prepare or opts.build_only or opts.configure):
        desktop_identity()
    infra.prepare()
    if opts.build_only:
        infra.build();build_host();desktop_build();return
    if opts.prepare:
        infra.build();infra.db();infra.idp();return
    infra.build();infra.db()
    if opts.configure:
        configure(adapter,rotate=True);return
    browser_trust()
    infra.idp()
    status=sms_status(adapter)
    if status.returncode==4:configure(adapter)
    else:status.check_returncode()
    app=sign_desktop(desktop_build(),BUILD/"signed")
    host=build_host()
    runtime={}
    if not opts.qualify:
        try:runtime=runtime_paths()
        except (OSError,infra.LocalError):print("账号 Runtime 暂不可用，仍可登录并查看个人工作空间。",file=sys.stderr)
    run_id = str(uuid.UUID(os.environ["FEAT178_QUALIFICATION_RUN_ID"])) if opts.qualify and "FEAT178_QUALIFICATION_RUN_ID" in os.environ else str(uuid.uuid4())
    receipt_dir=infra.STATE/"qualification"/run_id
    if opts.qualify:
        seconds = int(os.environ.get("FEAT178_QUALIFICATION_SECONDS", "900"))
        if not 1 <= seconds <= 3600:
            parser.error("qualification timeout must be between 1 and 3600 seconds")
        receipt_dir.mkdir(mode=0o700,parents=True)
        print("本轮联通验证标识 "+run_id,flush=True)
    with (infra.STATE/"client.lock").open("a") as lock:
        try:fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
        except BlockingIOError:raise infra.LocalError("账号验证客户端已运行。")
        with service(infra.BUILD/"personal-local",["serve"],infra.env()) as api,service(adapter,["serve"],infra.env()) as sms:
            infra.wait_url("https://localhost:19443/ready")
            if api.poll() is not None or sms.poll() is not None:raise infra.LocalError("账号 API 或短信适配器未能启动。")
            while True:
                with host.open("rb") as hf: host_digest=hashlib.file_digest(hf,"sha256").hexdigest()
                e=app_env();e.update(YIJIE_PERSONAL_HOST_BINARY=str(host),YIJIE_PERSONAL_HOST_SHA256=host_digest)
                e.update(runtime)
                if opts.qualify:
                    e.update(YIJIE_PERSONAL_QUALIFICATION="true",YIJIE_PERSONAL_RUN=run_id,
                             YIJIE_PERSONAL_QUALIFY_SECONDS=str(seconds))
                code=run_account_app(app,e)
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
            return qualification_result(receipt_dir,run_id)

if __name__=="__main__":
    try:sys.exit(main())
    except SmsConfigurationCancelled as e:
        print(e,file=sys.stderr);sys.exit(2)
    except (SigningRequired,infra.LocalError) as e:
        print(e,file=sys.stderr);sys.exit(3)
    except (subprocess.CalledProcessError,OSError) as e:
        print("FEAT-178 本地启动未完成。请检查上方的构建、签名或服务状态。",file=sys.stderr);sys.exit(1)
