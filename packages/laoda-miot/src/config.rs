use std::{path::PathBuf, time::Duration};

use reqwest::Url;

use crate::Error;

#[derive(Clone, Copy, Debug, Default)]
pub enum Region {
    #[default]
    China,
    Germany,
    Singapore,
    UnitedStates,
    Russia,
    India,
}

impl Region {
    pub fn parse(value: &str) -> Result<Self, Error> {
        match value {
            "cn" => Ok(Self::China),
            "de" => Ok(Self::Germany),
            "sg" => Ok(Self::Singapore),
            "us" => Ok(Self::UnitedStates),
            "ru" => Ok(Self::Russia),
            "i2" => Ok(Self::India),
            _ => Err(Error::Configuration("MIOT_REGION 不受支持")),
        }
    }

    pub fn api_url(self) -> &'static str {
        match self {
            Self::China => "https://ha.api.io.mi.com/",
            Self::Germany => "https://de.ha.api.io.mi.com/",
            Self::Singapore => "https://sg.ha.api.io.mi.com/",
            Self::UnitedStates => "https://us.ha.api.io.mi.com/",
            Self::Russia => "https://ru.ha.api.io.mi.com/",
            Self::India => "https://i2.ha.api.io.mi.com/",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub client_id: u64,
    pub business_id: String,
    pub device_id: String,
    pub api_url: Url,
    pub authorize_url: Url,
    pub token_url: Url,
    pub redirect_uri: Url,
    pub spec_url: Url,
    pub session_path: PathBuf,
    /// Empty means all homes returned by this account.
    pub home_ids: Vec<String>,
    pub timeout: Duration,
}

impl Config {
    /// Public OAuth application metadata from Xiaomi Home, for wire compatibility.
    /// Use remains subject to the upstream application's license and access policy.
    pub fn xiaomi_home(region: Region, session_path: PathBuf) -> Result<Self, Error> {
        let base = region.api_url();
        let mut config = Self::new(
            2_882_303_761_520_251_711,
            "haapi".into(),
            &format!("{base}app/v2/ha/oauth/get_token"),
            "http://homeassistant.local:8123/api/webhook/laoda-zhongshu",
            session_path,
        )?;
        config.api_url = base
            .parse()
            .map_err(|_| Error::Configuration("区域 URL 无效"))?;
        config.device_id = "ha.laoda-zhongshu".into();
        Ok(config)
    }

    /// No HA client ID, business ID, or token endpoint is embedded here.
    /// The caller must supply its own authorized application configuration.
    pub fn new(
        client_id: u64,
        business_id: String,
        token_url: &str,
        redirect_uri: &str,
        session_path: PathBuf,
    ) -> Result<Self, Error> {
        let parse = |value| Url::parse(value).map_err(|_| Error::Configuration("URL 格式错误"));
        let config = Self {
            client_id,
            business_id,
            device_id: "laoda-zhongshu".into(),
            api_url: parse(Region::China.api_url())?,
            authorize_url: parse("https://account.xiaomi.com/oauth2/authorize")?,
            token_url: parse(token_url)?,
            redirect_uri: parse(redirect_uri)?,
            spec_url: parse("https://miot-spec.org/miot-spec-v2/instance")?,
            session_path,
            home_ids: vec![],
            timeout: Duration::from_secs(15),
        };
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), Error> {
        if self.client_id == 0
            || self.business_id.trim().is_empty()
            || self.device_id.trim().is_empty()
        {
            return Err(Error::Configuration("Client ID、业务 ID、设备 ID 不能为空"));
        }
        reqwest::header::HeaderValue::from_str(&self.business_id)
            .map_err(|_| Error::Configuration("业务 ID 不能包含非法 HTTP 字符"))?;
        for (url, is_callback) in [
            (&self.api_url, false),
            (&self.authorize_url, false),
            (&self.token_url, false),
            (&self.redirect_uri, true),
            (&self.spec_url, false),
        ] {
            let loopback = url
                .host_str()
                .is_some_and(|host| host == "localhost" || host == "127.0.0.1" || host == "[::1]");
            let integration_callback = is_callback
                && url.host_str() == Some("homeassistant.local")
                && url.port() == Some(8123);
            if !(url.scheme() == "https"
                || url.scheme() == "http" && (loopback || integration_callback))
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(Error::Configuration(
                    "端点必须为 HTTPS（本机测试允许 HTTP），且不能包含账号、查询串或片段",
                ));
            }
        }
        if self.api_url.path() != "/" || self.timeout.is_zero() {
            return Err(Error::Configuration(
                "API URL 必须为站点根地址，超时必须大于零",
            ));
        }
        Ok(())
    }
}
