use std::{convert::Infallible, net::SocketAddr, sync::Arc, time::Duration};

use anyhow::Result;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::{CONNECTION, HOST, HeaderValue, UPGRADE},
    http::uri::Authority,
    service::service_fn,
    upgrade,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::{io, net::TcpStream, time::timeout};
use tokio_rustls::TlsAcceptor;

use crate::auth::Access;
use crate::gateway::{State, open_stream};
use laoda_gateway_protocol::SETUP_TIMEOUT;

pub type Body = UnsyncBoxBody<Bytes, hyper::Error>;

pub async fn serve(
    tls: TlsAcceptor,
    socket: TcpStream,
    peer: SocketAddr,
    state: Arc<State>,
) -> Result<()> {
    socket.set_nodelay(true)?;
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
    let body = Full::new(Bytes::from(status.to_string()))
        .map_err(|never| match never {})
        .boxed_unsync();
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
    if !authority.host().eq_ignore_ascii_case(sni) || authority.as_str().contains('@') {
        return Ok(error(StatusCode::MISDIRECTED_REQUEST));
    }
    if state.is_dashboard(sni) {
        return Ok(crate::portal::dashboard(req, peer.ip(), state).await);
    }
    let Some(route) = state.route(sni) else {
        return Ok(error(StatusCode::NOT_FOUND));
    };

    let Some(mut active) = route.active else {
        return Ok(error(StatusCode::NOT_FOUND));
    };
    let wants_upgrade = is_upgrade(req.headers());
    let protected = route.kind == laoda_gateway_protocol::Kind::AuthenticatedHttp;
    let access = if protected {
        match crate::portal::guard(&mut req, sni, state, wants_upgrade) {
            Ok(access) => Some(access),
            Err(response) => return Ok(*response),
        }
    } else {
        None
    };
    let downstream = wants_upgrade.then(|| upgrade::on(&mut req));
    let headers = req.headers_mut();
    strip_hop_headers(headers, wants_upgrade);
    headers.insert(HOST, host.clone());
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
        _ = active.changed() => return Ok(error(StatusCode::NOT_FOUND)),
        stream = open_stream(&route.connection) => stream?,
    };
    let (mut sender, driver) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    let mut lifetime = active.clone();
    tokio::spawn(Access::run(access.clone(), async move {
        tokio::select! {
            _ = lifetime.changed() => {},
            _ = driver.with_upgrades() => {},
        }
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
            tokio::select! {
                _ = active.changed() => {},
                _ = async {
                    if let Ok((a, b)) = tokio::try_join!(downstream, upstream) {
                        let _ = io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
                    }
                } => {},
            }
        }));
    }
    strip_hop_headers(response.headers_mut(), switching);
    if protected {
        crate::portal::filter_response(response.headers_mut());
    }
    Ok(response.map(BodyExt::boxed_unsync))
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
