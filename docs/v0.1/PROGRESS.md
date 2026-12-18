# 进度日志（PROGRESS）

| 时间 | 阶段 | 完成了什么 | 下一步 |
| --- | --- | --- | --- |
| 2026-12-18 21:42 | 规划 | 更新技能视觉规范，初始化仓库与 v0.1 三份长任务文档 | 搭建 Tauri 2 + Vue 3 跨平台骨架 |
| 2026-12-18 21:57 | MVP 交付 | 完成 Tauri 2 + Vue 3 桌面端核心与模型/本地 CLI 检测设置，Rust 4 项单测通过并成功打包 macOS `Interview Copilot.app` (10.57 MiB) | 接入实时音频流转写与跨平台 CI 发行 |
| 2026-12-18 22:07 | v0.2.0 完整可用 | 接通真实 AI 引擎（agy/claude/codex/gemini/ollama/OpenAI 兼容）、百炼 paraformer-realtime-v2 流式 WebSocket ASR、16kHz PCM 麦克风采集与 ffmpeg MP3 归档、AI 简历解析、6 节终评弹窗、Track B 原声精听与原生 `.md` 导出；Rust 零警告、5/5 单测通过，重新打包 `Interview Copilot.app` (14.60 MiB) | 按需补充 CAM++ 声纹 ONNX 自动分角色、线上双轨系统音频采集与跨平台 CI 发行 |
| 2026-12-18 22:17 | v0.2.1 谈话人识别 | 新增纯 Rust `voiceprint.rs`（AudioRingBuffer + Mel 频谱声纹 + 5s 录入 + 在线双质心盲聚类），升级 `asr.rs` 支持单麦声纹与线上双轨并发分角色，Rust 零警告 7/7 单测通过，重新打包 `Interview Copilot.app` (14.62 MiB) | 真实桌面实测双人声纹阈值与线上双轨捕获 |
| 2026-12-18 22:22 | v0.3.0 完整交付 | 补齐 90s Track B 自动滚动切片原声对照 ASR 复核与尾片补完、原声回灌 Track A/终评、ASR 握手缓冲与断线自动重连、AGY 失败自动兜底 OpenAI、岗位 JD 粘贴/导入 AI 自动拆解 Rubric、新建候选人/搜索/完整简历弹窗/五维手动微调/总榜汇总导出/AGY 登录态检测、README 与跨平台发布 CI；`cargo clippy -D warnings` 零警告、7/7 单测通过，打包 `Interview Copilot.app` (14.86 MiB) | 真实桌面用个人 Key 端到端实测与配置 CI 签名发布 |
