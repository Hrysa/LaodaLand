# 牢大中枢 · Web 应用设计

页面导航、对话区和配置表单由中枢业务决定，不构成其他应用的布局要求。共同基础为 [Universal Language v2.2](../../../../docs/design/universal-language-v2-ios/README.md)。

## 当前导航

模块入口收进顶部下拉菜单；会话标题、模型、进程和外观位于同一条 header。对话页只保留一个可收起的会话侧栏，桌面释放原模块侧栏占用的 208px。代理、家庭和设置由同一菜单进入；窄屏的会话列表采用抽屉。

参考 [Rider 主工具栏的模块入口收纳方式](https://www.jetbrains.com/help/rider/New_UI.html)，颜色与组件继续使用项目设计语言。此布局只适用于中枢，不增加共享导航规范。

- [验证范围](VALIDATION.md) / [浏览器检查记录](browser-report.json)

验证使用使用独立临时数据目录的实际 Hub，模型与家庭任务均未启用。有数据的标题、模型切换和进程入口另外用浏览器模拟状态验证；未发送真实模型请求。生产 UI 位于 `../../frontend/`，Cargo 自动构建并内嵌共享 CSS 与前端资源，重新构建并重启 Hub 后生效；原版保留在 `../../bin/ui/`。
