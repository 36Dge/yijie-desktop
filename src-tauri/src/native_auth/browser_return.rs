use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};

pub(crate) const APP_URL: &str = "yijie-account://login/return";
const STYLE: &str = include_str!("login_success.css");
const CLEAR_QUERY: &str = "history.replaceState(null, '', location.pathname);";

pub(super) fn success_document() -> (String, String) {
    let html = include_str!("login_success.html")
        .replace("{{style}}", STYLE)
        .replace("{{clear_query}}", CLEAR_QUERY)
        .replace(
            "{{brand}}",
            include_str!("../../../src/assets/brand/yijie-mark.svg"),
        )
        .replace("{{app_url}}", APP_URL);
    let csp = format!(
        "default-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'; style-src 'sha256-{}'; script-src 'sha256-{}'",
        STANDARD.encode(Sha256::digest(STYLE.as_bytes())),
        STANDARD.encode(Sha256::digest(CLEAR_QUERY.as_bytes()))
    );
    (html, csp)
}

#[cfg(target_os = "macos")]
pub(crate) fn register_account_bundle() {
    use objc2::rc::Retained;
    use objc2_foundation::NSBundle;
    use std::ffi::c_void;

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn LSRegisterURL(url: *const c_void, update: u8) -> i32;
    }

    // The launcher starts the signed executable directly, from a versioned bundle path.
    let url = NSBundle::mainBundle().bundleURL();
    // SAFETY: NSURL is toll-free bridged to CFURL and retained for the call.
    let status = unsafe { LSRegisterURL(Retained::as_ptr(&url).cast(), 1) };
    if status != 0 {
        eprintln!("易界 AI 登录返回链接注册失败（{status}）");
    }
}
