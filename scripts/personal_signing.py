"""Sign newly built account desktop bundles with a matching Apple development profile."""
from datetime import datetime, timezone
from fnmatch import fnmatchcase
import hashlib
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import tempfile
from daily_product import APP_BUNDLE_NAME

DESKTOP = "ai.yijie.feat178.desktop"

class SigningRequired(Exception):
    pass

def desktop_identity():
    text = subprocess.run(["security", "find-identity", "-v", "-p", "codesigning"],
                          check=True, capture_output=True, text=True).stdout
    hashes = {h.upper() for h in re.findall(r'([0-9A-Fa-f]{40}) "(?:Apple Development|Mac Developer):[^"]+"',text)}
    explicit = os.environ.get("FEAT178_DESKTOP_PROFILE")
    if explicit:
        profiles = [Path(explicit).expanduser()]
    else:
        dirs = ["Library/MobileDevice/Provisioning Profiles","Library/Developer/Xcode/UserData/Provisioning Profiles"]
        profiles = sorted(p for d in dirs for p in (Path.home()/d).glob("*.provisionprofile"))
    for file in profiles:
        result = subprocess.run(["security","cms","-D","-i",str(file)],capture_output=True)
        if result.returncode: continue
        profile = plistlib.loads(result.stdout)
        teams = profile.get("TeamIdentifier",[])
        prefixes = profile.get("ApplicationIdentifierPrefix",[])
        expiry = profile.get("ExpirationDate")
        if len(teams)!=1 or len(prefixes)!=1 or expiry is None or expiry.replace(tzinfo=timezone.utc)<=datetime.now(timezone.utc): continue
        group = prefixes[0]+"."+DESKTOP
        rights=profile.get("Entitlements",{})
        allowed_id=rights.get("com.apple.application-identifier",rights.get("application-identifier",""))
        if not fnmatchcase(group,allowed_id) or not any(fnmatchcase(group,p) for p in rights.get("keychain-access-groups",[])):continue
        matches=sorted(hashes & {hashlib.sha1(der).hexdigest().upper() for der in profile.get("DeveloperCertificates",[])})
        if matches: return matches[0],file,{"com.apple.application-identifier":group,"com.apple.developer.team-identifier":teams[0],"keychain-access-groups":[group]}
    raise SigningRequired("账号客户端需要有效 Apple Development 身份和覆盖 "+DESKTOP+" 的开发描述文件。短信配置可独立使用 --configure。")

def sign_new_host(candidate):
    cert, _, _ = desktop_identity()
    identifier = "ai.yijie.local.desktop-host"
    subprocess.run(["codesign", "--force", "--sign", cert, "--identifier", identifier,
                    "--timestamp=none", str(candidate)], check=True, capture_output=True)
    requirement = f'=identifier "{identifier}" and anchor apple generic and certificate leaf = H"{cert}"'
    return requirement, verified_host_hash(candidate, requirement)


def verified_host_hash(host, requirement):
    subprocess.run(["codesign", "--verify", "--strict", "-R", requirement, str(host)],
                   check=True, capture_output=True)
    info = subprocess.run(["codesign", "--display", "--verbose=4", str(host)],
                          check=True, capture_output=True, text=True).stderr
    digest = re.search(r"^CandidateCDHashFull sha256=([a-f0-9]{64})$", info, re.M)
    if not digest:
        raise SigningRequired("无法核对媒体 Host 的完整代码签名摘要。")
    return digest[1]


def sign_desktop(source,outbase):
    cert,profile,rights=desktop_identity()
    info=plistlib.loads((source/"Contents/Info.plist").read_bytes())
    if source.name != APP_BUNDLE_NAME or info.get("CFBundleIdentifier")!=DESKTOP:raise SigningRequired("本地客户端 bundle 名称或标识不符。")
    executable=info["CFBundleExecutable"]
    binary=source/"Contents/MacOS"/executable
    digest=hashlib.sha256()
    with binary.open("rb") as f:
        for block in iter(lambda:f.read(1024*1024),b""):digest.update(block)
    digest.update(profile.read_bytes());digest.update(cert.encode())
    for asset in sorted((source/"Contents").rglob("*")):
        if asset.is_file() and asset!=binary and "_CodeSignature" not in asset.parts:
            digest.update(asset.relative_to(source).as_posix().encode())
            with asset.open("rb") as data:
                digest.update(hashlib.file_digest(data,"sha256").digest())
    dest=outbase/digest.hexdigest()/APP_BUNDLE_NAME
    if not dest.exists():
        dest.parent.mkdir(parents=True,exist_ok=True)
        with tempfile.TemporaryDirectory(dir=dest.parent,prefix="sign-") as tmp:
            temp=Path(tmp); candidate=temp/APP_BUNDLE_NAME
            shutil.copytree(source,candidate,symlinks=True)
            shutil.copy2(profile,candidate/"Contents/embedded.provisionprofile")
            ent=temp/"entitlements.plist";ent.write_bytes(plistlib.dumps(rights))
            # Only this freshly created candidate is signed; installed applications
            # and previously signed feature candidates are never signing targets.
            subprocess.run(["codesign","--force","--sign",cert,"--entitlements",str(ent),"--timestamp=none",str(candidate)],check=True)
            subprocess.run(["codesign","--verify","--strict",str(candidate)],check=True)
            candidate.rename(dest)
    requirement='identifier "'+DESKTOP+'" and anchor apple generic and certificate leaf[subject.OU] = "'+rights["com.apple.developer.team-identifier"]+'"'
    # codesign treats -R as a file path unless its value begins with "=".
    subprocess.run(["codesign","--verify","--strict","-R","="+requirement,str(dest)],check=True)
    if (dest/"Contents/embedded.provisionprofile").read_bytes()!=profile.read_bytes():
        raise SigningRequired("此候选应用的开发描述文件与已选择的签名配置不匹配。")
    return dest/"Contents/MacOS"/executable
