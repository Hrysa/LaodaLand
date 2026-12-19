use std::{env, net::SocketAddr};

use tokio::net::TcpListener;
mod diagnostics;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if env::args_os().nth(1).is_some() {
        return Err("中枢不接受启动参数".into());
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    diagnostics::init(laoda_paths::data_dir()?.join("logs"));
    serve()
        .await
        .inspect_err(|_| tracing::error!("中枢服务异常退出"))
}

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let store = laoda_hub::admin::ConfigStore::open(&laoda_paths::data_dir()?)?;
    let mode = env::var("LAODA_AGENT").ok().filter(|v| v != "off");
    let miot = if mode.as_deref() == Some("demo") {
        None
    } else {
        laoda_hub::xiaomi::from_env().await?
    };
    if mode.is_none() && env::var_os("LAODA_BIND").is_none() {
        let _admin = laoda_hub::admin::start(None, "off", miot, store).await?;
        shutdown().await;
        return Ok(());
    }
    let address: SocketAddr = env::var("LAODA_BIND")
        .unwrap_or_else(|_| "0.0.0.0:8787".into())
        .parse()?;
    let listener = TcpListener::bind(address).await?;
    let data = match mode
        .as_deref()
        .map(laoda_hub::runs::AgentData::open)
        .transpose()
    {
        Ok(data) => data,
        Err(error) => {
            tracing::error!(%error, "家庭任务存储不可用，已停止家庭任务入口；请在本机检查数据或恢复备份");
            drop(listener);
            let _admin = laoda_hub::admin::start(None, "off", miot, store).await?;
            shutdown().await;
            return Ok(());
        }
    };
    let advertisement = match laoda_hub::discovery::Advertisement::start(
        listener.local_addr()?,
        data.as_ref()
            .map(|data| data.discovery_id.as_str())
            .or_else(|| miot.as_ref().map(|client| client.device_id())),
        mode.is_some(),
    ) {
        Ok(advertisement) => advertisement,
        Err(error) => {
            tracing::warn!(%error, "中枢自动发现不可用，仍可通过地址连接");
            None
        }
    };
    tracing::info!(xiaomi_configured = miot.is_some(), "家庭适配器已初始化");
    let router = laoda_hub::router(laoda_hub::AppState { miot: miot.clone() }, mode.clone());
    let miot_for_admin = miot.clone();
    if let (Some(mode), Some(data)) = (mode, data) {
        let bind = listener.local_addr()?;
        let host = env::var("LAODA_PAIR_HOST").unwrap_or_else(|_| {
            if bind.ip().is_unspecified() {
                advertisement
                    .as_ref()
                    .map(|ad| ad.1.clone())
                    .unwrap_or_default()
            } else {
                bind.ip().to_string()
            }
        });
        let address = if host.is_empty() {
            String::new()
        } else if host.parse::<std::net::Ipv6Addr>().is_ok() {
            format!("https://[{host}]:{}", bind.port())
        } else {
            format!("https://{host}:{}", bind.port())
        };
        let (router, tls, service) =
            laoda_hub::runs::Service::configure(&mode, data, miot, &address, router, store.clone())
                .await?;
        let _admin =
            laoda_hub::admin::start(Some(service), &mode, miot_for_admin.clone(), store).await?;
        tracing::info!(address = %bind, %mode, "牢大中枢已启动 · HTTPS");
        let handle = axum_server::Handle::new();
        let stopper = handle.clone();
        tokio::spawn(async move {
            shutdown().await;
            stopper.graceful_shutdown(Some(std::time::Duration::from_secs(5)));
        });
        axum_server::from_tcp_rustls(listener.into_std()?, tls)?
            .handle(handle)
            .serve(router.into_make_service())
            .await?;
    } else {
        let _admin = laoda_hub::admin::start(None, "off", miot_for_admin, store).await?;
        tracing::info!(address = %listener.local_addr()?, "牢大中枢已启动 · HTTP");
        axum::serve(listener, router)
            .with_graceful_shutdown(shutdown())
            .await?;
    }
    Ok(())
}

async fn shutdown() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.expect("无法监听 Ctrl-C");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("无法监听 SIGTERM")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! { _ = ctrl_c => {}, _ = terminate => {} }
    tracing::info!("正在关闭牢大中枢");
}
