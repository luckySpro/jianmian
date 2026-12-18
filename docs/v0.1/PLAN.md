# Interview Copilot Desktop v0.1 实施计划

## 1. 目标与验收链路
- **产品**：跨平台桌面端实时面试副驾（署名 **M&J Group**，`473276@qq.com`）。
- **核心链路**：
  1. 在「引擎与设置」一键检测本机支持的 AI CLI（`agy`、`claude`、`codex`、`gemini`、`ollama` 等）及 `ffmpeg`/`pdftotext`，配置文本/原声/解析模型与百炼 ASR Key。
  2. 在「岗位标准（Rubric）」配置目标岗位、偏好与通用母题并原子持久化。
  3. 导入候选人 PDF 简历，自动生成速查手卡；在「完整工作台」或「伴随浮窗（HUD）」进行实时记录/双通道分析、五维评分、原声校准与横向对比总榜，支持一键导出 Markdown 纪要。
  4. 内置强制升级检查器（`policy.json` + minisign 验签框架）。

## 2. 架构分层
- **前端**：Vue 3 + TypeScript + Vite（现代深浅双模式，默认深色，含完整工作台与一键伴随浮窗）。
- **Rust 原生层（Tauri 2）**：
  - `storage.rs`：平台应用数据目录、原子写入（tmp + rename）与备份。
  - `cli_detect.rs`：桌面端 PATH 补全、本机 CLI（`agy`/`claude`/`codex`/`gemini`/`ollama`/`ffmpeg`/`pdftotext`）自动探测、版本与登录态检测。
  - `config.rs`：模型与引擎配置（界面化管理、校验、恢复默认、导入导出脱敏）。
  - `domain.rs`：Rubric、候选人、逐字稿、五维评分与 Markdown 导出。
  - `update.rs`：semver 比较与强制升级策略状态机。

## 3. 分阶段计划
1. 骨架：Tauri 2 + Vue 3 项目初始化与编译打通。
2. Rust 核心：存储、配置、CLI 探测、领域模型与单元测试。
3. 现代桌面界面：工作台 + 伴随浮窗 + 总榜 + 岗位标准 + 模型与 CLI 检测设置页。
4. 质量验收：`cargo test`、`cargo clippy`、`npm run build` 验证与交付说明。
