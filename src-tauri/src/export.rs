use crate::cli_detect::find_binary;
use crate::domain::{
    conclusion_label, dim_score, export_candidate_markdown, export_leaderboard_markdown, round_label,
    score_text, weighted_avg, Candidate, InterviewRound, JjDimScore, Position, RadarSignal, Rubric,
    ScoreDimension, ScoreTrail, Scores, Utterance, VetoCheck,
};
use chrono::Local;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

mod markdown;
mod results;
pub use results::export_position_results;
use results::{push_round, RoundEntry};

const BRAND: &str = "1E3A8A";

/// 共享文档中间模型：统一驱动 Markdown / Word (.docx) / PDF 渲染，防止内容漂移
struct DocModel {
    title: String,
    subtitle: String,
    /// 横向对比表列数多，用横版页面
    landscape: bool,
    blocks: Vec<DocBlock>,
}

struct ScoreRow {
    name: String,
    weight: f32,
    score: f64,
    note: String,
}

enum DocBlock {
    Heading(String),
    SubHeading(String),
    Paragraph(String),
    /// 关键数字与结论（名称，内容）
    Stats(Vec<(String, String)>),
    /// 维度评分，渲染为分数条
    Scores(Vec<ScoreRow>),
    /// 模型生成的终评报告原文
    Markdown(String),
    Bullets(Vec<String>),
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
        /// 是否给结论、级别类单元格着色
        badges: bool,
    },
}

/// 结论和级别对应的文字颜色；其他内容返回 None
fn tone(text: &str) -> Option<&'static str> {
    if text.chars().count() > 16 {
        return None;
    }
    if text.ends_with("不通过") || text.starts_with("一票否决") || text.starts_with("风险预警") {
        Some("B91C1C")
    } else if text.ends_with("通过") || text.starts_with("亮点") {
        Some("047857")
    } else if text.ends_with("待定") || text.starts_with("待核验") || text.starts_with("存疑") {
        Some("B45309")
    } else {
        None
    }
}

fn scores_block(scores: &Scores, dims: &[ScoreDimension]) -> DocBlock {
    DocBlock::Scores(
        dims.iter()
            .map(|d| {
                let s = dim_score(scores, d);
                ScoreRow { name: d.name.clone(), weight: d.weight, score: s.score as f64, note: s.note }
            })
            .collect(),
    )
}

fn veto_block(vetos: &[VetoCheck]) -> DocBlock {
    DocBlock::Table {
        headers: vec!["红线条目".to_string(), "核验结论".to_string(), "备注".to_string()],
        rows: vetos
            .iter()
            .map(|v| {
                let st = match v.status.as_str() {
                    "pass" => "通过",
                    "fail" => "一票否决/淘汰",
                    _ => "待核验",
                };
                vec![v.name.clone(), st.to_string(), v.note.clone()]
            })
            .collect(),
        badges: true,
    }
}

fn trail_block(trail: &ScoreTrail) -> DocBlock {
    let list = |v: &[String]| if v.is_empty() { "无".to_string() } else { v.join("；") };
    DocBlock::Bullets(vec![
        format!("分数变化：{:.1} → {:.1}", trail.from_score, trail.to_score),
        format!("最终决策：{}（{}）", trail.decision, trail.decision_reason),
        format!("已消除疑点：{}", list(&trail.cleared)),
        format!("新增核查项：{}", list(&trail.new_checks)),
    ])
}

/// Excel 多工作表模型
struct SheetData {
    name: String,
    headers: Vec<String>,
    rows: Vec<Vec<CellVal>>,
}

enum CellVal {
    Text(String),
    Num(f64),
}

/// 表格里的分数：未评写「待评」，避免被当成 0 分参与统计
fn score_cell(score: Option<f64>) -> CellVal {
    match score {
        Some(s) if s > 0.05 => CellVal::Num(s),
        _ => CellVal::Text(score_text(None)),
    }
}

/// 归档轮次用当时的维度快照，没有快照时用岗位当前维度
fn round_dims(r: &InterviewRound, rubric: &Rubric) -> Vec<ScoreDimension> {
    if r.dimensions.is_empty() {
        rubric.dims()
    } else {
        r.dimensions.clone()
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\r' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn html_escape(s: &str) -> String {
    xml_escape(s)
}

fn signal_level(s: &RadarSignal) -> String {
    let lv = match s.kind.as_str() {
        "ok" => "亮点/核实",
        "danger" => "风险预警",
        _ => "存疑/纠错",
    };
    match s.resolution_label() {
        "" => lv.to_string(),
        label => format!("{lv}（{label}）"),
    }
}

fn signals_block(signals: &[RadarSignal]) -> DocBlock {
    DocBlock::Table {
        headers: vec!["级别".to_string(), "核验条目".to_string(), "依据与说明".to_string()],
        rows: signals
            .iter()
            .map(|s| vec![signal_level(s), s.title.clone(), s.detail.clone()])
            .collect(),
        badges: true,
    }
}

fn transcript_block(name: &str, utterances: &[Utterance]) -> DocBlock {
    if utterances.is_empty() {
        return DocBlock::Paragraph("（暂无对话记录）".to_string());
    }
    DocBlock::Table {
        headers: vec!["时间".to_string(), "角色".to_string(), "对话内容".to_string(), "来源/校准".to_string()],
        rows: utterances
            .iter()
            .map(|u| {
                let role = if u.role == "interviewer" { "面试官" } else { name };
                vec![
                    u.ts.clone(),
                    role.to_string(),
                    u.text.clone(),
                    u.audio_note.clone().unwrap_or_default(),
                ]
            })
            .collect(),
        badges: false,
    }
}

fn build_candidate_doc(cand: &Candidate, rubric: &Rubric) -> DocModel {
    let current = RoundEntry::current(cand, rubric);
    let mut blocks = vec![
        DocBlock::Heading("基本信息".to_string()),
        DocBlock::Table {
            headers: vec!["项目".to_string(), "内容".to_string()],
            rows: vec![
                vec!["应聘岗位".to_string(), rubric.role_title.clone()],
                vec!["候选人姓名".to_string(), format!("{}（{}）", cand.name, cand.age)],
                vec!["当前轮次".to_string(), current.label.to_string()],
                vec!["面试场次".to_string(), cand.slot.clone()],
                vec!["简历初评".to_string(), format!("{} · {}", cand.tier, cand.role_tag)],
                vec!["简历摘要".to_string(), cand.summary.clone()],
            ],
            badges: false,
        },
        DocBlock::Heading(format!("{}综评", current.label)),
    ];
    push_round(&mut blocks, &current);
    for r in cand.rounds.iter().rev() {
        let entry = RoundEntry::archived(r, rubric);
        blocks.push(DocBlock::Heading(format!("{}综评", entry.label)));
        push_round(&mut blocks, &entry);
    }

    // 对话实录篇幅长，统一放在最后
    blocks.push(DocBlock::Heading(format!("附：{}对话实录", current.label)));
    blocks.push(transcript_block(&cand.name, &cand.utterances));
    for r in cand.rounds.iter().rev() {
        blocks.push(DocBlock::Heading(format!("附：{}对话实录", round_label(&r.key))));
        blocks.push(transcript_block(&cand.name, &r.utterances));
    }

    DocModel {
        title: format!("面试评估报告 · {}", cand.name),
        subtitle: format!(
            "岗位：{} ｜ 导出时间：{} ｜ M&J Group Interview Copilot",
            rubric.role_title,
            Local::now().format("%Y-%m-%d %H:%M")
        ),
        landscape: false,
        blocks,
    }
}

fn build_position_doc(pos: &Position) -> DocModel {
    let dims = pos.rubric.dims();
    let mut blocks = vec![
        DocBlock::Heading("一、岗位招聘标准（Rubric）".to_string()),
        DocBlock::Bullets(vec![
            format!("目标岗位：{}", pos.rubric.role_title),
            format!("培养定位：{}", pos.rubric.core_goal),
            format!("性格偏好：{}", pos.rubric.key_traits),
            format!("务实标准：{}", pos.rubric.pragmatic_bar),
            format!(
                "评分权重：{}",
                dims.iter().map(|d| format!("{} {}", d.name, d.weight)).collect::<Vec<_>>().join("、")
            ),
        ]),
        DocBlock::Heading(format!("二、候选人横向对比总榜（共 {} 人）", pos.candidates.len())),
        DocBlock::Table {
            headers: ["候选人", "初评"]
                .into_iter()
                .chain(dims.iter().map(|d| d.name.as_str()))
                .chain(["加权均分", "当前定性"])
                .map(str::to_string)
                .collect(),
            rows: pos
                .candidates
                .iter()
                .map(|c| {
                    let mut row = vec![c.name.clone(), c.tier.clone()];
                    row.extend(dims.iter().map(|d| score_text(Some(dim_score(&c.scores, d).score as f64))));
                    row.push(score_text(weighted_avg(&c.scores, &dims)));
                    row.push(c.verdict.clone());
                    row
                })
                .collect(),
            badges: false,
        },
        DocBlock::Heading("三、各候选人评估摘要".to_string()),
    ];

    for c in &pos.candidates {
        blocks.push(DocBlock::Paragraph(format!(
            "【{} · {} · 均分 {} · {}】{}",
            c.name,
            c.tier,
            score_text(weighted_avg(&c.scores, &dims)),
            c.verdict,
            if !c.progress_summary.is_empty() {
                &c.progress_summary
            } else {
                &c.summary
            }
        )));
    }

    DocModel {
        title: format!("岗位招聘横向汇报 · {}", pos.title),
        subtitle: format!(
            "候选人数：{} ｜ 导出时间：{} ｜ M&J Group Interview Copilot",
            pos.candidates.len(),
            Local::now().format("%Y-%m-%d %H:%M")
        ),
        landscape: true,
        blocks,
    }
}

#[derive(Clone)]
struct RunStyle {
    bold: bool,
    color: &'static str,
    /// 半磅
    size: u32,
}

impl Default for RunStyle {
    fn default() -> Self {
        RunStyle { bold: false, color: "0F172A", size: 21 }
    }
}

fn docx_run(text: &str, st: &RunStyle) -> String {
    if text.is_empty() {
        return String::new();
    }
    let body = text
        .split('\n')
        .map(|l| format!("<w:t xml:space=\"preserve\">{}</w:t>", xml_escape(l)))
        .collect::<Vec<_>>()
        .join("<w:br/>");
    format!(
        "<w:r><w:rPr>{}<w:color w:val=\"{}\"/><w:sz w:val=\"{}\"/></w:rPr>{body}</w:r>",
        if st.bold { "<w:b/>" } else { "" },
        st.color,
        st.size
    )
}

fn docx_para(ppr: &str, runs: &str) -> String {
    format!("<w:p><w:pPr>{ppr}</w:pPr>{runs}</w:p>")
}

fn docx_cell(runs: &str, fill: Option<&str>) -> String {
    let shade = fill
        .map(|f| format!("<w:tcPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{f}\"/></w:tcPr>"))
        .unwrap_or_default();
    format!("<w:tc>{shade}{}</w:tc>", docx_para("<w:spacing w:before=\"40\" w:after=\"40\"/>", runs))
}

/// 按每列最长的内容分配列宽比例，避免对话正文和时间占一样宽
fn col_weights<'a>(rows: impl Iterator<Item = &'a [String]>) -> Vec<usize> {
    let mut out = Vec::new();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if out.len() <= i {
                out.push(0);
            }
            out[i] = out[i].max((cell.lines().map(display_width).max().unwrap_or(0) + 4).clamp(8, 60));
        }
    }
    out
}

/// `weights` 为各列宽度比例，`header` 为空时不输出表头行；单元格由 docx_cell 生成
fn docx_table(weights: &[usize], header: &[String], rows: &[Vec<String>]) -> String {
    let total: usize = weights.iter().sum();
    if total == 0 {
        return String::new();
    }
    let mut out = String::from(
        "<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>\
        <w:top w:val=\"single\" w:sz=\"4\" w:color=\"CBD5E1\"/>\
        <w:left w:val=\"single\" w:sz=\"4\" w:color=\"CBD5E1\"/>\
        <w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"CBD5E1\"/>\
        <w:right w:val=\"single\" w:sz=\"4\" w:color=\"CBD5E1\"/>\
        <w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"E2E8F0\"/>\
        <w:insideV w:val=\"single\" w:sz=\"4\" w:color=\"E2E8F0\"/>\
        </w:tblBorders></w:tblPr><w:tblGrid>",
    );
    for w in weights {
        out.push_str(&format!("<w:gridCol w:w=\"{}\"/>", w * 10000 / total));
    }
    out.push_str("</w:tblGrid>");
    if !header.is_empty() {
        out.push_str(&format!(
            "<w:tr><w:trPr><w:cantSplit/><w:tblHeader/></w:trPr>{}</w:tr>",
            header.concat()
        ));
    }
    for row in rows {
        out.push_str(&format!("<w:tr><w:trPr><w:cantSplit/></w:trPr>{}</w:tr>", row.concat()));
    }
    out.push_str("</w:tbl><w:p/>");
    out
}

/// 纯 Rust 生成标准 Word (.docx) OOXML 文件
fn write_docx(doc: &DocModel, out_path: &Path) -> Result<(), String> {
    let style = |bold, color, size| RunStyle { bold, color, size };
    let head_cell = |h: &str| docx_cell(&docx_run(h, &style(true, "1E293B", 20)), Some("EEF2FF"));
    let mut body = docx_para("<w:pStyle w:val=\"Title\"/>", &docx_run(&doc.title, &style(true, "0F172A", 36)));
    body.push_str(&docx_para("", &docx_run(&doc.subtitle, &style(false, "64748B", 18))));

    for block in &doc.blocks {
        match block {
            DocBlock::Heading(h) => body.push_str(&docx_para(
                "<w:pStyle w:val=\"Heading1\"/><w:keepNext/><w:spacing w:before=\"280\" w:after=\"120\"/>",
                &docx_run(h, &style(true, BRAND, 28)),
            )),
            DocBlock::SubHeading(h) => body.push_str(&docx_para(
                "<w:pStyle w:val=\"Heading2\"/><w:keepNext/><w:spacing w:before=\"240\" w:after=\"100\"/>",
                &docx_run(h, &style(true, "0F172A", 25)),
            )),
            DocBlock::Paragraph(p) => body.push_str(&docx_para(
                "<w:spacing w:after=\"100\"/>",
                &docx_run(p, &RunStyle::default()),
            )),
            DocBlock::Bullets(items) => {
                for it in items {
                    body.push_str(&docx_para(
                        "<w:spacing w:after=\"60\"/><w:ind w:left=\"360\"/>",
                        &docx_run(&format!("• {it}"), &RunStyle::default()),
                    ));
                }
            }
            DocBlock::Stats(items) => {
                let cells: Vec<String> = items
                    .iter()
                    .map(|(k, v)| {
                        let label = docx_run(&format!("{k}\n"), &style(false, "64748B", 17));
                        let value = docx_run(v, &style(true, tone(v).unwrap_or("0F172A"), 24));
                        docx_cell(&format!("{label}{value}"), Some("F8FAFC"))
                    })
                    .collect();
                body.push_str(&docx_table(&vec![1; cells.len()], &[], &[cells]));
            }
            DocBlock::Scores(rows) => {
                let header: Vec<String> = ["维度", "权重", "得分（满分 10）", "评价依据"].map(head_cell).into();
                let rows: Vec<Vec<String>> = rows
                    .iter()
                    .map(|r| {
                        let filled = r.score.round().clamp(0.0, 10.0) as usize;
                        let bar = docx_run(&"■".repeat(filled), &style(false, "2563EB", 16))
                            + &docx_run(&"■".repeat(10 - filled), &style(false, "E2E8F0", 16));
                        let score = docx_run(&format!("{} ", score_text(Some(r.score))), &style(true, "0F172A", 20));
                        let text = |t: &str| docx_cell(&docx_run(t, &style(false, "0F172A", 20)), None);
                        vec![
                            text(&r.name),
                            text(&r.weight.to_string()),
                            docx_cell(&(score + &bar), None),
                            text(&r.note),
                        ]
                    })
                    .collect();
                body.push_str(&docx_table(&[16, 8, 30, 46], &header, &rows));
            }
            DocBlock::Markdown(md) => body.push_str(&markdown::to_docx(md)),
            DocBlock::Table { headers, rows, badges } => {
                let weights = col_weights(std::iter::once(headers.as_slice()).chain(rows.iter().map(Vec::as_slice)));
                let header: Vec<String> = headers.iter().map(|h| head_cell(h)).collect();
                let rows: Vec<Vec<String>> = rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| {
                                let t = if *badges { tone(cell) } else { None };
                                docx_cell(&docx_run(cell, &style(t.is_some(), t.unwrap_or("0F172A"), 20)), None)
                            })
                            .collect()
                    })
                    .collect();
                body.push_str(&docx_table(&weights, &header, &rows));
            }
        }
    }

    let page = if doc.landscape {
        "<w:pgSz w:w=\"16838\" w:h=\"11906\" w:orient=\"landscape\"/>"
    } else {
        "<w:pgSz w:w=\"11906\" w:h=\"16838\"/>"
    };
    let document_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:body>{body}<w:sectPr>{page}<w:pgMar w:top=\"1000\" w:right=\"900\" w:bottom=\"1000\" w:left=\"900\" \
        w:header=\"500\" w:footer=\"500\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
</Types>"#;

    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;

    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;

    let styles_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="PingFang SC" w:eastAsia="PingFang SC" w:hAnsi="PingFang SC"/></w:rPr></w:rPrDefault></w:docDefaults>
  <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style>
  <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
</w:styles>"#;

    let tmp = out_path.with_extension("docx.tmp");
    let file = File::create(&tmp).map_err(|e| format!("创建 Word 文件失败: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for (name, data) in [
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", rels.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/styles.xml", styles_xml.as_bytes()),
        ("word/document.xml", document_xml.as_bytes()),
    ] {
        zip.start_file(name, opts).map_err(|e| format!("写入 DOCX 失败: {e}"))?;
        zip.write_all(data).map_err(|e| format!("写入 DOCX 失败: {e}"))?;
    }
    zip.finish().map_err(|e| format!("封包 DOCX 失败: {e}"))?;
    fs::rename(&tmp, out_path).map_err(|e| format!("保存 DOCX 失败: {e}"))
}

/// 按中文占两格估算文本宽度，用来设置列宽
fn display_width(s: &str) -> usize {
    s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

fn col_letter(idx: usize) -> String {
    let mut n = idx + 1;
    let mut out = String::new();
    while n > 0 {
        let rem = (n - 1) % 26;
        out.insert(0, (b'A' + rem as u8) as char);
        n = (n - 1) / 26;
    }
    out
}

/// 纯 Rust 生成标准 Excel (.xlsx) 多 Sheet OOXML 工作簿
fn write_xlsx(sheets: &[SheetData], out_path: &Path) -> Result<(), String> {
    let mut ct_overrides = String::new();
    let mut wb_sheets = String::new();
    let mut wb_rels = String::new();

    for (i, sh) in sheets.iter().enumerate() {
        let idx = i + 1;
        ct_overrides.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{idx}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
        let clean_name: String = sh
            .name
            .chars()
            .filter(|c| !['\\', '/', '?', '*', '[', ']', ':'].contains(c))
            .take(30)
            .collect();
        wb_sheets.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{idx}\" r:id=\"rId{idx}\"/>",
            xml_escape(&clean_name)
        ));
        wb_rels.push_str(&format!(
            "<Relationship Id=\"rId{idx}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{idx}.xml\"/>"
        ));
    }

    let content_types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
        <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
        <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
        {ct_overrides}</Types>"
    );

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

    let workbook = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
        <sheets>{wb_sheets}</sheets></workbook>"
    );

    let workbook_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{wb_rels}\
        <Relationship Id=\"rIdStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
        </Relationships>"
    );

    // 样式 1 为表头，样式 2 为自动换行的正文，样式 3 为保留一位小数的分数
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <numFmts count="1"><numFmt numFmtId="164" formatCode="0.0"/></numFmts>
  <fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><color rgb="FF1E3A8A"/><name val="Calibri"/></font></fonts>
  <fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFEEF2FF"/></patternFill></fill></fills>
  <borders count="1"><border/></borders>
  <cellStyleXfs count="1"><xf/></cellStyleXfs>
  <cellXfs count="4">
    <xf/>
    <xf fontId="1" fillId="2" applyFont="1" applyFill="1" applyAlignment="1"><alignment vertical="center"/></xf>
    <xf applyAlignment="1"><alignment vertical="top" wrapText="1"/></xf>
    <xf numFmtId="164" applyNumberFormat="1" applyAlignment="1"><alignment horizontal="left" vertical="top"/></xf>
  </cellXfs>
</styleSheet>"#;

    let tmp = out_path.with_extension("xlsx.tmp");
    let file = File::create(&tmp).map_err(|e| format!("创建 Excel 文件失败: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for (name, data) in [
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
    ] {
        zip.start_file(name, opts).map_err(|e| format!("写入 XLSX 失败: {e}"))?;
        zip.write_all(data).map_err(|e| format!("写入 XLSX 失败: {e}"))?;
    }

    for (i, sh) in sheets.iter().enumerate() {
        let mut sheet_xml = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
            <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
            <sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>",
        );
        if !sh.headers.is_empty() {
            sheet_xml.push_str("<cols>");
            for (i, h) in sh.headers.iter().enumerate() {
                let widest = sh
                    .rows
                    .iter()
                    .filter_map(|r| match r.get(i) {
                        Some(CellVal::Text(t)) => t.lines().map(display_width).max(),
                        _ => None,
                    })
                    .chain([display_width(h)])
                    .max()
                    .unwrap_or(0);
                let n = i + 1;
                sheet_xml.push_str(&format!(
                    "<col min=\"{n}\" max=\"{n}\" width=\"{}\" customWidth=\"1\"/>",
                    (widest + 3).clamp(10, 70)
                ));
            }
            sheet_xml.push_str("</cols>");
        }
        sheet_xml.push_str("<sheetData>");
        // Header row (r=1)
        sheet_xml.push_str("<row r=\"1\">");
        for (c_idx, h) in sh.headers.iter().enumerate() {
            let cell_ref = format!("{}1", col_letter(c_idx));
            sheet_xml.push_str(&format!(
                "<c r=\"{cell_ref}\" s=\"1\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                xml_escape(h)
            ));
        }
        sheet_xml.push_str("</row>");

        for (r_idx, row) in sh.rows.iter().enumerate() {
            let r_num = r_idx + 2;
            sheet_xml.push_str(&format!("<row r=\"{r_num}\">"));
            for (c_idx, val) in row.iter().enumerate() {
                let cell_ref = format!("{}{r_num}", col_letter(c_idx));
                match val {
                    CellVal::Num(n) => {
                        sheet_xml.push_str(&format!("<c r=\"{cell_ref}\" s=\"3\"><v>{n:.2}</v></c>"));
                    }
                    CellVal::Text(t) => {
                        sheet_xml.push_str(&format!(
                            "<c r=\"{cell_ref}\" s=\"2\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                            xml_escape(t)
                        ));
                    }
                }
            }
            sheet_xml.push_str("</row>");
        }
        sheet_xml.push_str("</sheetData></worksheet>");

        let path_in_zip = format!("xl/worksheets/sheet{}.xml", i + 1);
        zip.start_file(path_in_zip, opts).map_err(|e| format!("写入工作表失败: {e}"))?;
        zip.write_all(sheet_xml.as_bytes()).map_err(|e| format!("写入工作表失败: {e}"))?;
    }

    zip.finish().map_err(|e| format!("封包 XLSX 失败: {e}"))?;
    fs::rename(&tmp, out_path).map_err(|e| format!("保存 XLSX 失败: {e}"))
}

fn find_headless_browser() -> Option<PathBuf> {
    let candidates = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
    ];
    for p in candidates {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    for bin in ["google-chrome", "chromium", "chromium-browser", "msedge"] {
        if let Some(found) = find_binary(bin) {
            return Some(found);
        }
    }
    None
}

const PDF_CSS: &str = "\
body{font-family:-apple-system,\"PingFang SC\",\"Microsoft YaHei\",\"Noto Sans SC\",sans-serif;color:#0f172a;font-size:12.5px;line-height:1.65;margin:0;-webkit-print-color-adjust:exact;print-color-adjust:exact;}\
h1{font-size:22px;line-height:1.35;margin:0 0 4px;}\
.sub{font-size:11px;color:#64748b;margin-bottom:16px;padding-bottom:10px;border-bottom:2px solid #2563eb;}\
h2{font-size:16px;color:#1e3a8a;margin:24px 0 10px;break-after:avoid;}\
h3{font-size:14px;margin:22px 0 8px;padding-top:12px;border-top:1px solid #cbd5e1;break-after:avoid;}\
p{margin:6px 0;}.pre{white-space:pre-wrap;}\
ul,ol{margin:6px 0 10px;padding-left:20px;}\
table{width:100%;border-collapse:collapse;margin:8px 0 14px;font-size:11.5px;}\
th,td{border:1px solid #dbe2ea;padding:6px 8px;text-align:left;vertical-align:top;overflow-wrap:break-word;}\
.few th{white-space:nowrap;min-width:3.6em;}\
th{background:#eef2ff;font-weight:600;color:#1e293b;}\
tr{break-inside:avoid;}\
.stats{display:flex;gap:8px;margin:8px 0 12px;break-inside:avoid;}\
.stats div{flex:1;padding:8px 12px;border-radius:8px;background:#f1f5f9;}\
.stats span{display:block;font-size:10.5px;color:#64748b;}\
.stats b{font-size:16px;line-height:1.45;}\
.score{display:grid;grid-template-columns:110px 130px 34px 1fr;gap:10px;align-items:center;padding:4px 0;break-inside:avoid;}\
.score small{color:#64748b;}\
.score i{display:block;height:7px;border-radius:9px;background:#e2e8f0;overflow:hidden;}\
.score i u{display:block;height:100%;border-radius:9px;background:#2563eb;}\
.scores{margin:8px 0 14px;}\
.report{margin:12px 0;padding:4px 16px 10px;border:1px solid #dbe2ea;border-radius:10px;box-decoration-break:clone;-webkit-box-decoration-break:clone;}\
.report h4{font-size:13.5px;color:#1e3a8a;margin:14px 0 4px;break-after:avoid;}\
.report h5{font-size:12.5px;margin:10px 0 2px;break-after:avoid;}\
.report blockquote{margin:6px 0;padding:4px 12px;border-radius:6px;background:#f1f5f9;}\
.report pre{white-space:pre-wrap;}";

fn render_html(doc: &DocModel) -> String {
    let toned = |text: &str, on: bool| match tone(text).filter(|_| on) {
        Some(c) => format!("<b style=\"color:#{c}\">{}</b>", html_escape(text)),
        None => html_escape(text),
    };
    let mut body = format!(
        "<h1>{}</h1><div class=\"sub\">{}</div>",
        html_escape(&doc.title),
        html_escape(&doc.subtitle)
    );
    for block in &doc.blocks {
        match block {
            DocBlock::Heading(h) => body.push_str(&format!("<h2>{}</h2>", html_escape(h))),
            DocBlock::SubHeading(h) => body.push_str(&format!("<h3>{}</h3>", html_escape(h))),
            DocBlock::Paragraph(p) => body.push_str(&format!("<p class=\"pre\">{}</p>", html_escape(p))),
            DocBlock::Bullets(items) => {
                let li: String = items.iter().map(|it| format!("<li>{}</li>", html_escape(it))).collect();
                body.push_str(&format!("<ul>{li}</ul>"));
            }
            DocBlock::Stats(items) => {
                let tiles: String = items
                    .iter()
                    .map(|(k, v)| {
                        format!(
                            "<div><span>{}</span><b style=\"color:#{}\">{}</b></div>",
                            html_escape(k),
                            tone(v).unwrap_or("0F172A"),
                            html_escape(v)
                        )
                    })
                    .collect();
                body.push_str(&format!("<div class=\"stats\">{tiles}</div>"));
            }
            DocBlock::Scores(rows) => {
                let rows: String = rows
                    .iter()
                    .map(|r| {
                        format!(
                            "<div class=\"score\"><span>{} <small>{}</small></span><i><u style=\"width:{:.0}%\"></u></i><b>{}</b><span>{}</span></div>",
                            html_escape(&r.name),
                            r.weight,
                            (r.score * 10.0).clamp(0.0, 100.0),
                            score_text(Some(r.score)),
                            html_escape(&r.note)
                        )
                    })
                    .collect();
                body.push_str(&format!("<div class=\"scores\">{rows}</div>"));
            }
            DocBlock::Markdown(md) => body.push_str(&markdown::to_html(md)),
            DocBlock::Table { headers, rows, badges } => {
                let head: String = headers.iter().map(|h| format!("<th>{}</th>", html_escape(h))).collect();
                let rows: String = rows
                    .iter()
                    .map(|row| {
                        let cells: String = row.iter().map(|c| format!("<td>{}</td>", toned(c, *badges))).collect();
                        format!("<tr>{cells}</tr>")
                    })
                    .collect();
                body.push_str(&format!(
                    "<table{}><thead><tr>{head}</tr></thead><tbody>{rows}</tbody></table>",
                    if headers.len() <= 6 { " class=\"few\"" } else { "" }
                ));
            }
        }
    }
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"UTF-8\"/><style>@page{{size:A4 {};margin:14mm;}}{PDF_CSS}</style></head><body>{body}</body></html>",
        if doc.landscape { "landscape" } else { "portrait" }
    )
}

/// 将共享文档模型渲染为 Markdown
fn render_md(doc: &DocModel) -> String {
    let cell = |s: &str| s.replace(['\n', '\r'], " ").replace('|', "\\|");
    let table = |headers: &[String], rows: &[Vec<String>]| {
        let line = |cells: &[String]| {
            format!("| {} |\n", cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | "))
        };
        let body: String = rows.iter().map(|r| line(r)).collect();
        format!("{}|{}\n{body}", line(headers), " --- |".repeat(headers.len()))
    };
    let list = |items: Vec<String>| items.iter().map(|i| format!("- {i}\n")).collect::<String>();
    let mut out = format!("# {}\n\n{}\n", doc.title, doc.subtitle);
    for block in &doc.blocks {
        out.push('\n');
        out.push_str(&match block {
            DocBlock::Heading(h) => format!("## {h}\n"),
            DocBlock::SubHeading(h) => format!("### {h}\n"),
            DocBlock::Paragraph(p) => format!("{p}\n"),
            DocBlock::Bullets(items) => list(items.clone()),
            DocBlock::Stats(items) => list(items.iter().map(|(k, v)| format!("**{k}**：{v}")).collect()),
            DocBlock::Scores(rows) => table(
                &["维度", "权重", "得分", "评价依据"].map(str::to_string),
                &rows
                    .iter()
                    .map(|r| vec![r.name.clone(), r.weight.to_string(), score_text(Some(r.score)), r.note.clone()])
                    .collect::<Vec<_>>(),
            ),
            DocBlock::Markdown(md) => format!("{}\n", markdown::demote(md, 4)),
            DocBlock::Table { headers, rows, .. } => table(headers, rows),
        });
    }
    out
}

/// 渲染为印刷级中文 HTML，调用本机 Chrome/Edge 无头打印成 PDF
fn write_pdf(doc: &DocModel, out_path: &Path) -> Result<(), String> {
    let browser = find_headless_browser().ok_or_else(|| {
        "未检测到 Chrome / Edge 浏览器用于渲染高质量中文 PDF，请改选 Word (.docx) 或安装 Chrome/Edge".to_string()
    })?;
    let full_html = render_html(doc);

    let tmp_html = std::env::temp_dir().join(format!("ic_pdf_{}.html", uuid::Uuid::new_v4()));
    fs::write(&tmp_html, full_html.as_bytes()).map_err(|e| format!("写入临时 HTML 失败: {e}"))?;
    let file_url = format!("file://{}", tmp_html.display());

    let out = Command::new(&browser)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-sandbox",
            "--no-pdf-header-footer",
            &format!("--print-to-pdf={}", out_path.display()),
            &file_url,
        ])
        .output();

    let _ = fs::remove_file(&tmp_html);
    match out {
        Ok(o) if o.status.success() && out_path.is_file() => Ok(()),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            Err(format!("PDF 渲染失败：{err}"))
        }
        Err(e) => Err(format!("启动 PDF 渲染器失败：{e}")),
    }
}

/// 导出单个候选人报告（支持 md / docx / xlsx / pdf）
pub fn export_candidate_file(
    cand: &Candidate,
    rubric: &Rubric,
    format: &str,
    out_path: &str,
) -> Result<(), String> {
    let path = Path::new(out_path);
    match format.to_lowercase().as_str() {
        "md" => {
            let base = export_candidate_markdown(cand, rubric);
            let content = if cand.final_report.trim().is_empty() {
                base
            } else {
                format!("{}\n\n---\n\n{}", cand.final_report, base)
            };
            fs::write(path, content.as_bytes()).map_err(|e| format!("写入 MD 失败: {e}"))
        }
        "docx" => {
            let doc = build_candidate_doc(cand, rubric);
            write_docx(&doc, path)
        }
        "pdf" => {
            let doc = build_candidate_doc(cand, rubric);
            write_pdf(&doc, path)
        }
        "xlsx" => {
            // 前面轮次在前，当前轮次在后
            let reports = cand
                .rounds
                .iter()
                .map(|r| (round_label(&r.key), r.final_report.as_str()))
                .chain([(round_label(&cand.current_round), cand.final_report.as_str())])
                .flat_map(|(label, report)| {
                    markdown::sections(report)
                        .into_iter()
                        .map(move |(t, b)| vec![CellVal::Text(label.to_string()), CellVal::Text(t), CellVal::Text(b)])
                })
                .collect();
            let rounds: Vec<(&str, &[RadarSignal], &[Utterance])> = cand
                .rounds
                .iter()
                .map(|r| (round_label(&r.key), r.signals.as_slice(), r.utterances.as_slice()))
                .chain(std::iter::once((
                    round_label(&cand.current_round),
                    cand.signals.as_slice(),
                    cand.utterances.as_slice(),
                )))
                .collect();
            let dims = rubric.dims();
            let sheets = vec![
                SheetData {
                    name: "维度评分与结论".to_string(),
                    headers: vec!["维度/项目".to_string(), "数值".to_string(), "说明".to_string()],
                    rows: [
                        vec![CellVal::Text("候选人".into()), CellVal::Text(cand.name.clone()), CellVal::Text(format!("{} · {}", cand.tier, cand.role_tag))],
                        vec![CellVal::Text("应聘岗位".into()), CellVal::Text(rubric.role_title.clone()), CellVal::Text(cand.slot.clone())],
                        vec![CellVal::Text("加权均分".into()), score_cell(weighted_avg(&cand.scores, &dims)), CellVal::Text(cand.verdict.clone())],
                    ]
                    .into_iter()
                    .chain(dims.iter().map(|d| {
                        let s = dim_score(&cand.scores, d);
                        vec![
                            CellVal::Text(format!("{}（权重 {}）", d.name, d.weight)),
                            score_cell(Some(s.score as f64)),
                            CellVal::Text(s.note),
                        ]
                    }))
                    .collect(),
                },
                SheetData {
                    name: "终评报告".to_string(),
                    headers: vec!["轮次".to_string(), "章节".to_string(), "内容".to_string()],
                    rows: reports,
                },
                SheetData {
                    name: "核验与原声校准".to_string(),
                    headers: vec!["轮次".to_string(), "级别".to_string(), "条目".to_string(), "详情".to_string()],
                    rows: rounds
                        .iter()
                        .flat_map(|(label, signals, _)| {
                            signals.iter().map(move |s| {
                                vec![
                                    CellVal::Text(label.to_string()),
                                    CellVal::Text(signal_level(s)),
                                    CellVal::Text(s.title.clone()),
                                    CellVal::Text(s.detail.clone()),
                                ]
                            })
                        })
                        .collect(),
                },
                SheetData {
                    name: "完整对话实录".to_string(),
                    headers: vec!["轮次".to_string(), "时间".to_string(), "角色".to_string(), "对话内容".to_string(), "来源/校准".to_string()],
                    rows: rounds
                        .iter()
                        .flat_map(|(label, _, utterances)| {
                            utterances.iter().map(move |u| {
                                let role = if u.role == "interviewer" { "面试官" } else { &cand.name };
                                vec![
                                    CellVal::Text(label.to_string()),
                                    CellVal::Text(u.ts.clone()),
                                    CellVal::Text(role.to_string()),
                                    CellVal::Text(u.text.clone()),
                                    CellVal::Text(u.audio_note.clone().unwrap_or_default()),
                                ]
                            })
                        })
                        .collect(),
                },
            ];
            write_xlsx(&sheets, path)
        }
        other => Err(format!("不支持的导出格式：{other}")),
    }
}

/// 导出整个岗位（横向总榜 + 岗位标准 + 核验汇总），支持 md / docx / xlsx / pdf
pub fn export_position_file(pos: &Position, format: &str, out_path: &str) -> Result<(), String> {
    let path = Path::new(out_path);
    match format.to_lowercase().as_str() {
        "md" => {
            let md = export_leaderboard_markdown(&pos.candidates, &pos.rubric);
            fs::write(path, md.as_bytes()).map_err(|e| format!("写入 MD 失败: {e}"))
        }
        "docx" => {
            let doc = build_position_doc(pos);
            write_docx(&doc, path)
        }
        "pdf" => {
            let doc = build_position_doc(pos);
            write_pdf(&doc, path)
        }
        "xlsx" => {
            let dims = pos.rubric.dims();
            let mut radar_rows = Vec::new();
            for c in &pos.candidates {
                for s in &c.signals {
                    radar_rows.push(vec![
                        CellVal::Text(c.name.clone()),
                        CellVal::Text(s.kind.clone()),
                        CellVal::Text(s.title.clone()),
                        CellVal::Text(s.detail.clone()),
                    ]);
                }
            }
            let sheets = vec![
                SheetData {
                    name: "候选人横向总榜".to_string(),
                    headers: ["候选人", "初评", "场次"]
                        .into_iter()
                        .chain(dims.iter().map(|d| d.name.as_str()))
                        .chain(["加权均分", "当前定性", "一句话进度"])
                        .map(str::to_string)
                        .collect(),
                    rows: pos
                        .candidates
                        .iter()
                        .map(|c| {
                            let mut row = vec![
                                CellVal::Text(c.name.clone()),
                                CellVal::Text(c.tier.clone()),
                                CellVal::Text(c.slot.clone()),
                            ];
                            row.extend(dims.iter().map(|d| score_cell(Some(dim_score(&c.scores, d).score as f64))));
                            row.push(score_cell(weighted_avg(&c.scores, &dims)));
                            row.push(CellVal::Text(c.verdict.clone()));
                            row.push(CellVal::Text(if !c.progress_summary.is_empty() {
                                c.progress_summary.clone()
                            } else {
                                c.summary.clone()
                            }));
                            row
                        })
                        .collect(),
                },
                SheetData {
                    name: "岗位标准Rubric".to_string(),
                    headers: vec!["字段".into(), "内容".into()],
                    rows: vec![
                        vec![CellVal::Text("目标岗位".into()), CellVal::Text(pos.rubric.role_title.clone())],
                        vec![CellVal::Text("培养定位".into()), CellVal::Text(pos.rubric.core_goal.clone())],
                        vec![CellVal::Text("性格偏好".into()), CellVal::Text(pos.rubric.key_traits.clone())],
                        vec![CellVal::Text("务实标准".into()), CellVal::Text(pos.rubric.pragmatic_bar.clone())],
                        vec![CellVal::Text("通用母题".into()), CellVal::Text(pos.rubric.custom_questions.join("\n"))],
                        vec![
                            CellVal::Text("评分维度".into()),
                            CellVal::Text(
                                dims.iter()
                                    .map(|d| format!("{}（权重 {}）{}", d.name, d.weight, d.criteria))
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            ),
                        ],
                    ],
                },
                SheetData {
                    name: "核验与原声雷达汇总".to_string(),
                    headers: vec!["候选人".into(), "级别".into(), "核验条目".into(), "依据与说明".into()],
                    rows: radar_rows,
                },
            ];
            write_xlsx(&sheets, path)
        }
        other => Err(format!("不支持的导出格式：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::demo_candidates;

    #[test]
    fn generates_valid_docx_and_xlsx_archives() {
        let rubric = Rubric::default();
        let pos = Position {
            id: "pos-test".to_string(),
            title: rubric.role_title.clone(),
            created_at: "2026-12-19".to_string(),
            expanded: true,
            rubric: rubric.clone(),
            candidates: demo_candidates(),
            veto_rules: vec![],
            anti_fraud_buzzwords: vec![],
            anti_fraud_alerts: vec![],
            jj_profile_json: None,
        };
        let dir = std::env::temp_dir();
        let docx_path = dir.join("ic_unit_test.docx");
        let xlsx_path = dir.join("ic_unit_test.xlsx");

        export_position_file(&pos, "docx", &docx_path.display().to_string()).unwrap();
        export_position_file(&pos, "xlsx", &xlsx_path.display().to_string()).unwrap();

        assert!(fs::metadata(&docx_path).unwrap().len() > 500);
        assert!(fs::metadata(&xlsx_path).unwrap().len() > 500);
        // 验证 ZIP 魔数 PK\x03\x04
        assert_eq!(&fs::read(&docx_path).unwrap()[0..2], b"PK");
        assert_eq!(&fs::read(&xlsx_path).unwrap()[0..2], b"PK");

        let _ = fs::remove_file(&docx_path);
        let _ = fs::remove_file(&xlsx_path);
    }
    #[test]
    fn candidate_report_renders_formatted_final_report() {
        let pos = results::tests::sample();
        let html = render_html(&build_candidate_doc(&pos.candidates[0], &pos.rubric));
        assert!(html.contains("<h2>二面综评</h2>") && html.contains("<h2>初面综评</h2>"));
        assert!(html.contains("<h4>1. 一句话结论与录用建议</h4>"));
        assert!(!html.contains("## ") && !html.contains("**"));
    }

    /// 人工核对版式用：IC_EXPORT_DIR=目录 cargo test export_samples -- --ignored
    #[test]
    #[ignore]
    fn export_samples() {
        let dir = PathBuf::from(std::env::var("IC_EXPORT_DIR").expect("请设置 IC_EXPORT_DIR"));
        let pos = results::tests::sample();
        for fmt in ["md", "docx", "xlsx", "pdf"] {
            let out = |name: &str| dir.join(format!("{name}.{fmt}")).display().to_string();
            export_candidate_file(&pos.candidates[0], &pos.rubric, fmt, &out("candidate")).unwrap();
            export_position_file(&pos, fmt, &out("leaderboard")).unwrap();
            export_position_results(&pos, "", fmt, &out("results")).unwrap();
            export_position_results(&pos, "second", fmt, &out("results-second")).unwrap();
        }
    }
}
