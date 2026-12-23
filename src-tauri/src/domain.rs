use crate::cli_detect::find_binary;
use crate::storage::{app_data_dir, atomic_write_json, daily_snapshot, read_json};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rubric {
    #[serde(default)]
    pub role_title: String,
    #[serde(default)]
    pub core_goal: String,
    #[serde(default)]
    pub key_traits: String,
    #[serde(default)]
    pub pragmatic_bar: String,
    #[serde(default)]
    pub custom_questions: Vec<String>,
    #[serde(default)]
    pub extra_notes: String,
    /// 本岗位的评分维度与权重
    #[serde(default = "default_dimensions")]
    pub dimensions: Vec<ScoreDimension>,
}

impl Rubric {
    /// 实际生效的评分维度；配置为空时退回默认五维
    pub fn dims(&self) -> Vec<ScoreDimension> {
        let dims: Vec<_> = self
            .dimensions
            .iter()
            .filter(|d| !d.key.is_empty() && !d.name.trim().is_empty())
            .cloned()
            .collect();
        if dims.is_empty() {
            default_dimensions()
        } else {
            dims
        }
    }
}

impl Default for Rubric {
    fn default() -> Self {
        Self {
            role_title: "AI 辅助全栈工程师 / 未来 FDE".to_string(),
            core_goal: "培养能熟练驾驭 AI 编程工具的全栈交付工程师，未来具备 FDE（前线部署与客户沟通）及项目管理潜力。".to_string(),
            key_traits: "听话（可塑性高、尊重拍板、执行力强）、能吃苦（抗压、接受客户现场短期驻场与救火）、诚实不硬编。".to_string(),
            pragmatic_bar: "不追求即插即用大牛，接受简历适度润色，重在真实工程底子、AI 使用深度与培养潜力。".to_string(),
            custom_questions: vec![
                "平时用哪些 AI 编程工具？有没有用过 Claude Code / Codex / Cursor 等 Agent 工具或 CLI？".to_string(),
                "每月自己在 AI 工具上花多少钱？主要订阅哪家？".to_string(),
                "你觉得 AI 给你提效了百分之多少或几倍？最近抓出过 AI 生成代码的什么隐蔽坑？".to_string(),
                "能否接受项目交付期间 1–2 个月左右的短期出差或客户现场驻场？".to_string(),
            ],
            extra_notes: String::new(),
            dimensions: default_dimensions(),
        }
    }
}

/// 岗位的一个评分维度。key 是评分的存储键，改名不影响已有评分
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreDimension {
    pub key: String,
    pub name: String,
    /// 相对权重，不要求合计 100；0 表示只打分、不计入均分
    #[serde(default = "default_weight")]
    pub weight: f32,
    /// 评分标准，写进提示词
    #[serde(default)]
    pub criteria: String,
}

fn default_weight() -> f32 {
    20.0
}

const LEGACY_DIMENSIONS: [(&str, &str); 5] = [
    ("tech_base", "专业底子"),
    ("ai_leverage", "AI 提效"),
    ("coachable", "可塑性"),
    ("grit", "抗压吃苦"),
    ("fde_pm", "FDE 潜质"),
];

/// 旧岗位没有维度配置，沿用原来的五维等权
pub fn default_dimensions() -> Vec<ScoreDimension> {
    LEGACY_DIMENSIONS
        .iter()
        .map(|(key, name)| ScoreDimension {
            key: key.to_string(),
            name: name.to_string(),
            weight: default_weight(),
            criteria: String::new(),
        })
        .collect()
}

/// 由 AI 或 jj-core 给出的 (名称, 权重, 评分标准) 生成维度：去重、最多 8 个、权重折算成合计约 100
pub fn build_dimensions(items: Vec<(String, Option<f64>, String)>) -> Vec<ScoreDimension> {
    let mut kept: Vec<(String, Option<f64>, String)> = Vec::new();
    for (name, weight, criteria) in items {
        let name = name.trim().to_string();
        if !name.is_empty() && kept.len() < 8 && kept.iter().all(|k| k.0 != name) {
            kept.push((name, weight.filter(|w| w.is_finite() && *w > 0.0), criteria.trim().to_string()));
        }
    }
    // 缺权重的按其余维度的平均值补
    let known: Vec<f64> = kept.iter().filter_map(|k| k.1).collect();
    let fill = if known.is_empty() { 1.0 } else { known.iter().sum::<f64>() / known.len() as f64 };
    let total: f64 = kept.iter().map(|k| k.1.unwrap_or(fill)).sum();
    kept.into_iter()
        .map(|(name, weight, criteria)| ScoreDimension {
            key: LEGACY_DIMENSIONS
                .iter()
                .find(|(_, n)| *n == name)
                .map(|(k, _)| k.to_string())
                .unwrap_or_else(|| format!("dim_{}", &Uuid::new_v4().simple().to_string()[..8])),
            name,
            weight: (weight.unwrap_or(fill) / total * 100.0).round().max(1.0) as f32,
            criteria,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DimensionScore {
    pub score: f32,
    #[serde(default)]
    pub note: String,
}

impl Default for DimensionScore {
    fn default() -> Self {
        Self {
            score: 0.0,
            note: "待考察".to_string(),
        }
    }
}

/// 维度 key → 评分。旧数据的五维对象可以直接按此读取
pub type Scores = BTreeMap<String, DimensionScore>;

/// 新候选人的空评分。保留旧五维的键，退回旧版本时仍能读取数据文件
pub fn default_scores() -> Scores {
    LEGACY_DIMENSIONS
        .iter()
        .map(|(key, _)| (key.to_string(), DimensionScore::default()))
        .collect()
}

pub fn dim_score(scores: &Scores, dim: &ScoreDimension) -> DimensionScore {
    scores.get(&dim.key).cloned().unwrap_or_default()
}

/// 按权重计算均分，待评维度不参与；没有可计分的维度时返回 None
pub fn weighted_avg(scores: &Scores, dims: &[ScoreDimension]) -> Option<f64> {
    let (mut sum, mut total) = (0.0, 0.0);
    for d in dims {
        let score = dim_score(scores, d).score as f64;
        let weight = d.weight as f64;
        if score > 0.05 && weight > 0.0 {
            sum += score * weight;
            total += weight;
        }
    }
    (total > 0.0).then(|| sum / total)
}

/// 分数的展示文本，未评显示「待评」
pub fn score_text(score: Option<f64>) -> String {
    match score {
        Some(s) if s > 0.05 => format!("{s:.1}"),
        _ => "待评".to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Utterance {
    pub id: String,
    pub role: String, // "interviewer" | "candidate"
    pub text: String,
    pub ts: String,
    pub audio_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedQuestion {
    pub category: String,
    pub question: String,
    pub why: String,
    #[serde(default)]
    pub watch_for: String,
    #[serde(default)]
    pub kind: String, // "deep_dive" | "blindspot" | ""
    pub asked: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RadarSignal {
    pub kind: String, // "ok" | "warn" | "danger"
    pub title: String,
    pub detail: String,
    /// 面试官对存疑项的处理结论："" 待核实 | "cleared" 已澄清 | "confirmed" 确认有问题
    #[serde(default)]
    pub resolution: String,
    /// 从前面轮次带过来的存疑，记录来源轮次
    #[serde(default)]
    pub from_round: String,
}

impl RadarSignal {
    pub fn resolution_label(&self) -> &'static str {
        match self.resolution.as_str() {
            "cleared" => "面试官已澄清",
            "confirmed" => "面试官确认有问题",
            _ => "",
        }
    }

    /// 是否为仍待核实的存疑。ASR 纠错也用 warn 级别，但不属于对候选人的疑问
    pub fn is_open_doubt(&self) -> bool {
        matches!(self.kind.as_str(), "warn" | "danger")
            && self.resolution.is_empty()
            && !self.title.starts_with("ASR 纠错")
    }

    /// 供提示词与纪要使用的单行文本，带上面试官的处理结论
    pub fn to_line(&self) -> String {
        let base = format!("- [{}] {}: {}", self.kind, self.title, self.detail);
        match self.resolution_label() {
            "" => base,
            label => format!("{base}（{label}）"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VetoCheck {
    pub name: String,
    pub status: String, // "pending" | "pass" | "fail"
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JjDimScore {
    pub name: String,
    pub score: f64,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreTrail {
    pub from_score: f64,
    pub to_score: f64,
    pub decision: String,
    pub decision_reason: String,
    #[serde(default)]
    pub cleared: Vec<String>,
    #[serde(default)]
    pub new_checks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub name: String,
    pub age: String,
    pub slot: String,
    pub mode_hint: String, // "online" | "offline"
    pub tier: String,
    pub role_tag: String,
    pub summary: String,
    pub verdict: String,
    pub focus_points: Vec<String>,
    pub scores: Scores,
    pub next_questions: Vec<SuggestedQuestion>,
    pub signals: Vec<RadarSignal>,
    pub utterances: Vec<Utterance>,
    pub resume_text: String,
    #[serde(default)]
    pub resume_pdf: String,
    #[serde(default)]
    pub progress_summary: String,
    #[serde(default)]
    pub final_report: String,
    #[serde(default)]
    pub last_audio_path: String,
    #[serde(default)]
    pub asked_questions: Vec<String>,
    #[serde(default)]
    pub covered_rubric_questions: Vec<String>,
    /// v2 口径红线必核项（不计入维度加权分，一票否决）
    #[serde(default)]
    pub veto_checks: Vec<VetoCheck>,
    /// jj-core 初筛匹配结果快照（供面后 interview-assess 重算）
    #[serde(default)]
    pub jj_assessment_json: Option<serde_json::Value>,
    /// 面前初筛分 → 面后终评分演变轨迹
    #[serde(default)]
    pub score_trail: Option<ScoreTrail>,
    /// 当前评分来源标注（如 "简历初评" / "实时分析 · agy" / "jj-core 初筛" / "jj-core 引擎重算" / "手动微调"）
    #[serde(default)]
    pub score_source: String,
    /// jj-core 返回的岗位专属动态维度评分（有值时右侧优先展示）
    #[serde(default)]
    pub jj_dim_scores: Vec<JjDimScore>,
    /// 简历初评基准分快照（面试中实时重计后保留对照，用于展示「初评 → 实时」涨跌）
    #[serde(default)]
    pub initial_scores: Option<Scores>,
    /// 当前轮次："first" | "second" | "final"，旧数据为空时按初面处理
    #[serde(default)]
    pub current_round: String,
    #[serde(default)]
    pub round_finished: bool,
    /// 当前轮次的人工结论："" 待定 | "pass" | "reject"
    #[serde(default)]
    pub round_conclusion: String,
    #[serde(default)]
    pub round_ended_at: String,
    /// 已归档的前面轮次，按时间先后排列
    #[serde(default)]
    pub rounds: Vec<InterviewRound>,
}

/// 已归档的一轮面试。正在进行的那一轮始终保存在 Candidate 自身的字段里
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterviewRound {
    pub key: String, // "first" | "second" | "final"
    #[serde(default)]
    pub ended_at: String,
    #[serde(default)]
    pub conclusion: String, // "" 待定 | "pass" | "reject"
    #[serde(default)]
    pub verdict: String,
    pub scores: Scores,
    /// 归档时的评分维度快照，之后调整岗位标准不影响这一轮；为空时按岗位当前维度
    #[serde(default)]
    pub dimensions: Vec<ScoreDimension>,
    #[serde(default)]
    pub initial_scores: Option<Scores>,
    #[serde(default)]
    pub score_source: String,
    #[serde(default)]
    pub score_trail: Option<ScoreTrail>,
    #[serde(default)]
    pub jj_dim_scores: Vec<JjDimScore>,
    #[serde(default)]
    pub veto_checks: Vec<VetoCheck>,
    #[serde(default)]
    pub next_questions: Vec<SuggestedQuestion>,
    #[serde(default)]
    pub signals: Vec<RadarSignal>,
    #[serde(default)]
    pub utterances: Vec<Utterance>,
    #[serde(default)]
    pub progress_summary: String,
    #[serde(default)]
    pub final_report: String,
    #[serde(default)]
    pub last_audio_path: String,
}

pub fn round_label(key: &str) -> &'static str {
    match key {
        "second" => "二面",
        "final" => "终面",
        _ => "初面",
    }
}

pub fn conclusion_label(conclusion: &str) -> &'static str {
    match conclusion {
        "pass" => "通过",
        "reject" => "不通过",
        _ => "待定",
    }
}

fn rubric_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("rubric.json"))
}

fn candidates_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("candidates.json"))
}

pub fn load_rubric() -> Result<Rubric, String> {
    Ok(read_json(&rubric_path()?)?.unwrap_or_default())
}

pub fn save_rubric(rubric: Rubric) -> Result<Rubric, String> {
    atomic_write_json(&rubric_path()?, &rubric)?;
    Ok(rubric)
}

pub fn demo_candidates() -> Vec<Candidate> {
    vec![
        Candidate {
            id: "demo-1".to_string(),
            name: "林知行".to_string(),
            age: "26岁".to_string(),
            slot: "14:00 线上".to_string(),
            mode_hint: "online".to_string(),
            tier: "A+".to_string(),
            role_tag: "高频 Agent 实战派".to_string(),
            summary: "3 年全栈开发经验，近期独立用 Claude Code + Rust/Vue 交付企业内部工具，需重点核查高并发排障深度与驻场意愿。".to_string(),
            verdict: "强烈推荐".to_string(),
            focus_points: vec![
                "AI 代码排坑真实案例".to_string(),
                "独立架构权衡".to_string(),
                "1–2月驻场接受度".to_string(),
            ],
            scores: Scores::from([
                ("tech_base".to_string(), DimensionScore { score: 8.5, note: "排障逻辑扎实".to_string() }),
                ("ai_leverage".to_string(), DimensionScore { score: 9.0, note: "深度自费实战".to_string() }),
                ("coachable".to_string(), DimensionScore { score: 8.0, note: "务实不硬编".to_string() }),
                ("grit".to_string(), DimensionScore { score: 8.5, note: "有驻场经验".to_string() }),
                ("fde_pm".to_string(), DimensionScore { score: 7.5, note: "待追问沟通".to_string() }),
            ]),
            next_questions: vec![
                SuggestedQuestion {
                    category: "FDE 潜质 · 客户沟通".to_string(),
                    question: "在银行现场封闭开发那次，客户临时改需求但工期不延，你当时怎么跟甲方和老板对齐的？".to_string(),
                    why: "验证真实沟通抗压能力与向上管理意识".to_string(),
                    watch_for: "绿旗：能讲清权衡方案与对齐过程｜红旗：一味甩锅甲方或空喊加班".to_string(),
                    kind: "deep_dive".to_string(),
                    asked: false,
                },
                SuggestedQuestion {
                    category: "专业抽检 · 工程底子".to_string(),
                    question: "你刚才说改了 WAL 模式和写队列，如果进程突然断电，队列里还没落盘的数据怎么保证不丢？".to_string(),
                    why: "排除背八股，确认真正踩过持久化的坑".to_string(),
                    watch_for: "绿旗：提到 fsync/事务日志/幂等重试｜红旗：含糊说框架会自动处理".to_string(),
                    kind: "blindspot".to_string(),
                    asked: false,
                },
            ],
            signals: vec![
                RadarSignal {
                    kind: "ok".to_string(),
                    title: "语气可信度高（原声校准）".to_string(),
                    detail: "回答驻场与排坑细节语速平稳，无停顿编造感。".to_string(),
                    ..Default::default()
                },
                RadarSignal {
                    kind: "warn".to_string(),
                    title: "待核实 · 简历夸大风险".to_string(),
                    detail: "「主导千人级系统重构」尚未展开，建议核实个人实际职责占比。".to_string(),
                    ..Default::default()
                },
            ],
            utterances: vec![
                Utterance {
                    id: "u1".to_string(),
                    role: "interviewer".to_string(),
                    text: "你平时用 Claude Code 或者 Cursor 比较多？大概每个月在 AI 工具上自己花多少钱，最近抓出过它什么隐蔽的坑？".to_string(),
                    ts: "14:06:12".to_string(),
                    audio_note: None,
                },
                Utterance {
                    id: "u2".to_string(),
                    role: "candidate".to_string(),
                    text: "我主力是 Claude Code 配 Cursor，每月大概自己花 100 多美金。上周做 SQLite 并发写入时，AI 默认帮我加了个全局互斥锁，结果把异步运行时阻塞死了，后来我查日志改成 WAL 模式加独立写队列才解决。".to_string(),
                    ts: "14:06:38".to_string(),
                    audio_note: Some("原声已校准 WAL".to_string()),
                },
                Utterance {
                    id: "u3".to_string(),
                    role: "interviewer".to_string(),
                    text: "如果接下来有个项目需要去客户现场驻场一两个月，配合客户一起救火和上线，你这边能接受吗？".to_string(),
                    ts: "14:07:15".to_string(),
                    audio_note: None,
                },
                Utterance {
                    id: "u4".to_string(),
                    role: "candidate".to_string(),
                    text: "可以的，之前在上一家也去过两次银行客户现场封闭开发，只要提前一周说一声安排好家里就行。".to_string(),
                    ts: "14:07:41".to_string(),
                    audio_note: None,
                },
            ],
            resume_text: "林知行 | 26岁 | 3年全栈开发经验（Rust / TypeScript / Vue / Python）...".to_string(),
            resume_pdf: String::new(),
            progress_summary: "AI 工具投入真实且有明确排坑案例，对短期驻场态度务实，建议继续深挖 FDE 客户沟通与系统边界。".to_string(),
            final_report: String::new(),
            last_audio_path: String::new(),
            asked_questions: vec![],
            covered_rubric_questions: vec![],
            veto_checks: vec![
                VetoCheck { name: "诚实不硬编（简历与口述一致）".to_string(), status: "pass".to_string(), note: "排坑细节自洽".to_string() },
                VetoCheck { name: "接受 1–2 个月客户现场驻场".to_string(), status: "pass".to_string(), note: "明确表示可接受".to_string() },
            ],
            jj_assessment_json: None,
            score_trail: None,
            score_source: "演示样例".to_string(),
            jj_dim_scores: vec![],
            initial_scores: None,
            current_round: String::new(),
            round_finished: false,
            round_conclusion: String::new(),
            round_ended_at: String::new(),
            rounds: vec![],
        },
        Candidate {
            id: "demo-2".to_string(),
            name: "陈思远".to_string(),
            age: "28岁".to_string(),
            slot: "15:30 线下".to_string(),
            mode_hint: "offline".to_string(),
            tier: "A-".to_string(),
            role_tag: "后端转全栈 · 扎实型".to_string(),
            summary: "5 年 Go/Java 后端经验，近期开始用 Cursor 补齐前端能力，抗压能力强。".to_string(),
            verdict: "重点推进".to_string(),
            focus_points: vec!["前端交付独立性".to_string(), "AI 提效真实深度".to_string()],
            scores: Scores::from([
                ("tech_base".to_string(), DimensionScore { score: 8.0, note: "后端基础稳".to_string() }),
                ("ai_leverage".to_string(), DimensionScore { score: 7.0, note: "刚起步用 Agent".to_string() }),
                ("coachable".to_string(), DimensionScore { score: 7.5, note: "沟通直接".to_string() }),
                ("grit".to_string(), DimensionScore { score: 8.0, note: "能扛上线压力".to_string() }),
                ("fde_pm".to_string(), DimensionScore { score: 7.0, note: "有跨团队协作".to_string() }),
            ]),
            next_questions: vec![SuggestedQuestion {
                category: "AI 真伪".to_string(),
                question: "你用 Cursor 写前端时，遇到样式错乱或状态同步 Bug 一般怎么让它修？".to_string(),
                why: "判断是否具备驾驭 AI 跨栈排障的能力".to_string(),
                watch_for: "绿旗：会给最小复现/截图/日志约束｜红旗：只会反复粘贴报错碰运气".to_string(),
                kind: "deep_dive".to_string(),
                asked: false,
            }],
            signals: vec![],
            utterances: vec![],
            resume_text: String::new(),
            resume_pdf: String::new(),
            progress_summary: String::new(),
            final_report: String::new(),
            last_audio_path: String::new(),
            asked_questions: vec![],
            covered_rubric_questions: vec![],
            veto_checks: vec![
                VetoCheck { name: "诚实不硬编（简历与口述一致）".to_string(), status: "pending".to_string(), note: String::new() },
                VetoCheck { name: "接受 1–2 个月客户现场驻场".to_string(), status: "pending".to_string(), note: String::new() },
            ],
            jj_assessment_json: None,
            score_trail: None,
            score_source: "演示样例".to_string(),
            jj_dim_scores: vec![],
            initial_scores: None,
            current_round: String::new(),
            round_finished: false,
            round_conclusion: String::new(),
            round_ended_at: String::new(),
            rounds: vec![],
        },
    ]
}

pub fn load_candidates() -> Result<Vec<Candidate>, String> {
    let path = candidates_path()?;
    if let Some(list) = read_json(&path)? {
        return Ok(list);
    }
    let initial = demo_candidates();
    atomic_write_json(&path, &initial)?;
    Ok(initial)
}

pub fn save_candidates(list: &[Candidate]) -> Result<(), String> {
    atomic_write_json(&candidates_path()?, &list)
}

/// 从本地简历文件（PDF / Word / Markdown）导入候选人
pub fn import_resume_pdf(file_path: &str) -> Result<Candidate, String> {
    let path = Path::new(file_path);
    if !path.is_file() {
        return Err("所选简历文件不存在".to_string());
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("新候选人")
        .to_string();

    let extracted = crate::doc_text::extract_resume_text(file_path)?;

    let cand = Candidate {
        id: format!("c-{}", &Uuid::new_v4().to_string()[..8]),
        name: stem.chars().take(24).collect(),
        age: String::new(),
        slot: Local::now().format("%m-%d %H:%M").to_string(),
        mode_hint: "online".to_string(),
        tier: "待解析".to_string(),
        role_tag: if extracted.is_empty() {
            "扫描件 · 待视觉解析".to_string()
        } else {
            "已导入 · 待解析".to_string()
        },
        summary: if extracted.is_empty() {
            "已导入 PDF（未检测到文本层，可在配置 AGY CLI 后一键视觉识别）。".to_string()
        } else {
            extracted.chars().take(120).collect()
        },
        verdict: "待面试".to_string(),
        focus_points: vec!["核查简历核心项目真实职责".to_string(), "考察 AI 工具使用深度".to_string()],
        scores: default_scores(),
        next_questions: vec![SuggestedQuestion {
            category: "开场抽检".to_string(),
            question: "挑一个你简历里最有成就感的项目，讲讲你在里面亲手解决的最难的一个问题。".to_string(),
            why: "快速建立技术基准线".to_string(),
            watch_for: "绿旗：能讲清个人职责与量化结果｜红旗：只谈团队背景不谈个人动作".to_string(),
            kind: "deep_dive".to_string(),
            asked: false,
        }],
        signals: vec![],
        utterances: vec![],
        resume_text: extracted,
        resume_pdf: file_path.to_string(),
        progress_summary: String::new(),
        final_report: String::new(),
        last_audio_path: String::new(),
        asked_questions: vec![],
        covered_rubric_questions: vec![],
        veto_checks: vec![],
        jj_assessment_json: None,
        score_trail: None,
        score_source: String::new(),
        jj_dim_scores: vec![],
        initial_scores: None,
        current_round: String::new(),
        round_finished: false,
        round_conclusion: String::new(),
        round_ended_at: String::new(),
        rounds: vec![],
    };

    let mut list = load_candidates()?;
    list.insert(0, cand.clone());
    save_candidates(&list)?;
    Ok(cand)
}

fn push_transcript_md(md: &mut String, name: &str, utterances: &[Utterance]) {
    if utterances.is_empty() {
        md.push_str("（暂无对话记录）\n");
    }
    for u in utterances {
        let role = if u.role == "interviewer" { "面试官" } else { name };
        md.push_str(&format!("- `[{}]` **{}**：{}\n", u.ts, role, u.text));
    }
}

pub fn export_candidate_markdown(cand: &Candidate, rubric: &Rubric) -> String {
    let dims = rubric.dims();
    let mut md = format!(
        "# 面试纪要：{}\n\n- **当前轮次**：{}\n- **场次**：{}\n- **初步评级**：{}（{}）\n- **当前定性**：{}（加权均分 {}）\n\n## 维度评分\n",
        cand.name,
        round_label(&cand.current_round),
        cand.slot,
        cand.tier,
        cand.role_tag,
        cand.verdict,
        score_text(weighted_avg(&cand.scores, &dims)),
    );
    for d in &dims {
        let s = dim_score(&cand.scores, d);
        md.push_str(&format!(
            "- {}（权重 {}）：{}（{}）\n",
            d.name,
            d.weight,
            score_text(Some(s.score as f64)),
            s.note
        ));
    }
    md.push_str("\n## 完整逐字稿\n");

    push_transcript_md(&mut md, &cand.name, &cand.utterances);
    for r in &cand.rounds {
        md.push_str(&format!(
            "\n## {}记录\n- **结论**：{}（{}）\n- **结束时间**：{}\n- **小结**：{}\n",
            round_label(&r.key),
            conclusion_label(&r.conclusion),
            r.verdict,
            r.ended_at,
            r.progress_summary
        ));
        if !r.signals.is_empty() {
            md.push_str("\n### 核验与存疑\n");
            for s in &r.signals {
                md.push_str(&s.to_line());
                md.push('\n');
            }
        }
        if !r.final_report.trim().is_empty() {
            md.push_str(&format!("\n### 终评报告\n{}\n", r.final_report));
        }
        md.push_str("\n### 逐字稿\n");
        push_transcript_md(&mut md, &cand.name, &r.utterances);
    }
    md
}

/// 快速新建空白候选人（无 PDF 简历时直接开面）
pub fn create_candidate(
    name: &str,
    age: &str,
    slot: &str,
    mode_hint: &str,
) -> Result<Candidate, String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("候选人姓名不能为空".to_string());
    }
    let cand = Candidate {
        id: format!("c-{}", &Uuid::new_v4().to_string()[..8]),
        name: clean_name.chars().take(24).collect(),
        age: age.trim().chars().take(16).collect(),
        slot: if slot.trim().is_empty() {
            Local::now().format("%m-%d %H:%M").to_string()
        } else {
            slot.trim().to_string()
        },
        mode_hint: if mode_hint == "offline" {
            "offline".to_string()
        } else {
            "online".to_string()
        },
        tier: "待评估".to_string(),
        role_tag: "待面试评估".to_string(),
        summary: "手动新建候选人，尚未上传简历。".to_string(),
        verdict: "待面试".to_string(),
        focus_points: vec!["核查核心项目真实职责".to_string(), "考察 AI 工具使用深度".to_string()],
        scores: default_scores(),
        next_questions: vec![SuggestedQuestion {
            category: "开场抽检".to_string(),
            question: "先简单介绍一下你最近一年做得最有成就感的一个项目，以及你在里面负责的核心部分。".to_string(),
            why: "快速建立技术基准线".to_string(),
            watch_for: "绿旗：能讲清个人职责与量化结果｜红旗：只谈团队背景不谈个人动作".to_string(),
            kind: "deep_dive".to_string(),
            asked: false,
        }],
        signals: vec![],
        utterances: vec![],
        resume_text: String::new(),
        resume_pdf: String::new(),
        progress_summary: String::new(),
        final_report: String::new(),
        last_audio_path: String::new(),
        asked_questions: vec![],
        covered_rubric_questions: vec![],
        veto_checks: vec![],
        jj_assessment_json: None,
        score_trail: None,
        score_source: String::new(),
        jj_dim_scores: vec![],
        initial_scores: None,
        current_round: String::new(),
        round_finished: false,
        round_conclusion: String::new(),
        round_ended_at: String::new(),
        rounds: vec![],
    };
    let mut list = load_candidates()?;
    list.insert(0, cand.clone());
    save_candidates(&list)?;
    Ok(cand)
}

/// 读取本地岗位文件（TXT / MD / JSON / PDF / Word）的文本内容
pub fn read_jd_file(file_path: &str) -> Result<String, String> {
    let path = Path::new(file_path);
    if !path.is_file() {
        return Err("所选岗位文件不存在".to_string());
    }
    crate::doc_text::extract_text(path)
}

/// 导出全部候选人横向对比汇总 Markdown
pub fn export_leaderboard_markdown(candidates: &[Candidate], rubric: &Rubric) -> String {
    let dims = rubric.dims();
    let cell = |s: &str| s.replace(['\n', '|'], " ");
    let names: String = dims.iter().map(|d| format!(" {} |", cell(&d.name))).collect();
    let mut md = format!(
        "# 候选人横向对比总榜\n\n- **目标岗位**：{}\n- **导出时间**：{}\n- **候选人数**：{}\n- **评分权重**：{}\n\n| 候选人 | 初评 |{} 加权均分 | 当前定性 | 一句话进度 |\n| --- | --- |{} --- | --- | --- |\n",
        rubric.role_title,
        Local::now().format("%Y-%m-%d %H:%M"),
        candidates.len(),
        dims.iter().map(|d| format!("{} {}", d.name, d.weight)).collect::<Vec<_>>().join("、"),
        names,
        " --- |".repeat(dims.len()),
    );
    for c in candidates {
        let scores: String = dims
            .iter()
            .map(|d| format!(" {} |", score_text(Some(dim_score(&c.scores, d).score as f64))))
            .collect();
        let note = cell(&c.progress_summary);
        md.push_str(&format!(
            "| {} | {} |{} **{}** | {} | {} |\n",
            c.name,
            c.tier,
            scores,
            score_text(weighted_avg(&c.scores, &dims)),
            c.verdict,
            if note.is_empty() { "—" } else { &note }
        ));
    }
    md
}

/// 岗位根节点：每个岗位拥有独立的 Rubric 标准与该岗位下的候选人/简历文件列表
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Position {
    pub id: String,
    pub title: String,
    pub created_at: String,
    #[serde(default = "default_true")]
    pub expanded: bool,
    pub rubric: Rubric,
    pub candidates: Vec<Candidate>,
    /// v2 口径红线必核项（不计分，一票否决）
    #[serde(default)]
    pub veto_rules: Vec<String>,
    /// 面试防雷栏：高频包装词与防雷提醒
    #[serde(default)]
    pub anti_fraud_buzzwords: Vec<String>,
    #[serde(default)]
    pub anti_fraud_alerts: Vec<String>,
    /// jj-core 返回的规范化 JDProfile（启用平台时自动透传）
    #[serde(default)]
    pub jj_profile_json: Option<serde_json::Value>,
}

fn default_true() -> bool {
    true
}

fn positions_path() -> Result<PathBuf, String> {
    Ok(app_data_dir()?.join("positions.json"))
}

/// 加载岗位树；首次升级时自动迁移旧版 rubric.json + candidates.json，不丢数据
pub fn load_positions() -> Result<Vec<Position>, String> {
    let path = positions_path()?;
    if let Some(list) = read_json::<Vec<Position>>(&path)? {
        if !list.is_empty() {
            daily_snapshot(&path, 7);
            return Ok(list);
        }
    }

    // 旧版文件损坏时直接报错，不能用演示数据代替
    let rubric = load_rubric()?;
    let candidates = load_candidates()?;
    let initial = vec![Position {
        id: "pos-default".to_string(),
        title: rubric.role_title.clone(),
        created_at: Local::now().format("%Y-%m-%d").to_string(),
        expanded: true,
        rubric,
        candidates,
        veto_rules: vec![
            "诚实不硬编（简历与口述一致）".to_string(),
            "接受 1–2 个月客户现场驻场".to_string(),
        ],
        anti_fraud_buzzwords: vec!["精通".to_string(), "主导架构".to_string(), "独立负责千人级".to_string()],
        anti_fraud_alerts: vec!["警惕只讲团队背景不讲个人具体动作与排坑细节".to_string()],
        jj_profile_json: None,
    }];
    atomic_write_json(&path, &initial)?;
    Ok(initial)
}

pub fn save_positions(positions: &[Position]) -> Result<(), String> {
    atomic_write_json(&positions_path()?, &positions)
}

pub fn create_position(title: Option<&str>, rubric: Option<Rubric>) -> Result<Position, String> {
    let mut r = rubric.unwrap_or_default();
    if let Some(t) = title.map(str::trim).filter(|s| !s.is_empty()) {
        r.role_title = t.to_string();
    }
    let pos = Position {
        id: format!("pos-{}", &Uuid::new_v4().to_string()[..8]),
        title: r.role_title.clone(),
        created_at: Local::now().format("%Y-%m-%d").to_string(),
        expanded: true,
        rubric: r,
        candidates: vec![],
        veto_rules: vec![],
        anti_fraud_buzzwords: vec![],
        anti_fraud_alerts: vec![],
        jj_profile_json: None,
    };
    let mut list = load_positions()?;
    list.insert(0, pos.clone());
    save_positions(&list)?;
    Ok(pos)
}

pub fn create_candidate_in_position(
    position_id: &str,
    name: &str,
    age: &str,
    slot: &str,
    mode_hint: &str,
) -> Result<Candidate, String> {
    let clean_name = name.trim();
    if clean_name.is_empty() {
        return Err("候选人姓名不能为空".to_string());
    }
    let cand = Candidate {
        id: format!("c-{}", &Uuid::new_v4().to_string()[..8]),
        name: clean_name.chars().take(24).collect(),
        age: age.trim().chars().take(16).collect(),
        slot: if slot.trim().is_empty() {
            Local::now().format("%m-%d %H:%M").to_string()
        } else {
            slot.trim().to_string()
        },
        mode_hint: if mode_hint == "offline" {
            "offline".to_string()
        } else {
            "online".to_string()
        },
        tier: "待评估".to_string(),
        role_tag: "待面试评估".to_string(),
        summary: "手动新建候选人，尚未上传简历。".to_string(),
        verdict: "待面试".to_string(),
        focus_points: vec![
            "核查核心项目真实职责".to_string(),
            "考察 AI 工具使用深度".to_string(),
        ],
        scores: default_scores(),
        next_questions: vec![SuggestedQuestion {
            category: "开场抽检".to_string(),
            question: "先简单介绍一下你最近一年做得最有成就感的一个项目，以及你在里面负责的核心部分。".to_string(),
            why: "快速建立技术基准线".to_string(),
            watch_for: "绿旗：能讲清个人职责与量化结果｜红旗：只谈团队背景不谈个人动作".to_string(),
            kind: "deep_dive".to_string(),
            asked: false,
        }],
        signals: vec![],
        utterances: vec![],
        resume_text: String::new(),
        resume_pdf: String::new(),
        progress_summary: String::new(),
        final_report: String::new(),
        last_audio_path: String::new(),
        asked_questions: vec![],
        covered_rubric_questions: vec![],
        veto_checks: vec![],
        jj_assessment_json: None,
        score_trail: None,
        score_source: String::new(),
        jj_dim_scores: vec![],
        initial_scores: None,
        current_round: String::new(),
        round_finished: false,
        round_conclusion: String::new(),
        round_ended_at: String::new(),
        rounds: vec![],
    };
    let mut list = load_positions()?;
    let target = list
        .iter_mut()
        .find(|p| p.id == position_id)
        .ok_or_else(|| "未找到目标岗位节点".to_string())?;
    target.expanded = true;
    target.candidates.insert(0, cand.clone());
    save_positions(&list)?;
    Ok(cand)
}

pub fn import_resume_pdf_to_position(
    position_id: &str,
    file_path: &str,
) -> Result<Candidate, String> {
    let path = Path::new(file_path);
    if !path.is_file() {
        return Err("所选简历文件不存在".to_string());
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("新候选人")
        .to_string();

    let extracted = crate::doc_text::extract_resume_text(file_path)?;

    let cand = Candidate {
        id: format!("c-{}", &Uuid::new_v4().to_string()[..8]),
        name: stem.chars().take(24).collect(),
        age: String::new(),
        slot: Local::now().format("%m-%d %H:%M").to_string(),
        mode_hint: "online".to_string(),
        tier: "待解析".to_string(),
        role_tag: if extracted.is_empty() {
            "扫描件 · 待视觉解析".to_string()
        } else {
            "已导入 · 待解析".to_string()
        },
        summary: if extracted.is_empty() {
            "已导入 PDF（未检测到文本层，可在配置 AGY CLI 后一键视觉识别）。".to_string()
        } else {
            extracted.chars().take(120).collect()
        },
        verdict: "待面试".to_string(),
        focus_points: vec![
            "核查简历核心项目真实职责".to_string(),
            "考察 AI 工具使用深度".to_string(),
        ],
        scores: default_scores(),
        next_questions: vec![SuggestedQuestion {
            category: "开场抽检".to_string(),
            question: "挑一个你简历里最有成就感的项目，讲讲你在里面亲手解决的最难的一个问题。".to_string(),
            why: "快速建立技术基准线".to_string(),
            watch_for: "绿旗：能讲清个人职责与量化结果｜红旗：只谈团队背景不谈个人动作".to_string(),
            kind: "deep_dive".to_string(),
            asked: false,
        }],
        signals: vec![],
        utterances: vec![],
        resume_text: extracted,
        resume_pdf: file_path.to_string(),
        progress_summary: String::new(),
        final_report: String::new(),
        last_audio_path: String::new(),
        asked_questions: vec![],
        covered_rubric_questions: vec![],
        veto_checks: vec![],
        jj_assessment_json: None,
        score_trail: None,
        score_source: String::new(),
        jj_dim_scores: vec![],
        initial_scores: None,
        current_round: String::new(),
        round_finished: false,
        round_conclusion: String::new(),
        round_ended_at: String::new(),
        rounds: vec![],
    };

    let mut list = load_positions()?;
    let target = list
        .iter_mut()
        .find(|p| p.id == position_id)
        .ok_or_else(|| "未找到目标岗位节点".to_string())?;
    target.expanded = true;
    target.candidates.insert(0, cand.clone());
    save_positions(&list)?;
    Ok(cand)
}

/// 为已有候选人补传或替换简历文件并重新提取正文
pub fn replace_candidate_pdf(
    position_id: &str,
    candidate_id: &str,
    file_path: &str,
) -> Result<Candidate, String> {
    let path = Path::new(file_path);
    if !path.is_file() {
        return Err("所选简历文件不存在".to_string());
    }
    let extracted = crate::doc_text::extract_resume_text(file_path)?;

    let mut list = load_positions()?;
    let pos = list
        .iter_mut()
        .find(|p| p.id == position_id)
        .ok_or_else(|| "未找到目标岗位".to_string())?;
    let cand = pos
        .candidates
        .iter_mut()
        .find(|c| c.id == candidate_id)
        .ok_or_else(|| "未找到目标候选人".to_string())?;
    cand.resume_pdf = file_path.to_string();
    if !extracted.is_empty() {
        cand.resume_text = extracted;
    }
    let updated = cand.clone();
    save_positions(&list)?;
    Ok(updated)
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportBatchResult {
    pub added: Vec<Candidate>,
    /// 未能导入的文件及原因，形如「文件名：原因」
    pub failed: Vec<String>,
}

/// 批量导入多份简历到指定岗位；单个文件失败不影响其他文件
pub fn import_resumes_batch(
    position_id: &str,
    file_paths: &[String],
) -> Result<ImportBatchResult, String> {
    let mut added = Vec::new();
    let mut failed = Vec::new();
    for fp in file_paths {
        match import_resume_pdf_to_position(position_id, fp) {
            Ok(c) => added.push(c),
            Err(e) => {
                let name = Path::new(fp)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| fp.clone());
                failed.push(format!("{name}：{e}"));
            }
        }
    }
    if added.is_empty() {
        return Err(if failed.is_empty() {
            "未选择任何简历文件".to_string()
        } else {
            failed.join("；")
        });
    }
    Ok(ImportBatchResult { added, failed })
}

/// 为指定候选人上传外部面试录音（支持 mp3/m4a/wav/aac/ogg/flac/mp4 等），自动用 ffmpeg 转码 24kbps MP3 归档
pub fn import_audio_for_candidate(
    position_id: &str,
    candidate_id: &str,
    file_path: &str,
) -> Result<String, String> {
    let src = Path::new(file_path);
    if !src.is_file() {
        return Err("所选录音文件不存在".to_string());
    }
    let audio_dir = app_data_dir()?.join("sessions").join("audio");
    std::fs::create_dir_all(&audio_dir).map_err(|e| format!("创建录音归档目录失败: {e}"))?;

    let stamp = Local::now().format("%Y%m%d_%H%M%S");
    let safe_cid: String = candidate_id
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .collect();

    let dest_path = if let Some(ffmpeg) = find_binary("ffmpeg") {
        let mp3_out = audio_dir.join(format!("{safe_cid}_upload_{stamp}.mp3"));
        let ok = Command::new(ffmpeg)
            .args([
                "-y",
                "-loglevel",
                "error",
                "-i",
                file_path,
                "-ac",
                "1",
                "-ar",
                "16000",
                "-b:a",
                "24k",
                &mp3_out.display().to_string(),
            ])
            .output()
            .map(|o| o.status.success() && mp3_out.is_file())
            .unwrap_or(false);
        if ok {
            mp3_out
        } else {
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("mp3");
            let fallback = audio_dir.join(format!("{safe_cid}_upload_{stamp}.{ext}"));
            std::fs::copy(src, &fallback).map_err(|e| format!("复制录音文件失败: {e}"))?;
            fallback
        }
    } else {
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("mp3");
        let fallback = audio_dir.join(format!("{safe_cid}_upload_{stamp}.{ext}"));
        std::fs::copy(src, &fallback).map_err(|e| format!("复制录音文件失败: {e}"))?;
        fallback
    };

    let dest_str = dest_path.display().to_string();
    let mut list = load_positions()?;
    let pos = list
        .iter_mut()
        .find(|p| p.id == position_id)
        .ok_or_else(|| "未找到目标岗位".to_string())?;
    let cand = pos
        .candidates
        .iter_mut()
        .find(|c| c.id == candidate_id)
        .ok_or_else(|| "未找到目标候选人".to_string())?;
    cand.last_audio_path = dest_str.clone();
    save_positions(&list)?;
    Ok(dest_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rubric_tolerates_missing_fields() {
        let r: Rubric =
            serde_json::from_str(r#"{"role_title":"销售","custom_questions":["问题1"]}"#).unwrap();
        assert_eq!(r.role_title, "销售");
        assert_eq!(r.key_traits, "");
    }

    #[test]
    fn candidate_without_round_fields_still_loads() {
        let mut v = serde_json::to_value(&demo_candidates()[0]).unwrap();
        let obj = v.as_object_mut().unwrap();
        for k in ["current_round", "round_finished", "round_conclusion", "round_ended_at", "rounds"] {
            obj.remove(k);
        }
        for s in obj["signals"].as_array_mut().unwrap() {
            let s = s.as_object_mut().unwrap();
            s.remove("resolution");
            s.remove("from_round");
        }
        let c: Candidate = serde_json::from_value(v).unwrap();
        assert_eq!(round_label(&c.current_round), "初面");
        assert!(c.rounds.is_empty());
        assert!(c.signals[1].is_open_doubt());
    }

    #[test]
    fn markdown_export_keeps_archived_rounds() {
        let mut c = demo_candidates()[0].clone();
        c.rounds = vec![InterviewRound {
            key: "first".to_string(),
            ended_at: "2026-12-22 15:00".to_string(),
            conclusion: "pass".to_string(),
            verdict: "重点推进".to_string(),
            scores: c.scores.clone(),
            dimensions: vec![],
            initial_scores: None,
            score_source: String::new(),
            score_trail: None,
            jj_dim_scores: vec![],
            veto_checks: vec![],
            next_questions: vec![],
            signals: vec![RadarSignal {
                kind: "warn".to_string(),
                title: "存疑 · 出差意愿".to_string(),
                detail: "说法前后不一".to_string(),
                resolution: "cleared".to_string(),
                ..Default::default()
            }],
            utterances: c.utterances.clone(),
            progress_summary: String::new(),
            final_report: String::new(),
            last_audio_path: String::new(),
        }];
        c.current_round = "second".to_string();
        c.utterances.clear();
        let md = export_candidate_markdown(&c, &Rubric::default());
        assert!(md.contains("**当前轮次**：二面"));
        assert!(md.contains("## 初面记录"));
        assert!(md.contains("说法前后不一（面试官已澄清）"));
        assert!(md.contains("两次银行客户现场"));
    }

    fn scores(items: &[(&str, f32)]) -> Scores {
        items
            .iter()
            .map(|(k, s)| (k.to_string(), DimensionScore { score: *s, note: String::new() }))
            .collect()
    }

    #[test]
    fn old_rubric_and_scores_load_as_default_dimensions() {
        let r: Rubric = serde_json::from_str(r#"{"role_title":"销售"}"#).unwrap();
        assert_eq!(r.dims(), default_dimensions());
        let s: Scores = serde_json::from_str(
            r#"{"tech_base":{"score":8,"note":"a"},"ai_leverage":{"score":0,"note":"待考察"},"coachable":{"score":8,"note":""},"grit":{"score":8,"note":""},"fde_pm":{"score":8,"note":""}}"#,
        )
        .unwrap();
        assert_eq!(weighted_avg(&s, &r.dims()), Some(8.0));
    }

    #[test]
    fn weighted_avg_skips_unrated_removed_and_zero_weight_dimensions() {
        let mut dims = default_dimensions();
        dims.truncate(3);
        dims[0].weight = 60.0;
        dims[1].weight = 0.0;
        // grit 不在岗位维度里，ai_leverage 权重为 0，都不影响均分
        let s = scores(&[("tech_base", 9.0), ("ai_leverage", 1.0), ("coachable", 5.0), ("grit", 1.0)]);
        assert_eq!(weighted_avg(&s, &dims), Some(8.0));
        assert_eq!(weighted_avg(&scores(&[("ai_leverage", 9.0)]), &dims), None);
    }

    #[test]
    fn build_dimensions_normalizes_weights_and_names() {
        let dims = build_dimensions(vec![
            ("客户沟通".to_string(), Some(0.6), "能讲清案例".to_string()),
            ("抗压吃苦".to_string(), Some(0.4), String::new()),
            ("客户沟通".to_string(), Some(0.9), String::new()),
            (" ".to_string(), None, String::new()),
        ]);
        assert_eq!(dims.len(), 2);
        assert_eq!((dims[0].weight, dims[1].weight), (60.0, 40.0));
        assert_eq!(dims[1].key, "grit");
        assert!(dims[0].key.starts_with("dim_"));
        let even = build_dimensions(vec![("甲".into(), None, String::new()), ("乙".into(), None, String::new())]);
        assert_eq!(even[0].weight, 50.0);
        assert!(build_dimensions(vec![]).is_empty());
    }

    #[test]
    fn markdown_exports_follow_position_dimensions() {
        let mut rubric = Rubric::default();
        rubric.dimensions.retain(|d| d.key != "ai_leverage");
        let mut c = demo_candidates()[0].clone();
        c.scores = scores(&[("tech_base", 8.0), ("coachable", 8.0), ("grit", 8.0), ("ai_leverage", 2.0)]);
        let md = export_candidate_markdown(&c, &rubric);
        assert!(md.contains("加权均分 8.0"));
        assert!(md.contains("FDE 潜质（权重 20）：待评"));
        assert!(!md.contains("AI 提效（"));
        let board = export_leaderboard_markdown(&[c], &rubric);
        assert!(board.contains("| 候选人 | 初评 | 专业底子 | 可塑性 | 抗压吃苦 | FDE 潜质 | 加权均分 |"));
        assert!(board.contains("| 8.0 | 8.0 | 8.0 | 待评 | **8.0** |"));
    }
}
