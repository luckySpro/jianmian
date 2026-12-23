//! 按岗位导出面试结果：每一轮（初面 / 二面 / 终面）单独成组
use super::*;
use crate::domain::{ScoreTrail, Scores, VetoCheck};

const ROUND_KEYS: [&str; 3] = ["first", "second", "final"];

/// 某一轮的结果；归档轮次与正在进行的轮次字段来源不同，在这里统一
pub(super) struct RoundEntry<'a> {
    pub label: &'static str,
    pub conclusion: &'a str,
    pub finished: bool,
    pub ended_at: &'a str,
    pub verdict: &'a str,
    pub scores: &'a Scores,
    pub dims: Vec<ScoreDimension>,
    pub trail: Option<&'a ScoreTrail>,
    pub jj_dims: &'a [JjDimScore],
    pub vetos: &'a [VetoCheck],
    pub signals: &'a [RadarSignal],
    pub summary: &'a str,
    pub report: &'a str,
}

impl<'a> RoundEntry<'a> {
    pub fn archived(r: &'a InterviewRound, rubric: &Rubric) -> Self {
        RoundEntry {
            label: round_label(&r.key),
            conclusion: &r.conclusion,
            finished: true,
            ended_at: &r.ended_at,
            verdict: &r.verdict,
            scores: &r.scores,
            dims: round_dims(r, rubric),
            trail: r.score_trail.as_ref(),
            jj_dims: &r.jj_dim_scores,
            vetos: &r.veto_checks,
            signals: &r.signals,
            summary: &r.progress_summary,
            report: &r.final_report,
        }
    }

    pub fn current(c: &'a Candidate, rubric: &Rubric) -> Self {
        RoundEntry {
            label: round_label(&c.current_round),
            conclusion: &c.round_conclusion,
            finished: c.round_finished,
            ended_at: &c.round_ended_at,
            verdict: &c.verdict,
            scores: &c.scores,
            dims: rubric.dims(),
            trail: c.score_trail.as_ref(),
            jj_dims: &c.jj_dim_scores,
            vetos: &c.veto_checks,
            signals: &c.signals,
            summary: &c.progress_summary,
            report: &c.final_report,
        }
    }

    pub fn avg(&self) -> Option<f64> {
        weighted_avg(self.scores, &self.dims)
    }

    /// 没有结束也没有给结论的轮次写「未结束」，和人工选的「待定」区分开
    pub fn status(&self) -> &'static str {
        if self.finished || !self.conclusion.is_empty() {
            conclusion_label(self.conclusion)
        } else {
            "未结束"
        }
    }

    fn open_doubts(&self) -> usize {
        self.signals.iter().filter(|s| s.is_open_doubt()).count()
    }

    /// 这一轮没有用到的维度写「—」，用到但没评的写「待评」
    fn dim_cell(&self, key: &str) -> CellVal {
        match self.dims.iter().find(|d| d.key == key) {
            Some(d) => score_cell(Some(dim_score(self.scores, d).score as f64)),
            None => CellVal::Text("—".to_string()),
        }
    }
}

/// 候选人在某一轮的结果，没有进行过则为 None；与前端 rounds.ts 的 roundEntry 保持一致
fn round_entry<'a>(c: &'a Candidate, key: &str, rubric: &Rubric) -> Option<RoundEntry<'a>> {
    if let Some(r) = c.rounds.iter().find(|r| r.key == key) {
        return Some(RoundEntry::archived(r, rubric));
    }
    let current = if c.current_round.is_empty() { "first" } else { &c.current_round };
    let started = !c.utterances.is_empty()
        || !c.last_audio_path.is_empty()
        || !c.final_report.is_empty()
        || c.round_finished
        || !c.round_conclusion.is_empty();
    (current == key && started).then(|| RoundEntry::current(c, rubric))
}

struct RoundGroup<'a> {
    label: &'static str,
    rows: Vec<(&'a Candidate, RoundEntry<'a>)>,
    /// 归档轮次用当时的维度，和岗位现在的维度可能不同，这里取并集（key, 名称）
    cols: Vec<(String, String)>,
}

impl RoundGroup<'_> {
    fn headers(&self) -> Vec<String> {
        ["候选人", "本轮结论", "加权均分"]
            .into_iter()
            .chain(self.cols.iter().map(|(_, name)| name.as_str()))
            .chain(["待核实存疑", "AI 定性"])
            .map(str::to_string)
            .collect()
    }

    fn table_rows(&self) -> Vec<Vec<CellVal>> {
        self.rows
            .iter()
            .map(|(c, e)| {
                let mut row = vec![
                    CellVal::Text(c.name.clone()),
                    CellVal::Text(e.status().to_string()),
                    score_cell(e.avg()),
                ];
                row.extend(self.cols.iter().map(|(key, _)| e.dim_cell(key)));
                row.push(match e.open_doubts() {
                    0 => CellVal::Text("无".to_string()),
                    n => CellVal::Text(format!("{n} 条")),
                });
                row.push(CellVal::Text(e.verdict.to_string()));
                row
            })
            .collect()
    }
}

fn collect<'a>(pos: &'a Position, round: &str) -> Vec<RoundGroup<'a>> {
    ROUND_KEYS
        .iter()
        .filter(|k| round.is_empty() || **k == round)
        .map(|key| {
            let mut rows: Vec<_> = pos
                .candidates
                .iter()
                .filter_map(|c| round_entry(c, key, &pos.rubric).map(|e| (c, e)))
                .collect();
            let rank = |e: &RoundEntry| e.avg().unwrap_or(-1.0);
            rows.sort_by(|a, b| rank(&b.1).total_cmp(&rank(&a.1)));
            let mut cols: Vec<(String, String)> = Vec::new();
            for d in rows.iter().flat_map(|(_, e)| &e.dims) {
                if !cols.iter().any(|(k, _)| *k == d.key) {
                    cols.push((d.key.clone(), d.name.clone()));
                }
            }
            RoundGroup { label: round_label(key), rows, cols }
        })
        .collect()
}

fn overview(pos: &Position) -> (Vec<String>, Vec<Vec<String>>) {
    let headers = std::iter::once("候选人")
        .chain(ROUND_KEYS.iter().map(|k| round_label(k)))
        .map(str::to_string)
        .collect();
    let rows = pos
        .candidates
        .iter()
        .map(|c| {
            let mut row = vec![c.name.clone()];
            row.extend(ROUND_KEYS.iter().map(|k| match round_entry(c, k, &pos.rubric) {
                Some(e) => format!("{} · {}", score_text(e.avg()), e.status()),
                None => "未进行".to_string(),
            }));
            row
        })
        .collect();
    (headers, rows)
}

/// 一轮的完整内容（不含对话实录），单人报告和岗位结果共用
pub(super) fn push_round(blocks: &mut Vec<DocBlock>, e: &RoundEntry) {
    let doubts = e.open_doubts();
    let mut stats = vec![
        ("本轮结论", e.status().to_string()),
        ("加权均分", score_text(e.avg())),
        ("AI 定性", if e.verdict.is_empty() { "暂无".to_string() } else { e.verdict.to_string() }),
        ("待核实存疑", if doubts == 0 { "无".to_string() } else { format!("{doubts} 条") }),
    ];
    if !e.ended_at.is_empty() {
        stats.push(("结束时间", e.ended_at.to_string()));
    }
    blocks.push(DocBlock::Stats(stats.into_iter().map(|(k, v)| (k.to_string(), v)).collect()));
    if !e.summary.trim().is_empty() {
        blocks.push(DocBlock::Paragraph(e.summary.trim().to_string()));
    }
    blocks.push(scores_block(e.scores, &e.dims));
    if !e.jj_dims.is_empty() {
        blocks.push(DocBlock::Table {
            headers: vec!["jj-core 评分项".to_string(), "得分".to_string(), "依据".to_string()],
            rows: e.jj_dims.iter().map(|d| vec![d.name.clone(), format!("{:.1}", d.score), d.note.clone()]).collect(),
            badges: false,
        });
    }
    if !e.vetos.is_empty() {
        blocks.push(veto_block(e.vetos));
    }
    if let Some(trail) = e.trail {
        blocks.push(trail_block(trail));
    }
    if !e.signals.is_empty() {
        blocks.push(signals_block(e.signals));
    }
    if !e.report.trim().is_empty() {
        blocks.push(DocBlock::Markdown(e.report.to_string()));
    }
}

fn build_doc(pos: &Position, round: &str) -> DocModel {
    let groups = collect(pos, round);
    let mut stats = Vec::new();
    for g in &groups {
        let passed = g.rows.iter().filter(|(_, e)| e.conclusion == "pass").count();
        stats.push((format!("{}（通过 / 参加）", g.label), format!("{passed} / {}", g.rows.len())));
    }
    let mut blocks = vec![DocBlock::Stats(stats)];
    if round.is_empty() {
        let (headers, rows) = overview(pos);
        blocks.push(DocBlock::Heading("各轮次总览".to_string()));
        blocks.push(DocBlock::Table { headers, rows, badges: true });
    }
    for g in groups.iter().filter(|g| !g.rows.is_empty()) {
        blocks.push(DocBlock::Heading(format!("{}结果（{} 人）", g.label, g.rows.len())));
        blocks.push(DocBlock::Table {
            headers: g.headers(),
            rows: g
                .table_rows()
                .into_iter()
                .map(|r| {
                    r.into_iter()
                        .map(|c| match c {
                            CellVal::Num(n) => format!("{n:.1}"),
                            CellVal::Text(t) => t,
                        })
                        .collect()
                })
                .collect(),
            badges: true,
        });
        for (c, e) in &g.rows {
            blocks.push(DocBlock::SubHeading(format!("{} · {}", c.name, g.label)));
            push_round(&mut blocks, e);
        }
    }
    DocModel {
        title: format!(
            "岗位面试结果 · {}{}",
            pos.title,
            if round.is_empty() { String::new() } else { format!(" · {}", round_label(round)) }
        ),
        subtitle: format!("导出时间：{} ｜ M&J Group Interview Copilot", Local::now().format("%Y-%m-%d %H:%M")),
        landscape: true,
        blocks,
    }
}

fn build_sheets(pos: &Position, round: &str) -> Vec<SheetData> {
    let text = |s: &str| CellVal::Text(s.to_string());
    let groups = collect(pos, round);
    let mut sheets = Vec::new();
    if round.is_empty() {
        let (headers, rows) = overview(pos);
        sheets.push(SheetData {
            name: "各轮次总览".to_string(),
            headers,
            rows: rows.into_iter().map(|r| r.into_iter().map(CellVal::Text).collect()).collect(),
        });
    }
    let (mut signals, mut reports) = (Vec::new(), Vec::new());
    for g in groups.iter().filter(|g| !g.rows.is_empty()) {
        let mut headers = g.headers();
        headers.extend(["结束时间".to_string(), "小结".to_string()]);
        let mut rows = g.table_rows();
        for (row, (c, e)) in rows.iter_mut().zip(&g.rows) {
            row.extend([text(e.ended_at), text(e.summary)]);
            for s in e.signals {
                signals.push(vec![
                    text(g.label),
                    text(&c.name),
                    CellVal::Text(signal_level(s)),
                    text(&s.title),
                    text(&s.detail),
                ]);
            }
            for (title, body) in markdown::sections(e.report) {
                reports.push(vec![text(g.label), text(&c.name), CellVal::Text(title), CellVal::Text(body)]);
            }
        }
        sheets.push(SheetData { name: format!("{}结果", g.label), headers, rows });
    }
    let head = |h: &[&str]| h.iter().map(|s| s.to_string()).collect();
    sheets.push(SheetData {
        name: "存疑与核验".to_string(),
        headers: head(&["轮次", "候选人", "级别", "条目", "依据与说明"]),
        rows: signals,
    });
    sheets.push(SheetData {
        name: "终评报告".to_string(),
        headers: head(&["轮次", "候选人", "章节", "内容"]),
        rows: reports,
    });
    sheets
}

/// 导出岗位面试结果；`round` 为空时包含全部轮次
pub fn export_position_results(pos: &Position, round: &str, format: &str, out_path: &str) -> Result<(), String> {
    if !round.is_empty() && !ROUND_KEYS.contains(&round) {
        return Err(format!("未知的面试轮次：{round}"));
    }
    if collect(pos, round).iter().all(|g| g.rows.is_empty()) {
        return Err("所选轮次还没有面试结果".to_string());
    }
    let path = Path::new(out_path);
    match format.to_lowercase().as_str() {
        "md" => fs::write(path, render_md(&build_doc(pos, round))).map_err(|e| format!("写入 MD 失败: {e}")),
        "docx" => write_docx(&build_doc(pos, round), path),
        "pdf" => write_pdf(&build_doc(pos, round), path),
        "xlsx" => write_xlsx(&build_sheets(pos, round), path),
        other => Err(format!("不支持的导出格式：{other}")),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::domain::{demo_candidates, DimensionScore};

    /// 甲：初面归档（用旧维度）+ 二面进行中；乙：只有初面且未结束；丙：没有面试
    pub fn sample() -> Position {
        let mut rubric = Rubric::default();
        let old_dims = rubric.dims();
        rubric.dimensions = old_dims.clone();
        rubric.dimensions[4] = ScoreDimension {
            key: "dim_client".to_string(),
            name: "客户沟通".to_string(),
            weight: 40.0,
            criteria: String::new(),
        };
        let demo = demo_candidates();
        let mut a = demo[0].clone();
        a.name = "候选人甲".to_string();
        a.scores = old_dims
            .iter()
            .map(|d| (d.key.clone(), DimensionScore { score: 7.0, note: "思路清楚".to_string() }))
            .collect();
        let report = "## 1. 一句话结论与录用建议\n**建议：**进入下一轮，等级 B+。\n\n## 2. 核心亮点\n- 性能排查讲得清楚\n- 主动说明薪资\n\n## 3. 疑点 / 风险核查\n1. 异地驻场意愿不明确\n\n## 4. 维度评分表\n| 维度 | 权重 | 得分 | 依据 |\n| --- | --- | --- | --- |\n| 专业底子 | 20 | 7.0 | 能讲到日志与回滚 |\n";
        a.rounds = vec![InterviewRound {
            key: "first".to_string(),
            ended_at: "2026-12-22 15:00".to_string(),
            conclusion: "pass".to_string(),
            verdict: "重点推进".to_string(),
            scores: a.scores.clone(),
            dimensions: old_dims,
            initial_scores: None,
            score_source: String::new(),
            score_trail: None,
            jj_dim_scores: vec![],
            veto_checks: vec![],
            next_questions: vec![],
            signals: a.signals.clone(),
            utterances: demo[0].utterances.clone(),
            progress_summary: "初面整体扎实".to_string(),
            final_report: report.to_string(),
            last_audio_path: String::new(),
        }];
        a.current_round = "second".to_string();
        a.final_report = report.replace("B+", "A-");
        a.round_finished = true;
        a.round_conclusion = "reject".to_string();
        let mut b = demo[0].clone();
        b.name = "候选人乙".to_string();
        b.rounds.clear();
        b.current_round = String::new();
        b.last_audio_path = "/tmp/a.mp3".to_string();
        let mut c = b.clone();
        c.name = "候选人丙".to_string();
        c.last_audio_path.clear();
        c.utterances.clear();
        Position {
            id: "pos-test".to_string(),
            title: "AI 全栈工程师".to_string(),
            created_at: "2026-12-19".to_string(),
            expanded: true,
            rubric,
            candidates: vec![a, b, c],
            veto_rules: vec![],
            anti_fraud_buzzwords: vec![],
            anti_fraud_alerts: vec![],
            jj_profile_json: None,
        }
    }

    #[test]
    fn groups_results_by_round_with_their_own_dimensions() {
        let pos = sample();
        let md = render_md(&build_doc(&pos, ""));
        assert!(md.contains("## 初面结果（2 人）"));
        assert!(md.contains("## 二面结果（1 人）"));
        assert!(!md.contains("## 终面结果"));
        assert!(md.contains("| 候选人甲 | 7.0 · 通过 |"));
        assert!(md.contains("· 未结束 | 未进行 | 未进行 |"));
        assert!(md.contains("| 候选人丙 | 未进行 | 未进行 | 未进行 |"));
        let groups = collect(&pos, "");
        let names = |i: usize| groups[i].cols.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>();
        // 初面里甲用归档时的维度，乙用岗位当前维度
        assert!(names(0).contains(&"FDE 潜质") && names(0).contains(&"客户沟通"));
        assert!(!names(1).contains(&"FDE 潜质"));
    }

    #[test]
    fn single_round_export_excludes_other_rounds() {
        let pos = sample();
        let md = render_md(&build_doc(&pos, "second"));
        assert!(md.contains("A-") && !md.contains("B+"));
        assert!(!md.contains("初面") && !md.contains("候选人乙"));
        let names: Vec<String> = build_sheets(&pos, "second").into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["二面结果", "存疑与核验", "终评报告"]);
    }

    #[test]
    fn rejects_rounds_without_results() {
        assert!(export_position_results(&sample(), "final", "md", "/dev/null").is_err());
        assert!(export_position_results(&sample(), "third", "md", "/dev/null").is_err());
    }
}
