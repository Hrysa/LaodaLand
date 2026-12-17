use async_trait::async_trait;
use laoda_harness::*;
use laoda_miot::{Device, MiotClient, PropertyId, PropertyWrite};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone)]
pub enum Devices {
    Unavailable,
    Demo(Arc<AtomicBool>),
    Miot(Arc<MiotClient>),
}

#[derive(Clone)]
pub struct Target {
    pub label: String,
    pub device: Device,
}

impl Target {
    pub fn light(&self) -> bool {
        self.device
            .spec_type
            .as_deref()
            .is_some_and(|s| s.starts_with("urn:miot-spec-v2:device:light:"))
    }
}

impl Devices {
    pub async fn targets(&self, home: &str) -> Result<Vec<Target>, &'static str> {
        let devices = match self {
            Self::Unavailable => return Err("米家未配置，请选择独立对话"),
            Self::Demo(_) => vec![Device {
                did: "demo".into(),
                name: "客厅灯".into(),
                room_name: Some("客厅".into()),
                home_id: Some("demo".into()),
                spec_type: Some("urn:miot-spec-v2:device:light:demo".into()),
                online: true,
                model: None,
                room_id: None,
                home_name: Some("模拟家庭".into()),
            }],
            Self::Miot(client) => {
                let inv = client
                    .ensure_inventory()
                    .await
                    .map_err(|_| "请先登录米家并同步设备")?;
                if !inv.homes.iter().any(|h| h.id == home) {
                    return Err("请先选择当前米家家庭");
                }
                inv.devices
            }
        };
        let mut targets = Vec::new();
        for device in devices
            .into_iter()
            .filter(|d| d.home_id.as_deref() == Some(home))
        {
            let room = device.room_name.as_deref().unwrap_or("未分房间");
            let name = device.home_name.as_deref().unwrap_or("家庭");
            let label = format!(
                "{} · {} · {} · {}",
                targets.len() + 1,
                name,
                room,
                device.name
            );
            targets.push(Target { label, device });
        }
        if targets.is_empty() {
            return Err("此家庭没有可用设备");
        }
        Ok(targets)
    }
}

pub struct DeviceTool {
    pub devices: Devices,
    pub targets: Arc<Vec<Target>>,
    pub write: bool,
}

impl DeviceTool {
    fn resolve(&self, args: &Value) -> Option<&Target> {
        let label = args.get("target")?.as_str()?;
        let target = self.targets.iter().find(|t| t.label == label)?;
        let fields = args.as_object()?.len();
        if self.write {
            if fields != 2 || !target.light() || !args["on"].is_boolean() {
                return None;
            }
        } else if fields != 1 {
            return None;
        }
        Some(target)
    }
}

#[async_trait]
impl Tool for DeviceTool {
    fn spec(&self) -> ToolSpec {
        let mut parameters = json!({"type":"object","properties":{"target":{"type":"string"}},"required":["target"],"additionalProperties":false});
        let (name, description) = if self.write {
            parameters["properties"]["on"] = json!({"type":"boolean"});
            parameters["required"] = json!(["target", "on"]);
            (
                "set_light",
                "确认后设置指定灯的电源并读回。target 使用目录内的完整标签。",
            )
        } else {
            (
                "device_status",
                "读取指定设备在线状态和可读的电源属性。target 使用目录内的完整标签。",
            )
        };
        ToolSpec {
            name: name.into(),
            description: description.into(),
            parameters,
            version: "1".into(),
        }
    }

    fn visible(&self, _: &Scope) -> bool {
        !self.write || self.targets.iter().any(Target::light)
    }

    fn authorize(&self, scope: &Scope, args: &Value) -> Policy {
        let Some(target) = self.resolve(args) else {
            return Policy::Deny;
        };
        if target.device.home_id.as_deref() != Some(&scope.project) {
            return Policy::Deny;
        }
        if self.write {
            Policy::Ask
        } else {
            Policy::Allow
        }
    }

    async fn execute(&self, scope: &Scope, call: &Invocation) -> Result<Value, ToolError> {
        let target = self.resolve(&call.args).ok_or(ToolError::Rejected)?;
        let desired = call.args["on"].as_bool();
        let power = match &self.devices {
            Devices::Unavailable => return Err(ToolError::Rejected),
            Devices::Demo(lamp) => {
                if let Some(value) = desired {
                    lamp.store(value, Ordering::SeqCst);
                }
                Some(lamp.load(Ordering::SeqCst))
            }
            Devices::Miot(client) => {
                let device = &target.device;
                let inventory = if desired.is_some() {
                    client.sync_devices().await
                } else {
                    client.ensure_inventory().await
                }
                .map_err(|_| ToolError::Rejected)?;
                if !inventory.devices.iter().any(|d| {
                    d.did == device.did
                        && d.home_id.as_ref() == Some(&scope.project)
                        && d.spec_type == device.spec_type
                        && d.name == device.name
                        && d.room_name == device.room_name
                }) {
                    return Err(ToolError::Rejected);
                }
                let prop = if let Some(urn) = &device.spec_type {
                    client
                        .specification(urn)
                        .await
                        .ok()
                        .and_then(|spec| power_property(&spec, self.write))
                } else {
                    None
                };
                if let Some(value) = desired {
                    let id = prop.ok_or(ToolError::Rejected)?;
                    let result = client
                        .set_properties(
                            &device.did,
                            &[PropertyWrite {
                                siid: id.siid,
                                piid: id.piid,
                                value: json!(value),
                            }],
                        )
                        .await
                        .map_err(|_| ToolError::Unknown)?;
                    if result.first().is_none_or(|r| r.code != 0) {
                        return Err(ToolError::Rejected);
                    }
                }
                if let Some(id) = prop {
                    client
                        .get_properties(&device.did, &[id])
                        .await
                        .ok()
                        .and_then(|results| results.into_iter().find(|r| r.code == 0))
                        .and_then(|r| r.value)
                        .and_then(|value| value.as_bool())
                } else {
                    None
                }
            }
        };
        if desired.is_some() && desired != power {
            return Err(ToolError::Unknown);
        }
        Ok(json!({"target":target.label,"online_snapshot":target.device.online,"on":power}))
    }
}

// A lamp may also expose switches for its indicator or auxiliary controls.
fn power_property(spec: &Value, write: bool) -> Option<PropertyId> {
    let kind = spec["type"].as_str()?.split(':').nth(3)?;
    if write && kind != "light" {
        return None;
    }
    let mut matches = Vec::new();
    for service in spec["services"].as_array()? {
        if !service["type"]
            .as_str()?
            .starts_with(&format!("urn:miot-spec-v2:service:{kind}:"))
        {
            continue;
        }
        for p in service["properties"].as_array()? {
            if !p["type"]
                .as_str()?
                .starts_with("urn:miot-spec-v2:property:on:")
                || p["format"] != "bool"
            {
                continue;
            }
            let access = p["access"].as_array()?;
            if !access.iter().any(|v| v == "read")
                || (write && !access.iter().any(|v| v == "write"))
            {
                continue;
            }
            matches.push(PropertyId {
                siid: service["iid"].as_u64()?.try_into().ok()?,
                piid: p["iid"].as_u64()?.try_into().ok()?,
            });
        }
    }
    if let [id] = matches.as_slice() {
        Some(*id)
    } else {
        None
    }
}

pub struct HomeModel {
    pub targets: Arc<Vec<Target>>,
    pub remote: Option<Arc<dyn ModelProvider>>,
}

#[async_trait]
impl ModelProvider for HomeModel {
    fn route(&self) -> &str {
        self.remote
            .as_ref()
            .map_or("local", |remote| remote.route())
    }
    async fn complete(
        &self,
        r: Request<'_>,
        preview: &mut Preview<'_>,
    ) -> Result<Reply, ModelError> {
        let mut reply = Reply::default();
        match r.input.last() {
            Some(Input::User(input)) => {
                if let Some(remote) = &self.remote {
                    let mut proposed = remote.complete(r, preview).await?;
                    // One instruction can affect at most one device. Report the actual
                    // tool result locally, even if the model goes offline after approval.
                    if proposed.calls.len() > 1 {
                        return Err(ModelError::Protocol);
                    }
                    if proposed.calls.is_empty() {
                        proposed.text = format!("未操作设备。{}", proposed.text);
                    }
                    return Ok(proposed);
                }
                let (action, candidates) = matches_for_input(input, &self.targets);
                if let [target] = candidates.as_slice() {
                    let mut args = json!({"target":target.label});
                    let tool = if let Some(value) = action {
                        if !target.light() {
                            reply.text = "目前只支持控制灯的开关。".into();
                            return Ok(reply);
                        }
                        args["on"] = json!(value);
                        "set_light"
                    } else {
                        "device_status"
                    };
                    reply.calls.push(Call {
                        id: "device".into(),
                        name: tool.into(),
                        arguments: args.to_string(),
                    });
                } else if candidates.is_empty() {
                    reply.text =
                        "没有匹配到设备。请说出房间和设备名，例如「查询客厅灯」或「关闭客厅灯」。"
                            .into();
                } else {
                    let names = candidates
                        .iter()
                        .map(|t| t.label.as_str())
                        .collect::<Vec<_>>()
                        .join("、");
                    reply.text = format!("有多个匹配设备，请指定房间或完整标签：{names}");
                }
            }
            Some(Input::Result { output, .. }) => {
                reply.text = describe_result(output);
            }
            _ => return Err(ModelError::Protocol),
        }
        Ok(reply)
    }
}

pub(super) fn describe_result(output: &Value) -> String {
    let value = &output["value"];
    match output["error"].as_str() {
        Some("approval_denied") => "已拒绝，未执行。".into(),
        Some("approval_expired") => "确认已过期，未执行。".into(),
        Some(_) => "设备操作未成功，请检查设备能力和连接。".into(),
        None if output["output_omitted"] == true => "结果过长，请核实设备状态。".into(),
        None => {
            let status = match value["on"].as_bool() {
                Some(true) => "已开启",
                Some(false) => "已关闭",
                None if value["online_snapshot"] == true => "上次同步时在线，当前电源状态未知",
                None => "上次同步时离线，当前电源状态未知",
            };
            format!("{}：{status}", value["target"].as_str().unwrap_or_default())
        }
    }
}

fn parse_command(input: &str) -> (Option<bool>, &str) {
    let input = input.strip_prefix("请").unwrap_or(input);
    for (prefix, value) in [
        ("打开", Some(true)),
        ("开启", Some(true)),
        ("关闭", Some(false)),
        ("关掉", Some(false)),
        ("关", Some(false)),
        ("开", Some(true)),
        ("查询", None),
        ("查看", None),
    ] {
        if let Some(name) = input.strip_prefix(prefix) {
            return (value, name.trim());
        }
    }
    (
        None,
        input.trim_end_matches("的状态").trim_end_matches("开着吗"),
    )
}

pub fn matches_for_input<'a>(
    input: &str,
    targets: &'a [Target],
) -> (Option<bool>, Vec<&'a Target>) {
    let input = input.trim_matches(|c: char| c.is_whitespace() || "。！？?!".contains(c));
    let (action, name) = parse_command(input);
    let candidates = targets
        .iter()
        .filter(|target| {
            let d = &target.device;
            let room = d.room_name.as_deref().unwrap_or_default();
            name == d.name
                || name == target.label
                || name == format!("{room}{}", d.name)
                || (target.light() && (name == "灯" || name == format!("{room}灯")))
        })
        .collect();
    (action, candidates)
}
