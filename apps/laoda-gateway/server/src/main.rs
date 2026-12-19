#[tokio::main]
async fn main() -> anyhow::Result<()> {
    laoda_gateway_server::cli().await
}
