use super::*;

pub fn request(window: &Window, cmd: &str, body: Value) -> oneshot::Receiver<Result<Value, Value>> {
    let (respond, response) = oneshot::channel();
    window.as_ref().clone().on_message(
        InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "http://tauri.localhost".parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
        Box::new(move |_, _, reply, _, _| {
            let reply = match reply {
                InvokeResponse::Ok(body) => Ok(body.deserialize().unwrap()),
                InvokeResponse::Err(error) => Err(error.0),
            };
            let _ = respond.send(reply);
        }),
    );
    response
}

pub async fn invoke(window: &Window, cmd: &str, body: Value) -> Result<Value, Value> {
    request(window, cmd, body).await.unwrap()
}

pub fn assemble(
    auth: Arc<FakeAuth>,
    store: Arc<FakeCredentialStore>,
    enabled: bool,
) -> (tauri::App<MockRuntime>, Frames) {
    let (send, frames) = mpsc::unbounded_channel();
    let app = mock_builder()
        .manage(AppState::with_session("ipc-test".into(), Some(auth), store, enabled).unwrap())
        .invoke_handler(export::builder().invoke_handler())
        .channel_interceptor(move |window, callback, index, body| {
            let body = body.clone().deserialize().unwrap();
            let _ = send.send((window.label().into(), callback.0, index, body));
            true
        })
        .build(tauri::generate_context!())
        .unwrap();
    (
        app,
        Frames {
            receiver: frames,
            buffered: VecDeque::new(),
        },
    )
}

pub fn window(app: &tauri::App<MockRuntime>, label: &str) -> Window {
    WebviewWindowBuilder::new(app, label, Default::default())
        .build()
        .unwrap()
}

pub fn scenario(test: impl Future<Output = ()>) {
    tauri::async_runtime::block_on(async {
        tokio::time::timeout(Duration::from_secs(15), test)
            .await
            .expect("IPC scenario timed out");
    });
}

pub fn acl_denied(command: &str, error: Value) {
    let message = error.as_str().unwrap();
    assert!(
        message.starts_with(&format!("{command} not allowed"))
            || message == format!("Command {command} not allowed by ACL"),
        "{message}"
    );
}
