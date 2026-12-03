//! Daily development only. Keep the signed account WebView's original origin,
//! storage and IPC. Vite serves its modules over the launcher's private socket.
use std::{
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::http::{header, Method, Request, Response, StatusCode};

pub(super) fn attach(
    builder: tauri::Builder<tauri::Wry>,
    account: bool,
    config: &tauri::Config,
) -> Result<tauri::Builder<tauri::Wry>, &'static str> {
    if !account || config.identifier != "ai.yijie.feat178.desktop" {
        return Err("expected the local personal account build");
    }
    let csp = config
        .app
        .security
        .csp
        .as_ref()
        .ok_or("missing account CSP")?
        .to_string();
    let run = std::env::var("YIJIE_ACCOUNT_UI_RUN").map_err(|_| "missing local launch")?;
    let run = uuid::Uuid::parse_str(&run).map_err(|_| "invalid local launch")?;
    let uid = unsafe { libc::geteuid() };
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("missing project")?;
    let dir = PathBuf::from(".local/feat179").join(format!("ui-{run}"));
    if std::env::current_dir().map_err(|_| "missing project directory")? != project
        || fs::canonicalize(&dir).map_err(|_| "missing local UI")? != project.join(&dir)
    {
        return Err("expected the current project UI");
    }
    let info = fs::symlink_metadata(&dir).map_err(|_| "missing private directory")?;
    if !info.is_dir() || info.uid() != uid || info.mode() & 0o077 != 0 {
        return Err("expected a private launcher directory");
    }
    let socket = dir.join("vite.sock");
    let info = fs::symlink_metadata(&socket).map_err(|_| "missing UI socket")?;
    if !info.file_type().is_socket() || info.uid() != uid {
        return Err("expected the owned UI socket");
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .unix_socket(socket)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| "unable to connect to Vite")?;

    Ok(builder.register_asynchronous_uri_scheme_protocol(
        "tauri",
        move |ctx, request, responder| {
            if ctx.webview_label() != "main"
                || request.uri().scheme_str() != Some("tauri")
                || request.uri().authority().map(|a| a.as_str()) != Some("localhost")
                || !matches!(*request.method(), Method::GET | Method::HEAD)
            {
                responder.respond(error(StatusCode::FORBIDDEN));
                return;
            }
            let client = client.clone();
            let csp = csp.clone();
            tauri::async_runtime::spawn(async move {
                let response = asset(&client, request, &csp)
                    .await
                    .unwrap_or_else(|_| error(StatusCode::SERVICE_UNAVAILABLE));
                responder.respond(response);
            });
        },
    ))
}

async fn asset(
    client: &reqwest::Client,
    request: Request<Vec<u8>>,
    csp: &str,
) -> Result<Response<Vec<u8>>, reqwest::Error> {
    // Preserve Vue's type queries and Vite's HMR timestamps. Only the path and
    // Accept header cross this boundary; app cookies and IPC headers never do.
    let path = request.uri().path_and_query().map_or("/", |p| p.as_str());
    let mut get = client.request(request.method().clone(), format!("http://localhost{path}"));
    if let Some(accept) = request.headers().get(header::ACCEPT) {
        get = get.header(header::ACCEPT, accept.clone());
    }
    let res = get.send().await?;
    let mut reply = Response::builder()
        .status(res.status())
        .header(header::CONTENT_SECURITY_POLICY, csp)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "tauri://localhost")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "no-store");
    if let Some(mime) = res.headers().get(header::CONTENT_TYPE) {
        reply = reply.header(header::CONTENT_TYPE, mime);
    }
    let data = res.bytes().await?;
    Ok(reply
        .body(data.to_vec())
        .unwrap_or_else(|_| error(StatusCode::BAD_GATEWAY)))
}

fn error(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(
            "本次开发界面暂不可用，请正常退出后重新打开易界 AI。"
                .as_bytes()
                .to_vec(),
        )
        .expect("static development error response")
}
