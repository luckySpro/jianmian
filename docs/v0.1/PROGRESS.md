# 进度日志（PROGRESS）

| 时间 | 阶段 | 完成了什么 | 下一步 |
| --- | --- | --- | --- |
| 2026-12-18 21:42 | 规划 | 更新技能视觉规范，初始化仓库与 v0.1 三份长任务文档 | 搭建 Tauri 2 + Vue 3 跨平台骨架 |
| 2026-12-18 21:57 | MVP 交付 | 完成 Tauri 2 + Vue 3 桌面端核心与模型/本地 CLI 检测设置，Rust 4 项单测通过并成功打包 macOS `Interview Copilot.app` (10.57 MiB) | 接入实时音频流转写与跨平台 CI 发行 |
| 2026-12-18 22:07 | v0.2.0 完整可用 | 接通真实 AI 引擎（agy/claude/codex/gemini/ollama/OpenAI 兼容）、百炼 paraformer-realtime-v2 流式 WebSocket ASR、16kHz PCM 麦克风采集与 ffmpeg MP3 归档、AI 简历解析、6 节终评弹窗、Track B 原声精听与原生 `.md` 导出；Rust 零警告、5/5 单测通过，重新打包 `Interview Copilot.app` (14.60 MiB) | 按需补充 CAM++ 声纹 ONNX 自动分角色、线上双轨系统音频采集与跨平台 CI 发行 |
| 2026-12-18 22:17 | v0.2.1 谈话人识别 | 新增纯 Rust `voiceprint.rs`（AudioRingBuffer + Mel 频谱声纹 + 5s 录入 + 在线双质心盲聚类），升级 `asr.rs` 支持单麦声纹与线上双轨并发分角色，Rust 零警告 7/7 单测通过，重新打包 `Interview Copilot.app` (14.62 MiB) | 真实桌面实测双人声纹阈值与线上双轨捕获 |
| 2026-12-18 22:22 | v0.3.0 完整交付 | 补齐 90s Track B 自动滚动切片原声对照 ASR 复核与尾片补完、原声回灌 Track A/终评、ASR 握手缓冲与断线自动重连、AGY 失败自动兜底 OpenAI、岗位 JD 粘贴/导入 AI 自动拆解 Rubric、新建候选人/搜索/完整简历弹窗/五维手动微调/总榜汇总导出/AGY 登录态检测、README 与跨平台发布 CI；`cargo clippy -D warnings` 零警告、7/7 单测通过，打包 `Interview Copilot.app` (14.86 MiB) | 真实桌面用个人 Key 端到端实测与配置 CI 签名发布 |
| 2026-12-19 07:34 | v0.4.0 岗位树与四格式导出 | 重构为以岗位为根节点的树形工作流（Position → Rubric + 简历/候选人子节点，自动兼容迁移旧数据），新增共享文档模型与纯 Rust Word(.docx)/Excel(.xlsx)/PDF/Markdown 四格式导出器（覆盖单人报告与岗位总榜）；8/8 单测通过、clippy 零警告，打包 `Interview Copilot.app` (15.23 MiB) | 真实桌面用 Word/Excel/WPS/预览打开核对版式 |
| 2026-12-19 07:47 | v0.4.1 简历全生命周期 CRUD | 补齐批量多选上传 PDF 简历、树节点直接查看/编辑/删除/跨岗位移动、弹窗打开系统原 PDF/替换 PDF/编辑正文、删除岗位确认；8/8 单测通过、clippy 零警告，打包 `Interview Copilot.app` (15.20 MiB) 并推送至 GitHub | 确认后合并至 main 并触发跨平台发布 CI |
| 2026-12-19 08:08 | v0.4.2 交互与设置深化 | 简历上传改为「待解析 → 解析中… → 真实评级/解析失败」动态状态并支持批量后台逐份解析；「岗位列表 / JD」升级为左岗位列表+右详情双栏管理；新增「全局设置」三子页（模型与本地 CLI / 语音转写与声纹 / 外观与通用）；8/8 单测通过、clippy 零警告，打包 v0.4.2 并推送 GitHub | 继续按实测反馈迭代 |
| 2026-12-19 08:18 | v0.5.0 视觉图标、极简底栏与拾音设备路由 | 全站菜单与岗位树升级统一线性 SVG 图标；左下角重构为极简一行工具底栏（声纹状态胶囊 + 新建/浮窗/主题图标）；新增多音频输入设备枚举与双轨设备路由（适配 Mac+iPhone / 耳机+BlackHole 场景）；8/8 单测通过、clippy 零警告，打包 v0.5.0 并推送 GitHub | 实测耳机与 Mac+iPhone 双轨拾音 |
| 2026-12-19 09:15 | v0.6.0 录音上传与 PDF 拖放导入 | 新增针对任意简历/候选人上传外部面试录音（支持 mp3/m4a/wav/aac 等，自动 ffmpeg 转 24kbps MP3 归档并支持重听对照复核）；接入 Tauri 2 原生文件拖放，支持直接将 PDF 拖入任意岗位树节点（悬停高亮）及拖放音频关联当前候选人；8/8 单测通过、clippy 零警告，打包 v0.6.0 并推送 GitHub | 按实测继续迭代 |
