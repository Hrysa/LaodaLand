use std::{convert::Infallible, net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Result;
use futures_util::StreamExt;
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::Incoming,
    header::{CONNECTION, HOST, HeaderValue, UPGRADE},
    http::uri::Authority,
    service::service_fn,
    upgrade,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::{io, time::timeout};
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt;

use crate::auth::Access;
use crate::gateway::{SETUP_TIMEOUT, State};
use tokio::net::TcpStream;

pub use axum::body::Body;

pub async fn serve(
    tls: TlsAcceptor,
    socket: impl io::AsyncRead + io::AsyncWrite + Unpin + Send + 'static,
    peer: SocketAddr,
    state: Arc<State>,
) -> Result<()> {
    let stream = timeout(SETUP_TIMEOUT, tls.accept(socket)).await??;
    let sni = stream
        .get_ref()
        .1
        .server_name()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let service = service_fn(move |request| {
        let state = state.clone();
        let sni = sni.clone();
        async move {
            let response = proxy(request, peer, &sni, &state)
                .await
                .unwrap_or_else(|_| error(StatusCode::BAD_GATEWAY));
            Ok::<_, Infallible>(response)
        }
    });
    hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(30))
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await?;
    Ok(())
}

fn error(status: StatusCode) -> Response<Body> {
    let body = Body::from(status.to_string());
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response
}

async fn proxy(
    mut req: Request<Incoming>,
    peer: SocketAddr,
    sni: &str,
    state: &State,
) -> Result<Response<Body>> {
    if req.method() == Method::CONNECT
        || req.uri().authority().is_some()
        || req.headers().get_all(HOST).iter().count() != 1
    {
        return Ok(error(StatusCode::BAD_REQUEST));
    }
    let host = req.headers()[HOST].clone();
    let Ok(authority) = Authority::try_from(host.as_bytes()) else {
        return Ok(error(StatusCode::BAD_REQUEST));
    };
    // IP clients omit TLS SNI. Only the embedded, authenticated console accepts
    // numeric authorities without SNI; never route those to application proxies.
    let name = authority.host();
    let direct = state.hub.is_some()
        && (((sni == "localhost" || state.local_host.as_deref() == Some(sni)) && name == sni)
            || (sni.is_empty()
                && name
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| !ip.is_unspecified() && !ip.is_multicast())));
    if (!direct && !name.eq_ignore_ascii_case(sni)) || authority.as_str().contains('@') {
        return Ok(error(StatusCode::MISDIRECTED_REQUEST));
    }
    // Identity is only derived from the verified grant, never from visitor headers.
    for name in [
        "x-laoda-user",
        "x-laoda-username",
        "x-laoda-user-id",
        "x-laoda-roles",
        "x-laoda-session-id",
    ] {
        req.headers_mut().remove(name);
    }
    if let Some((host, router)) = &state.hub
        && (direct || host == sni)
    {
        let origin = state.origin(if direct { name } else { sni });
        if format!("https://{authority}") != origin {
            return Ok(error(StatusCode::MISDIRECTED_REQUEST));
        }
        if req
            .headers()
            .get(hyper::header::ORIGIN)
            .is_some_and(|v| v.as_bytes() != origin.as_bytes())
        {
            return Ok(error(StatusCode::FORBIDDEN));
        }
        let Some(router) = router.upgrade() else {
            return Ok(error(StatusCode::SERVICE_UNAVAILABLE));
        };
        if req.method() == Method::POST && crate::is_workspace_agent_path(req.uri().path()) {
            return Ok(router
                .as_ref()
                .clone()
                .oneshot(req.map(Body::new))
                .await
                .unwrap());
        }
        let access = crate::portal::hub_access(&mut req, state);
        let path = req.uri().path();
        if req.method() == Method::GET
            && path == "/"
            && let Some(a) = &access
            && let Some(flow) = req.uri().query().and_then(|q| q.strip_prefix("flow="))
        {
            return Ok(crate::portal::authorize(state, flow, &a.parent));
        }
        if path == "/api/gateway-admin/login"
            || (access.is_some() && path == "/api/gateway-admin/logout")
        {
            return Ok(crate::portal::management(
                req,
                peer.ip(),
                state,
                access.map(|a| a.parent).unwrap_or_default(),
                &origin,
            )
            .await);
        }
        let access = match access {
            Some(a) if a.user == crate::auth::ADMIN => a,
            other
                if req.method() == Method::GET
                    && (matches!(path, "/" | "/app.html") || path.starts_with("/assets/")) =>
            {
                req.extensions_mut().insert(crate::SignIn {
                    member: other.is_some(),
                });
                return Ok(router
                    .as_ref()
                    .clone()
                    .oneshot(req.map(Body::new))
                    .await
                    .unwrap());
            }
            Some(_) => return Ok(error(StatusCode::FORBIDDEN)),
            None => return Ok(error(StatusCode::UNAUTHORIZED)),
        };
        if path.starts_with("/api/gateway-admin/") {
            return Ok(
                crate::portal::management(req, peer.ip(), state, access.parent, &origin).await,
            );
        }
        req.extensions_mut().insert(crate::Identity {
            username: access.user.clone(),
        });
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo(peer));
        let mut reply = tokio::select! {
            biased;
            _=access.clone().ended()=>return Ok(error(StatusCode::UNAUTHORIZED)),
            result=router.as_ref().clone().oneshot(req.map(Body::new))=>result.unwrap(),
        };
        crate::portal::filter_response(reply.headers_mut());
        return Ok(
            reply.map(|body| Body::from_stream(body.into_data_stream().take_until(access.ended())))
        );
    }
    if state.is_dashboard(sni) {
        return Ok(crate::portal::dashboard(req, peer.ip(), state).await);
    }
    let Some(target) = state.route(sni) else {
        return Ok(error(StatusCode::NOT_FOUND));
    };
    let wants_upgrade = is_upgrade(req.headers());
    let access = match crate::portal::guard(&mut req, sni, state, wants_upgrade) {
        Ok(access) => access,
        Err(response) => return Ok(*response),
    };
    let downstream = wants_upgrade.then(|| upgrade::on(&mut req));
    let headers = req.headers_mut();
    strip_hop_headers(headers, wants_upgrade);
    headers.insert(HOST, host.clone());
    {
        headers.insert("x-laoda-username", HeaderValue::from_str(&access.user)?);
        headers.insert(
            "x-laoda-roles",
            HeaderValue::from_static(if access.user == crate::auth::ADMIN {
                "admin"
            } else {
                "user"
            }),
        );
    }
    headers.remove("forwarded");
    headers.insert("x-forwarded-host", host);
    headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    let ip = HeaderValue::from_str(&peer.ip().to_string())?;
    headers.insert("x-forwarded-for", ip.clone());
    headers.insert("x-real-ip", ip);
    if !wants_upgrade {
        headers.insert(CONNECTION, HeaderValue::from_static("close"));
    }
    let stream = tokio::select! {
        biased;
        _ = access.clone().ended() => return Ok(error(StatusCode::UNAUTHORIZED)),
        result = timeout(SETUP_TIMEOUT, TcpStream::connect(target)) => match result {
            Ok(Ok(stream)) => stream,
            Ok(Err(_)) => return Ok(error(StatusCode::BAD_GATEWAY)),
            Err(_) => return Ok(error(StatusCode::GATEWAY_TIMEOUT)),
        },
    };
    stream.set_nodelay(true)?;
    let (mut sender, driver) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(Access::run(access.clone(), async move {
        let _ = driver.with_upgrades().await;
    }));
    let mut response = match timeout(Duration::from_secs(120), sender.send_request(req)).await {
        Ok(response) => response?,
        Err(_) => return Ok(error(StatusCode::GATEWAY_TIMEOUT)),
    };
    let switching = response.status() == StatusCode::SWITCHING_PROTOCOLS;
    if switching {
        let Some(downstream) = downstream.filter(|_| is_upgrade(response.headers())) else {
            return Ok(error(StatusCode::BAD_GATEWAY));
        };
        let upstream = upgrade::on(&mut response);
        tokio::spawn(Access::run(access, async move {
            if let Ok((a, b)) = tokio::try_join!(downstream, upstream) {
                let _ = io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
            }
        }));
    }
    strip_hop_headers(response.headers_mut(), switching);
    crate::portal::filter_response(response.headers_mut());
    Ok(response.map(Body::new))
}

fn is_upgrade(headers: &HeaderMap) -> bool {
    headers.contains_key(UPGRADE)
        && headers
            .get_all(CONNECTION)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|s| s.split(','))
            .any(|s| s.trim().eq_ignore_ascii_case("upgrade"))
}

fn strip_hop_headers(headers: &mut HeaderMap, upgrade: bool) {
    let protocol = headers.remove(UPGRADE);
    let names: Vec<_> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|s| s.split(','))
        .map(|s| s.trim().to_owned())
        .collect();
    for name in names {
        headers.remove(name);
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
    ] {
        headers.remove(name);
    }
    if let Some(protocol) = protocol.filter(|_| upgrade) {
        headers.insert(CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(UPGRADE, protocol);
    }
}
