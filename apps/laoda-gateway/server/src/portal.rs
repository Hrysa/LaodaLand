use http_body_util::{BodyExt, Limited};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode as Status,
    body::{Bytes, Incoming},
    header::{CONTENT_TYPE, COOKIE, HeaderValue, LOCATION, ORIGIN, SET_COOKIE},
};

use serde::Deserialize;
use serde_json::{Value, json};
use std::{net::IpAddr, time::Duration};

use crate::{
    auth::{self, ADMIN, MAX_AGE},
    gateway::State,
    http::Body,
};

const SID: &str = "__Host-laoda-session";
const GRANT: &str = "__Host-laoda-access";
const NONCE: &str = "__Host-laoda-state";
const CALLBACK: &str = "/.laoda-gateway/accept";

type Reply = Response<Body>;

fn reply(status: Status, mime: &str, body: impl Into<Bytes>) -> Reply {
    Response::builder().status(status)
        .header(CONTENT_TYPE,mime)
        .header("cache-control","no-store")
        .header("referrer-policy","no-referrer")
        .header("x-content-type-options","nosniff")
        .header("content-security-policy","default-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'; object-src 'none'")
        .body(Body::from(body.into())).unwrap()
}

fn json_reply(status: Status, value: Value) -> Reply {
    reply(status, "application/json", value.to_string())
}
fn problem(status: Status, reason: &str) -> Reply {
    json_reply(
        if reason == auth::BUSY {
            Status::TOO_MANY_REQUESTS
        } else {
            status
        },
        json!({"error":reason}),
    )
}
fn ok() -> Reply {
    json_reply(Status::OK, json!({"ok":true}))
}
fn redirect(to: String) -> Reply {
    let mut response = reply(Status::SEE_OTHER, "text/plain", "");
    let Ok(location) = HeaderValue::from_str(&to) else {
        return problem(Status::BAD_REQUEST, "无效的返回地址");
    };
    response.headers_mut().insert(LOCATION, location);
    response
}

fn set_cookie(response: &mut Reply, name: &str, value: &str, age: u64) {
    let value = format!("{name}={value}; Path=/; Max-Age={age}; Secure; HttpOnly; SameSite=Lax");
    response
        .headers_mut()
        .append(SET_COOKIE, HeaderValue::from_str(&value).unwrap());
}
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .find_map(|(n, v)| (n == name).then_some(v))
        .unwrap_or("")
}
fn reserved(pair: &str) -> bool {
    pair.trim()
        .to_ascii_lowercase()
        .starts_with("__host-laoda-")
}
fn strip_cookies(headers: &mut HeaderMap) {
    let values: Vec<_> = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(str::trim)
        .filter(|p| !p.is_empty() && !reserved(p))
        .collect();
    let retained = values.join("; ");
    headers.remove(COOKIE);
    if !retained.is_empty()
        && let Ok(value) = HeaderValue::from_str(&retained)
    {
        headers.insert(COOKIE, value);
    }
}
pub fn filter_response(headers: &mut HeaderMap) {
    let retained: Vec<_> = headers
        .get_all(SET_COOKIE)
        .iter()
        .filter(|v| v.to_str().is_ok_and(|s| !reserved(s)))
        .cloned()
        .collect();
    headers.remove(SET_COOKIE);
    for v in retained {
        headers.append(SET_COOKIE, v);
    }
}

pub fn guard(
    req: &mut Request<Incoming>,
    host: &str,
    state: &State,
    upgrade: bool,
) -> Result<auth::Access, Box<Reply>> {
    let Some(auth) = &state.auth else {
        return Err(Box::new(problem(
            Status::SERVICE_UNAVAILABLE,
            "登录服务未配置",
        )));
    };
    let origin = state.origin(host);
    if req.uri().path() == CALLBACK {
        let code = req
            .uri()
            .query()
            .and_then(|q| q.strip_prefix("code="))
            .unwrap_or("");
        let nonce = cookie(req.headers(), NONCE);
        if req.method() != Method::GET {
            return Err(Box::new(problem(Status::METHOD_NOT_ALLOWED, "无效请求")));
        }
        let Some((grant, path)) = auth.accept(host, code, nonce) else {
            return Err(Box::new(problem(
                Status::UNAUTHORIZED,
                "授权已失效，请重新打开应用网址",
            )));
        };
        let mut response = redirect(format!("{origin}{path}"));
        set_cookie(&mut response, GRANT, &grant, MAX_AGE);
        set_cookie(&mut response, NONCE, "", 0);
        return Err(Box::new(response));
    }
    let Some(access) = auth.access(host, cookie(req.headers(), GRANT)) else {
        let html = req
            .headers()
            .get("accept")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.contains("text/html"));
        if upgrade || req.method() != Method::GET || !html {
            return Err(Box::new(problem(
                Status::UNAUTHORIZED,
                "请先在浏览器中登录 Gateway",
            )));
        }
        let path = req.uri().path_and_query().map_or("/", |p| p.as_str());
        if !path.starts_with('/') {
            return Err(Box::new(problem(Status::BAD_REQUEST, "无效地址")));
        }
        return Err(Box::new(match auth.start(host, path) {
            Ok((flow, nonce)) => {
                let mut response = redirect(format!("{}/?flow={flow}", state.dashboard));
                set_cookie(&mut response, NONCE, &nonce, 600);
                response
            }
            Err(e) => problem(Status::BAD_REQUEST, e),
        }));
    };
    if req
        .headers()
        .get(ORIGIN)
        .is_some_and(|v| v.as_bytes() != origin.as_bytes())
    {
        return Err(Box::new(problem(Status::FORBIDDEN, "拒绝跨域访问")));
    }
    strip_cookies(req.headers_mut());
    Ok(access)
}

#[derive(Deserialize)]
struct Login {
    name: String,
    password: String,
}
pub async fn dashboard(req: Request<Incoming>, peer: IpAddr, state: &State) -> Reply {
    let sid = cookie(req.headers(), SID).to_owned();
    if let Some(auth) = &state.auth {
        auth.restore(&sid);
    }
    handle(req, peer, state, sid, &state.dashboard).await
}

pub fn hub_access(req: &mut Request<Incoming>, state: &State) -> Option<auth::Access> {
    let access = state
        .auth
        .as_ref()?
        .primary_access(cookie(req.headers(), SID));
    strip_cookies(req.headers_mut());
    access
}

pub fn authorize(state: &State, flow: &str, sid: &str) -> Reply {
    match state
        .auth
        .as_ref()
        .and_then(|auth| auth.authorize(flow, sid))
    {
        Some((host, code)) => redirect(format!("{}{CALLBACK}?code={code}", state.origin(&host))),
        None => redirect("/?expired".into()),
    }
}

pub async fn management(
    mut req: Request<Incoming>,
    peer: IpAddr,
    state: &State,
    sid: String,
    origin: &str,
) -> Reply {
    let path = match req.uri().path().strip_prefix("/api/gateway-admin/") {
        Some("login") => "/api/login",
        Some("state") => "/api/state",
        Some("accounts") => "/api/accounts",
        Some("logout") => "/api/logout",
        _ => return problem(Status::NOT_FOUND, "地址不存在"),
    };
    if req.method() == Method::POST
        && req
            .headers()
            .get("x-laoda-console")
            .is_none_or(|v| v != "1")
    {
        return problem(Status::FORBIDDEN, "请求无效");
    }
    *req.uri_mut() = hyper::Uri::from_static(path);
    let mut reply = handle(req, peer, state, sid, origin).await;
    if path == "/api/logout" && reply.status().is_success() {
        set_cookie(&mut reply, GRANT, "", 0);
    }
    reply
}
async fn handle(
    req: Request<Incoming>,
    peer: IpAddr,
    state: &State,
    sid: String,
    origin: &str,
) -> Reply {
    let Some(auth) = &state.auth else {
        return problem(Status::NOT_FOUND, "管理面板未启用");
    };
    let path = req.uri().path().to_owned();
    let user = auth.user(&sid);
    if req.method() == Method::GET {
        return match path.as_str() {
            "/" => {
                if user.is_some()
                    && let Some(flow) = req.uri().query().and_then(|q| q.strip_prefix("flow="))
                {
                    return authorize(state, flow, &sid);
                }
                reply(
                    Status::OK,
                    "text/html; charset=utf-8",
                    include_str!("../ui/index.html"),
                )
            }
            "/favicon.ico" | "/brand.png" => reply(
                Status::OK,
                "image/png",
                include_bytes!("../ui/brand.png").as_slice(),
            ),
            "/universal.css" => reply(
                Status::OK,
                "text/css; charset=utf-8",
                include_str!("../../../../docs/design/universal-language-v2-ios/universal.css"),
            ),
            "/app.js" => reply(
                Status::OK,
                "text/javascript; charset=utf-8",
                include_str!("../ui/app.js"),
            ),
            "/style.css" => reply(
                Status::OK,
                "text/css; charset=utf-8",
                include_str!("../ui/style.css"),
            ),
            "/api/state" => {
                if user.as_deref() != Some(ADMIN) {
                    return json_reply(Status::OK, json!({"user":user,"admin":false}));
                }
                let Ok(accounts) = auth.accounts() else {
                    return problem(Status::INTERNAL_SERVER_ERROR, "账号读取失败");
                };
                json_reply(
                    Status::OK,
                    json!({"user":user,"admin":true,"accounts":accounts}),
                )
            }
            _ => problem(Status::NOT_FOUND, "地址不存在"),
        };
    }
    if req.method() != Method::POST {
        return problem(Status::METHOD_NOT_ALLOWED, "无效请求");
    }
    if !req
        .headers()
        .get(ORIGIN)
        .is_some_and(|v| v.as_bytes() == origin.as_bytes())
        || req
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            != Some("application/json")
    {
        return problem(Status::FORBIDDEN, "只允许管理站点发起请求");
    }
    let Ok(Ok(body)) = tokio::time::timeout(
        Duration::from_secs(10),
        Limited::new(req.into_body(), 8192).collect(),
    )
    .await
    else {
        return problem(Status::BAD_REQUEST, "请求过大或超时");
    };
    let user = auth.user(&sid);
    let body = body.to_bytes();
    let invalid = || problem(Status::BAD_REQUEST, "无效请求");
    match path.as_str() {
        "/api/login" => {
            let Ok(Login { name, password }) = serde_json::from_slice(&body) else {
                return invalid();
            };
            match auth.login(peer, name, password).await {
                Ok(new_id) => {
                    if auth.logout(&sid).is_err() {
                        return problem(Status::INTERNAL_SERVER_ERROR, "注销失败");
                    }
                    let mut response = ok();
                    set_cookie(&mut response, SID, &new_id, MAX_AGE);
                    response
                }
                Err(e) => problem(Status::UNAUTHORIZED, e),
            }
        }
        "/api/logout" => {
            if auth.logout(&sid).is_err() {
                return problem(Status::INTERNAL_SERVER_ERROR, "注销失败");
            }
            let mut response = ok();
            set_cookie(&mut response, SID, "", 0);
            response
        }
        _ if user.is_none() => problem(Status::UNAUTHORIZED, "请重新登录"),
        "/api/accounts" => {
            let Ok(action) = serde_json::from_slice(&body) else {
                return invalid();
            };
            if user.as_deref() != Some(ADMIN) && !matches!(action, auth::Action::Change { .. }) {
                return problem(Status::FORBIDDEN, "需要管理员权限");
            }
            match auth.update(&sid, peer, action).await {
                Ok(()) => ok(),
                Err(e) => problem(Status::BAD_REQUEST, e),
            }
        }
        _ => problem(Status::NOT_FOUND, "地址不存在"),
    }
}
