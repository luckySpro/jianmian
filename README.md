# Interview Copilot Desktop

**M&J Group**（`473276@qq.com`）跨平台实时面试副驾桌面端（Tauri 2 + Rust + Vue 3 / TypeScript）。

## 核心能力
- **现代双形态界面**：默认深邃炭黑主题（浅色低亮度冷灰 + 弥散阴影），支持 **「完整工作台」** 与 **「伴随浮窗（HUD，自动置顶不遮挡视频会议）」** 一键切换。
- **岗位标准（Rubric）智能导入**：支持直接粘贴整段 JD 文本，或导入 `.txt` / `.md` / `.doc` / `.docx` / `.pdf` / `.json` 岗位文件，AI 自动拆解为目标岗位、培养定位、性格偏好、务实标准与通用母题。
- **多引擎模型配置与本地 CLI 探测**：桌面端自动补全 Homebrew / ServBay / nvm / `~/.local/bin` / `~/.gemini/bin` 路径，一键探测 `agy`、`claude`、`codex`、`gemini`、`ollama`、`ffmpeg`、`pdftotext`；支持主 CLI 失败时自动无缝兜底到 OpenAI 兼容接口（vLLM / DeepSeek 等），并提供一键连通性与 `agy login --status` 检测。
- **实时流式 ASR + 双模式谈话人识别**：
  - 直连阿里云百炼 `paraformer-realtime-v2` WebSocket（握手缓冲、断线自动重连最多 10 次、时间偏移对齐、实时 MP3 归档）。
  - **单麦声纹**：内置 3D-Speaker CAM++ 中文声纹模型（Apache-2.0，约 15MB，纯 Rust 本地推理，不上传声音）。每句转写按标点和停顿分段识别，一句里换了人会自动拆开；匹配上已录声纹的是面试官，其余均为候选人。未录声纹时以第一个说话的人为面试官。
  - 模型文件 `src-tauri/assets/campplus_zh_16k.onnx` 取自 npm 包 `ptmaker-voiceprint-campplus@1.0.0`，SHA-256 `761e18a075c33a34ffe3b68abf1af5f139fe2bb8707f0ef6009eca6f77ac54e2`。
  - **线上双轨**：麦克风 = 面试官，候选人声音在 macOS 14.4 及以上直接采集本机系统声音（首次使用需允许系统录音），在 Windows 上取共享会议窗口/标签页音频，也可以指定 BlackHole 等虚拟声卡。macOS 会收录所有应用播放的声音，收听时请关闭音乐等。
- **双通道并行分析 + 原声对照 ASR 复核**：
  - **Track A**：按间隔（默认 15s）或手动「立即追问」增量输出下一句追问、按岗位自定义维度与权重的实时评分（支持手动滑块微调）与简历核验雷达。
  - **Track B**：每累计满切片时长（默认 90s）自动切出 24kbps MP3，**连同同一时间段的 ASR 逐字稿一起送给 `agy` 亲耳对照复核**（输出 ASR 纠错、语气信号、原声核实、风险预警）并回灌 Track A；停止录音时若尾片 ≥ 3s 自动补完；历史归档录音支持一键「重听对照复核」。
- **总榜与导出**：候选人搜索、新建空白候选人、PDF / Word（.doc、.docx）/ Markdown 简历导入与完整简历弹窗、6 节结构化终评（自动采信原声复核结果，按章节可视化排版）。单人报告、横向总榜和岗位面试结果均可导出 Word / Excel / PDF / MD，其中岗位面试结果按初面、二面、终面分组，也可以只导出某一轮。

## 本地开发与构建

```bash
npm install
npm run dev          # 仅前端预览
npm run tauri -- dev # 启动桌面端开发态
npm run build        # 前端类型检查与生产构建
cd src-tauri && cargo test --offline && cargo clippy --all-targets -- -D warnings
cd .. && npm run tauri -- build --bundles app,dmg
```

## macOS 首次打开
安装包没有 Apple 开发者证书，只有本地签名，首次打开会被系统拦截一次：

1. 把应用拖进「应用程序」文件夹，双击打开，在提示框里点「完成」。
2. 打开「系统设置 → 隐私与安全性」，在底部找到 Interview Copilot，点「仍要打开」。

也可以在终端执行 `xattr -dr com.apple.quarantine "/Applications/Interview Copilot.app"`。之后在应用内升级不需要重复这一步，但 macOS 可能会重新询问麦克风和系统录音权限。

## 版本升级与发布
- 应用启动时检查 GitHub Releases 的 `latest.json`，也可在「全局设置 → 外观与快捷键」手动检查。下载的安装包用内置公钥验签，不符则拒绝安装。收听中不会弹出升级提示。Linux 仅 AppImage 保证支持应用内升级。
- 发布前同步更新 `package.json`、`Cargo.toml`、`tauri.conf.json` 的版本号，并新增 `docs/release-notes/v<版本>.md`。
- 在 Actions 手动运行 **Release Desktop**，或推送 `v*` 标签。流程先建草稿，四端都打包并检查通过后才公开。勾选 `force` 会把本版本设为最低可用版本；取消勾选 `publish` 则只打包检查。
- 需要仓库 Secrets：`TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。私钥丢失后，已安装的版本无法再应用内升级，请另行备份，切勿提交到仓库。
