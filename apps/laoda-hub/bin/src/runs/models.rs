use super::*;

#[derive(Default)]
pub(super) struct Models {
    pub available: Vec<String>,
}
impl Models {
    pub async fn new(_mode: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let available = if let Some(path) = env::var_os("LAODA_MODEL_CATALOG") {
            let catalog: Value = serde_json::from_slice(&tokio::fs::read(path).await?)?;
            laoda_hub_proxy::models(&catalog)
                .iter()
                .filter_map(|m| m["id"].as_str().map(str::to_owned))
                .collect()
        } else {
            Vec::new()
        };
        Ok(Self { available })
    }
    pub async fn list(&self, fallback: &str) -> Result<Vec<String>, ApiFailure> {
        let mut available = self.available.clone();
        if !fallback.is_empty() && !available.iter().any(|m| m == fallback) {
            available.insert(0, fallback.to_owned());
        }
        if available.is_empty() {
            return Err(fail(
                StatusCode::SERVICE_UNAVAILABLE,
                "请配置家庭模块的推理模型",
            ));
        }
        Ok(available)
    }
}

impl Service {
    pub(super) async fn choose_model(&self, requested: Option<&str>) -> Result<String, ApiFailure> {
        let saved = self
            .preferences
            .home_model(&self.mode)
            .map_err(|_| storage_error(Error::Storage))?;
        if requested.is_none() && saved.is_none() && !self.model.is_empty() {
            return Ok(self.model.clone());
        }
        let list = self.models.list(&self.model).await?;
        let preferred =
            requested.or_else(|| saved.as_deref().filter(|v| list.iter().any(|m| m == v)));
        match preferred {
            Some(id) if list.iter().any(|m| m == id) => Ok(id.to_owned()),
            Some(_) => Err(fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                "模型不可用，请重新选择",
            )),
            None if !self.model.is_empty() => Ok(self.model.clone()),
            None => Ok(list[0].clone()),
        }
    }
}

pub(super) async fn catalog(State(s): State<Arc<Service>>) -> Result<Json<Value>, ApiFailure> {
    let list = s.models.list(&s.model).await?;
    let selected = s
        .preferences
        .home_model(&s.mode)
        .map_err(|_| storage_error(Error::Storage))?
        .filter(|m| list.contains(m))
        .unwrap_or_else(|| {
            if s.model.is_empty() {
                list[0].clone()
            } else {
                s.model.clone()
            }
        });
    Ok(Json(json!({"models":list, "selected":selected})))
}

#[derive(Deserialize)]
pub(super) struct Selection {
    model: String,
}

pub(super) async fn select(
    State(s): State<Arc<Service>>,
    Json(input): Json<Selection>,
) -> Result<Json<Value>, ApiFailure> {
    let id = s.choose_model(Some(&input.model)).await?;
    let (preferences, mode, selected) = (s.preferences.clone(), s.mode.clone(), id.clone());
    tokio::task::spawn_blocking(move || preferences.set_home_model(&mode, selected))
        .await
        .map_err(|_| storage_error(Error::Storage))?
        .map_err(|_| storage_error(Error::Storage))?;
    Ok(Json(json!({"selected":id})))
}
