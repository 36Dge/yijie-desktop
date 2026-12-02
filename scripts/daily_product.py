"""Installation-owned platform configuration for the two daily desktop identities."""
import hashlib


def media_environment(desktop_root):
    # Existing installations provisioned this Keychain account before phone login.
    # The selector is public metadata. Resolving it never opens a retired Host home.
    provisioned_scope = desktop_root / ".local/demo-fast/host-home"
    account = hashlib.sha256(str(provisioned_scope).encode("utf-8")).hexdigest()
    return {
        "YIJIE_ARK_KEYCHAIN_ACCOUNT": account,
        "YIJIE_ARTIFACT_MEDIA_ENABLED": "true",
    }
