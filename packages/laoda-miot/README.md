# laoda-miot

中枢的独立 Rust MIoT 云端客户端，不加载或模拟 HA 的实体、配置流或执行环境。Reqwest 0.13 / Rustls / Tokio 提供异步连接复用。

`MiotClient` 提供 authorize、complete_authorization、status、logout、sync_devices、ensure_inventory、get_properties、set_properties、action、specification。

`Config::xiaomi_home` 保留原集成公开的 OAuth 应用标识与接口配置；`Config::new` 支持调用方的其他获准应用配置，均不包含用户密码或令牌。相关上游许可保留在 [UPSTREAM-LICENSE.md](UPSTREAM-LICENSE.md)。协议兼容和本地测试不代表新增云端接入许可或真实账号验证通过。

参考：

- [中文 README](https://github.com/XiaoMi/ha_xiaomi_home/blob/main/doc/README_zh.md)：登录、设备导入、云端 HTTP/MQTT、本地网关、能力模型。
- [miot_cloud.py](https://github.com/XiaoMi/ha_xiaomi_home/blob/main/custom_components/xiaomi_home/miot/miot_cloud.py)：请求字段、响应封装和分页。
- [config_flow.py](https://github.com/XiaoMi/ha_xiaomi_home/blob/main/custom_components/xiaomi_home/config_flow.py)、[const.py](https://github.com/XiaoMi/ha_xiaomi_home/blob/main/custom_components/xiaomi_home/miot/const.py)：公开 OAuth 配置与回调要求。

接入方式见[中枢家庭模块](../../apps/laoda-hub/README.md#家庭模块)，手机调用见[接口契约](../contracts/openapi.yaml)。
