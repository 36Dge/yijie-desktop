"""Shared product metadata and installation-owned media configuration."""
import hashlib
import json
from pathlib import Path


_CONFIG = Path(__file__).resolve().parents[1] / "src-tauri/tauri.conf.json"
PRODUCT_NAME = json.loads(_CONFIG.read_text(encoding="utf-8"))["productName"]
APP_BUNDLE_NAME = f"{PRODUCT_NAME}.app"


def media_environment(desktop_root):
    # Existing installations provisioned this Keychain account before phone login.
    # The selector is public metadata. Resolving it never opens a retired Host home.
    provisioned_scope = desktop_root / ".local/demo-fast/host-home"
    account = hashlib.sha256(str(provisioned_scope).encode("utf-8")).hexdigest()
    return {
        "YIJIE_ARK_KEYCHAIN_ACCOUNT": account,
        "YIJIE_ARTIFACT_MEDIA_ENABLED": "true",
    }
