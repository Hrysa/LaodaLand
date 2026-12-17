use crate::OpenAI;
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::Value;
use std::{fs, path::Path};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Provider {
    base_url: String,
    api: String,
    api_key: String,
    models: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    #[serde(default)]
    reasoning: bool,
    #[serde(default, rename = "thinkingLevelMap")]
    levels: std::collections::HashMap<String, Option<String>>,
    #[serde(rename = "contextWindow")]
    context_window: Option<u64>,
    input: Option<Vec<String>>,
}

impl OpenAI {
    /// Select a single provider from a models.json file without merging environment credentials.
    pub fn from_config(path: &Path, provider: Option<&str>, model: Option<&str>) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("无法读取 {}", path.display()))?;
        let config: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .with_context(|| format!("{} 不是有效的 JSON", path.display()))?;
        Self::from_value(&config, provider, model)
    }

    pub fn from_value(config: &Value, provider: Option<&str>, model: Option<&str>) -> Result<Self> {
        let providers = config["providers"]
            .as_object()
            .context("缺少 providers 对象")?;
        let name = match provider {
            Some(name) => name,
            None if providers.is_empty() => bail!("providers 为空"),
            None if providers.len() == 1 => providers.keys().next().unwrap(),
            None => bail!(
                "请用 --provider 指定提供商，可选项有 {}",
                providers.keys().cloned().collect::<Vec<_>>().join(", ")
            ),
        };
        // Other providers in a shared file can use unrelated schemas.
        let entry = providers
            .get(name)
            .with_context(|| format!("找不到 provider {name}"))?;
        let provider = Provider::deserialize(entry)
            .map_err(|_| anyhow::anyhow!("请检查 {name} 的 baseUrl、api、apiKey 和 models 格式"))?;
        ensure!(
            provider.api == "openai-responses",
            "{name} 仅支持 openai-responses 协议"
        );
        let base = reqwest::Url::parse(&provider.base_url).context("无效的 baseUrl")?;
        ensure!(
            matches!(base.scheme(), "http" | "https")
                && base.host().is_some()
                && base.query().is_none()
                && base.fragment().is_none(),
            "baseUrl 应为 HTTP(S) 接口根地址"
        );
        let selected = match model {
            Some(id) => provider
                .models
                .iter()
                .find(|m| m.id == id)
                .with_context(|| format!("{name} 未配置模型 {id}"))?,
            None => provider.models.first().context("models 为空")?,
        };
        if let Some(input) = &selected.input {
            ensure!(
                input.iter().any(|kind| kind == "text"),
                "{} 不支持文本输入",
                selected.id
            );
        }
        let mut client = Self::new(&provider.base_url, provider.api_key, selected.id.clone())?;
        client.provider = name.to_owned();
        client.reasoning = selected.reasoning;
        client.models.clear();
        for m in provider.models {
            if m.id.trim().is_empty()
                || m.input
                    .is_some_and(|kinds| !kinds.iter().any(|s| s == "text"))
                || client.models.iter().any(|(id, _)| *id == m.id)
            {
                continue;
            }
            if let Some(limit) = m.context_window.filter(|n| *n > 0) {
                client.context_windows.insert(m.id.clone(), limit);
            }
            if m.reasoning {
                let levels = m
                    .levels
                    .into_iter()
                    .filter_map(|(k, v)| Some((k, v.filter(|s| !s.is_empty())?)))
                    .collect();
                client.levels.insert(m.id.clone(), levels);
            }
            client.models.push((m.id, m.reasoning));
        }
        Ok(client)
    }
}
