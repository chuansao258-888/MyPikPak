use mypikpak_provider_pikpak::{ApiHost, ApiRequest, ApiResponse, ApiTransport, Sleeper};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Step {
    pub host: ApiHost,
    pub path: &'static str,
    pub segments: Vec<&'static str>,
    pub query: Vec<(&'static str, &'static str)>,
    pub status: u16,
    pub body: serde_json::Value,
}
#[derive(Clone)]
pub struct Script {
    pub steps: Arc<Mutex<VecDeque<Step>>>,
    pub calls: Arc<Mutex<Vec<ApiRequest>>>,
}
impl Script {
    pub fn new(steps: Vec<Step>) -> Self {
        Self {
            steps: Arc::new(Mutex::new(steps.into())),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn done(&self) {
        assert!(
            self.steps.lock().unwrap().is_empty(),
            "script has unconsumed steps"
        );
    }

    pub fn count(&self, host: ApiHost, path: &str) -> usize {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request.host == host && request.path == path)
            .count()
    }
}
impl ApiTransport for Script {
    fn send<'a>(
        &'a self,
        request: ApiRequest,
    ) -> mypikpak_provider_pikpak::transport::TransportFuture<'a> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(request.clone());
            let step = self
                .steps
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected request");
            assert_eq!(request.host, step.host);
            assert_eq!(request.method, "GET");
            assert_eq!(request.path, step.path);
            assert_eq!(request.segments, step.segments);
            assert_eq!(
                request.query,
                step.query
                    .iter()
                    .map(|(k, v)| ((*k).into(), (*v).into()))
                    .collect::<Vec<_>>()
            );
            Ok(ApiResponse {
                status: step.status,
                body: step.body,
            })
        })
    }
}
pub struct ZeroSleeper;
impl Sleeper for ZeroSleeper {
    fn sleep<'a>(
        &'a self,
        _: u64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }
}
pub fn account_steps() -> Vec<Step> {
    vec![
        Step {
            host: ApiHost::User,
            path: "/v1/user/me",
            segments: vec![],
            query: vec![],
            status: 200,
            body: json!({"email":"synthetic@example.test","phone":"+10000000002","providers":[{"name":"facebook"}]}),
        },
        Step {
            host: ApiHost::Drive,
            path: "/drive/v1/about",
            segments: vec![],
            query: vec![],
            status: 200,
            body: json!({"quota":{"usage":"12","limit":"100"}}),
        },
        Step {
            host: ApiHost::Drive,
            path: "/vip/v1/vip/info",
            segments: vec![],
            query: vec![],
            status: 200,
            body: json!({"data":{"vipItem":[{"type":"synthetic_vip","status":"ok","expire":"2099-01-01"}]}}),
        },
        Step {
            host: ApiHost::Drive,
            path: "/vip/v1/quantity/list",
            segments: vec![],
            query: vec![("type", "transfer"), ("limit", "200")],
            status: 200,
            body: json!({"base":{"download":{"assets":17,"total_assets":170}},"transfer":{"download":{"assets":7,"total_assets":70}}}),
        },
        Step {
            host: ApiHost::Drive,
            path: "/vip/v1/space/list",
            segments: vec![],
            query: vec![("type", "space")],
            status: 200,
            body: json!({"base":{"assets":"100"},"space":[]}),
        },
    ]
}
pub fn media_body() -> serde_json::Value {
    json!({"id":"media-1","name":"synthetic.mp4","kind":"drive#file","mime_type":"video/mp4","parent_id":"folder-1","medias":[{"media_id":"orig","is_origin":true,"is_visible":true,"need_more_quota":false,"vip_types":[],"link":{"url":"https://media.invalid/synthetic"},"video":{"duration":"12","height":1080}},{"media_id":"720","is_visible":true,"need_more_quota":true,"vip_types":[],"link":{"url":"https://media.invalid/720"},"video":{"height":720}},{"media_id":"hidden","is_visible":false,"link":{"url":"https://media.invalid/hidden"},"video":{"height":480}},{"media_id":"bad","is_visible":true,"link":{"url":"http://bad.invalid"},"video":{"height":144}}]})
}
pub fn media_step(query: Vec<(&'static str, &'static str)>) -> Step {
    media_step_for("media-1", query)
}

pub fn media_step_for(id: &'static str, query: Vec<(&'static str, &'static str)>) -> Step {
    let mut body = media_body();
    body["id"] = json!(id);
    Step {
        host: ApiHost::Drive,
        path: "/drive/v1/files",
        segments: vec![id],
        query,
        status: 200,
        body,
    }
}

pub fn media_step_body(
    id: &'static str,
    query: Vec<(&'static str, &'static str)>,
    body: serde_json::Value,
) -> Step {
    Step {
        host: ApiHost::Drive,
        path: "/drive/v1/files",
        segments: vec![id],
        query,
        status: 200,
        body,
    }
}
pub fn repeat_failed(mut steps: Vec<Step>, index: usize) -> Vec<Step> {
    let step = steps[index].clone();
    steps.insert(index, step.clone());
    steps.insert(index, step);
    steps
}
