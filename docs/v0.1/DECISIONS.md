# 架构与设计决策记录（DECISIONS）

## D-001：采用 Tauri 2 + Rust + Vue 3（TypeScript）
- **结论**：使用 Tauri 2 作为跨平台桌面外壳，Rust 负责本地存储、CLI 探测、PDF/音频桥接与升级状态机，Vue 3 + TypeScript 负责现代桌面 UI。
- **原因**：符合 `lucky-rust-fullstack` 规范，体积小、原生性能好、支持 macOS/Windows/Linux 跨平台打包与内置强制升级。

## D-002：采用现代深浅双模式（深色默认）+ 双形态窗口
- **结论**：默认深邃炭黑主题，浅色采用低亮度冷灰 + 弥散阴影；支持「完整工作台」与「伴随浮窗（HUD）」一键切换。
- **原因**：用户审阅样稿后确认传统色在工具软件中显旧，且线上视频面试需要不遮挡画面的伴随浮窗形态。

## D-003：配置全界面化与本地 CLI 自动探测
- **结论**：所有模型（Track A 文字、Track B 原声、简历解析、ASR）与本地 CLI 检测均在界面内完成，桌面端自动补全 Homebrew/nvm/`~/.local/bin` 等 PATH。
- **原因**：桌面 App 默认拿不到 shell PATH，必须由 Rust 层自动补全并给出可视化检测结果。
