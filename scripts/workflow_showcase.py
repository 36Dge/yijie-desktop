"""Stage the reviewed static editor independently of the Coze source tree."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def verified_manifest(directory, pin):
    raw = (directory / "manifest.json").read_bytes()
    files = json.loads(raw)["files"]
    inventory = json.dumps(files, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
    if hashlib.sha256(inventory).hexdigest() != pin:
        raise ValueError("工作流静态资源与登记版本不符")
    return raw, files


def editor_environment(root=ROOT, source=None):
    pin = json.loads((root / "contracts/workflow-showcase-editor.json").read_text())["files_sha256"]
    installed = root / ".local/workflow-showcase-editor" / pin
    if not installed.is_dir():
        source = source or root.parent / "yijie-coze/bin/workflow-showcase-editor/dist"
        raw, files = verified_manifest(source, pin)
        installed.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=installed.parent) as tmp:
            stage = Path(tmp) / "editor"
            stage.mkdir()
            for asset in files:
                relative = asset["path"]  # The complete inventory is pinned above.
                target = stage / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source / relative, target)
                if hashlib.sha256(target.read_bytes()).hexdigest() != asset["sha256"]:
                    raise ValueError(f"工作流静态资源校验失败：{relative}")
            (stage / "manifest.json").write_bytes(raw)
            try:
                stage.rename(installed)
            except OSError:
                if not installed.is_dir():
                    raise
    raw, _ = verified_manifest(installed, pin)
    return {"YIJIE_PERSONAL_WORKFLOW_EDITOR_DIR": os.fspath(installed),
            "YIJIE_PERSONAL_WORKFLOW_EDITOR_SHA256": hashlib.sha256(raw).hexdigest()}


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("用法：python3 -B scripts/workflow_showcase.py <静态画布制品目录>")
    print(editor_environment(source=Path(sys.argv[1]))["YIJIE_PERSONAL_WORKFLOW_EDITOR_DIR"])
