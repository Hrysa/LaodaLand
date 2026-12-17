//! Local management endpoints; UI and access control belong to the Hub binary.
use super::*;

impl Service {
    pub fn console_router(self: Arc<Self>) -> Router {
        run_routes()
            .route("/v1/agent/models", get(models::catalog))
            .route("/models/selection", post(models::select))
            .route("/homes", get(homes))
            .layer(Extension(Owner("console".into())))
            .with_state(self)
    }
}

async fn homes(State(s): State<Arc<Service>>) -> Result<Json<Value>, ApiFailure> {
    let mut homes = Vec::new();
    match &s.devices {
        Devices::Demo(_) => homes.push(json!({"id":"demo","name":"模拟家庭"})),
        Devices::Miot(miot) if miot.status().await.authenticated => {
            let inventory = miot.ensure_inventory().await.map_err(|_| {
                fail(
                    StatusCode::BAD_GATEWAY,
                    "家庭目录不可用，请先登录并同步米家",
                )
            })?;
            homes.extend(
                inventory
                    .homes
                    .into_iter()
                    .map(|h| json!({"id":h.id,"name":h.name})),
            );
        }
        _ => (),
    }
    Ok(Json(json!({"homes":homes})))
}
