"""Start the real account Host and read both product catalogs with isolated test credentials."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import uuid


ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT/"scripts"))
spec=importlib.util.spec_from_file_location("account_launcher",ROOT/"scripts/login-local.py")
launcher=importlib.util.module_from_spec(spec)
spec.loader.exec_module(launcher)

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-plan",type=uuid.UUID)
    args=parser.parse_args()
    os.umask(0o077)
    build=launcher.CANDIDATE
    resources=build/"cargo/debug/bundle/macos"/launcher.APP_BUNDLE_NAME/"Contents/Resources"
    with tempfile.TemporaryDirectory(prefix="product-probe-",dir=build) as temp:
        root=Path(temp).resolve()
        owner,tenant,instance=(str(uuid.uuid4()) for _ in range(3))
        account=root/"accounts"/owner/tenant
        (account/"chat").mkdir(parents=True,mode=0o700)
        envhome=root/"environment"
        leaf=envhome/"host-identities"/instance
        leaf.mkdir(parents=True,mode=0o700)
        def cert(args):
            subprocess.run(["openssl",*args],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
        cert(["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=FEAT179 isolated product probe",
              "-keyout",envhome/"ca.key","-out",envhome/"ca.pem","-addext","basicConstraints=critical,CA:TRUE"])
        (envhome/"ca.sha256").write_text(hashlib.sha256((envhome/"ca.pem").read_bytes()).hexdigest())
        cert(["req","-new","-newkey","rsa:2048","-nodes","-subj","/CN=FEAT179 isolated Host","-keyout",leaf/"host.key","-out",leaf/"host.csr"])
        (leaf/"usage").write_text("extendedKeyUsage=clientAuth\nsubjectAltName=URI:spiffe://yijie.local/feat-178/host/"+instance+"\n")
        cert(["x509","-req","-in",leaf/"host.csr","-CA",envhome/"ca.pem","-CAkey",envhome/"ca.key","-set_serial","1","-days","1","-extfile",leaf/"usage","-out",leaf/"host.pem"])
        host=launcher.build_host(build)
        with host.open("rb") as f: digest=hashlib.file_digest(f,"sha256").hexdigest()
        e=launcher.app_env(build)
        e.update(launcher.runtime_paths())
        e.update(YIJIE_PROBE_ROOT=str(root),YIJIE_PROBE_OWNER=owner,YIJIE_PROBE_TENANT=tenant,YIJIE_PROBE_INSTANCE=instance,
                 YIJIE_ACCOUNT_PRODUCT_PROBE="read-only",YIJIE_PROBE_RESOURCES=str(resources),YIJIE_PERSONAL_HOME=str(envhome),
                 YIJIE_PERSONAL_HOST_BINARY=str(host),YIJIE_PERSONAL_HOST_SHA256=digest)
        if args.source_plan:
            e.update(YIJIE_PROBE_PLAN=str(args.source_plan),YIJIE_PROBE_PLAN_HOME=str(launcher.infra.STATE/"migrations"))
        cmd=["cargo","test","--locked","--manifest-path","src-tauri/Cargo.toml","--features","kimi-k31-pro-candidate","--lib",
             "chat::sidecar::personal_product_probe::read_account_products","--","--exact","--ignored","--nocapture"]
        return subprocess.run(cmd,cwd=ROOT,env=e).returncode

if __name__=="__main__":sys.exit(main())
