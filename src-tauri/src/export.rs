use crate::cli_detect::find_binary;
use crate::domain::{
    conclusion_label, export_candidate_markdown, export_leaderboard_markdown, round_label, Candidate,
    FiveScores, Position, RadarSignal, Rubric, Utterance,
};
use chrono::Local;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

/// 共享文档中间模型：统一驱动 Markdown / Word (.docx) / PDF 渲染，防止内容漂移
struct DocModel {
    title: String,
    subtitle: String,
    blocks: Vec<DocBlock>,
}

enum DocBlock {
    Heading(String),
    Paragraph(String),
    Bullets(Vec<String>),
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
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

fn avg_score(c: &Candidate) -> f64 {
    avg_five(&c.scores)
}

fn avg_five(s: &FiveScores) -> f64 {
    let vals = [
        s.tech_base.score,
        s.ai_leverage.score,
        s.coachable.score,
        s.grit.score,
        s.fde_pm.score,
    ];
    let rated: Vec<f64> = vals.into_iter().filter(|&v| v > 0.05).map(|v| v as f64).collect();
    if rated.is_empty() {
        return 0.0;
    }
    rated.iter().sum::<f64>() / rated.len() as f64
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
    }
}

fn build_candidate_doc(cand: &Candidate, rubric: &Rubric) -> DocModel {
    let avg = avg_score(cand);
    let mut blocks = vec![
        DocBlock::Heading("一、基本信息与结论".to_string()),
        DocBlock::Table {
            headers: vec!["项目".to_string(), "内容".to_string()],
            rows: vec![
                vec!["应聘岗位".to_string(), rubric.role_title.clone()],
                vec!["候选人姓名".to_string(), format!("{}（{}）", cand.name, cand.age)],
                vec!["当前轮次".to_string(), round_label(&cand.current_round).to_string()],
                vec!["面试场次".to_string(), cand.slot.clone()],
                vec!["简历初评".to_string(), format!("{} · {}", cand.tier, cand.role_tag)],
                vec!["当前定性".to_string(), format!("{}（五维均分 {:.1} / 10）", cand.verdict, avg)],
                vec!["简历摘要".to_string(), cand.summary.clone()],
            ],
        },
        DocBlock::Heading("二、五维评分详情".to_string()),
        DocBlock::Table {
            headers: vec!["维度".to_string(), "得分 (满分10)".to_string(), "评价依据".to_string()],
            rows: vec![
                vec!["专业底子".to_string(), format!("{:.1}", cand.scores.tech_base.score), cand.scores.tech_base.note.clone()],
                vec!["AI 提效".to_string(), format!("{:.1}", cand.scores.ai_leverage.score), cand.scores.ai_leverage.note.clone()],
                vec!["可塑性".to_string(), format!("{:.1}", cand.scores.coachable.score), cand.scores.coachable.note.clone()],
                vec!["抗压吃苦".to_string(), format!("{:.1}", cand.scores.grit.score), cand.scores.grit.note.clone()],
                vec!["FDE 潜质".to_string(), format!("{:.1}", cand.scores.fde_pm.score), cand.scores.fde_pm.note.clone()],
            ],
        },
    ];

    if !cand.veto_checks.is_empty() {
        blocks.push(DocBlock::Heading("二（附）、红线必核项（v2 口径，不计入总分，一票否决）".to_string()));
        blocks.push(DocBlock::Table {
            headers: vec!["红线条目".to_string(), "核验结论".to_string(), "备注".to_string()],
            rows: cand
                .veto_checks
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
        });
    }

    if let Some(ref trail) = cand.score_trail {
        blocks.push(DocBlock::Heading("二（附）、面前初筛 → 面后引擎重算演变".to_string()));
        blocks.push(DocBlock::Bullets(vec![
            format!("分数变化：{:.1} → {:.1}", trail.from_score, trail.to_score),
            format!("最终决策：{}（{}）", trail.decision, trail.decision_reason),
            format!("已消除疑点：{}", if trail.cleared.is_empty() { "无".to_string() } else { trail.cleared.join("；") }),
            format!("新增核查项：{}", if trail.new_checks.is_empty() { "无".to_string() } else { trail.new_checks.join("；") }),
        ]));
    }

    if !cand.signals.is_empty() {
        blocks.push(DocBlock::Heading("三、原声对照复核与简历核验雷达".to_string()));
        blocks.push(signals_block(&cand.signals));
    }

    if !cand.final_report.trim().is_empty() {
        blocks.push(DocBlock::Heading("四、AI 结构化终评报告".to_string()));
        for line in cand.final_report.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                blocks.push(DocBlock::Paragraph(trimmed.to_string()));
            }
        }
    }

    blocks.push(DocBlock::Heading(format!("五、完整面试对话实录（{}）", round_label(&cand.current_round))));
    blocks.push(transcript_block(&cand.name, &cand.utterances));

    for r in &cand.rounds {
        blocks.push(DocBlock::Heading(format!("附：{}记录", round_label(&r.key))));
        blocks.push(DocBlock::Bullets(vec![
            format!("结论：{}（{}）", conclusion_label(&r.conclusion), r.verdict),
            format!("五维均分：{:.1}", avg_five(&r.scores)),
            format!("结束时间：{}", r.ended_at),
            format!("小结：{}", r.progress_summary),
        ]));
        if !r.signals.is_empty() {
            blocks.push(signals_block(&r.signals));
        }
        for line in r.final_report.lines().map(str::trim).filter(|l| !l.is_empty()) {
            blocks.push(DocBlock::Paragraph(line.to_string()));
        }
        blocks.push(transcript_block(&cand.name, &r.utterances));
    }

    DocModel {
        title: format!("面试评估报告 · {}", cand.name),
        subtitle: format!(
            "岗位：{} ｜ 导出时间：{} ｜ M&J Group Interview Copilot",
            rubric.role_title,
            Local::now().format("%Y-%m-%d %H:%M")
        ),
        blocks,
    }
}

fn build_position_doc(pos: &Position) -> DocModel {
    let mut blocks = vec![
        DocBlock::Heading("一、岗位招聘标准（Rubric）".to_string()),
        DocBlock::Bullets(vec![
            format!("目标岗位：{}", pos.rubric.role_title),
            format!("培养定位：{}", pos.rubric.core_goal),
            format!("性格偏好：{}", pos.rubric.key_traits),
            format!("务实标准：{}", pos.rubric.pragmatic_bar),
        ]),
        DocBlock::Heading(format!("二、候选人横向对比总榜（共 {} 人）", pos.candidates.len())),
        DocBlock::Table {
            headers: vec![
                "候选人".to_string(),
                "初评".to_string(),
                "专业".to_string(),
                "AI".to_string(),
                "可塑".to_string(),
                "抗压".to_string(),
                "FDE".to_string(),
                "均分".to_string(),
                "当前定性".to_string(),
            ],
            rows: pos
                .candidates
                .iter()
                .map(|c| {
                    vec![
                        c.name.clone(),
                        c.tier.clone(),
                        format!("{:.1}", c.scores.tech_base.score),
                        format!("{:.1}", c.scores.ai_leverage.score),
                        format!("{:.1}", c.scores.coachable.score),
                        format!("{:.1}", c.scores.grit.score),
                        format!("{:.1}", c.scores.fde_pm.score),
                        format!("{:.1}", avg_score(c)),
                        c.verdict.clone(),
                    ]
                })
                .collect(),
        },
        DocBlock::Heading("三、各候选人评估摘要".to_string()),
    ];

    for c in &pos.candidates {
        blocks.push(DocBlock::Paragraph(format!(
            "【{} · {} · 均分 {:.1} · {}】{}",
            c.name,
            c.tier,
            avg_score(c),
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
        blocks,
    }
}

/// 纯 Rust 生成标准 Word (.docx) OOXML 文件
fn write_docx(doc: &DocModel, out_path: &Path) -> Result<(), String> {
    let mut body = String::new();
    // 标题
    body.push_str(&format!(
        "<w:p><w:pPr><w:pStyle w:val=\"Title\"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val=\"36\"/></w:rPr><w:t>{}</w:t></w:r></w:p>",
        xml_escape(&doc.title)
    ));
    body.push_str(&format!(
        "<w:p><w:r><w:rPr><w:color w:val=\"64748B\"/><w:sz w:val=\"18\"/></w:rPr><w:t>{}</w:t></w:r></w:p>",
        xml_escape(&doc.subtitle)
    ));

    for block in &doc.blocks {
        match block {
            DocBlock::Heading(h) => {
                body.push_str(&format!(
                    "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/><w:spacing w:before=\"240\" w:after=\"120\"/></w:pPr><w:r><w:rPr><w:b/><w:color w:val=\"1E3A8A\"/><w:sz w:val=\"26\"/></w:rPr><w:t>{}</w:t></w:r></w:p>",
                    xml_escape(h)
                ));
            }
            DocBlock::Paragraph(p) => {
                body.push_str(&format!(
                    "<w:p><w:pPr><w:spacing w:after=\"100\"/></w:pPr><w:r><w:rPr><w:sz w:val=\"21\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                    xml_escape(p)
                ));
            }
            DocBlock::Bullets(items) => {
                for it in items {
                    body.push_str(&format!(
                        "<w:p><w:pPr><w:ind w:left=\"360\"/><w:spacing w:after=\"60\"/></w:pPr><w:r><w:rPr><w:sz w:val=\"21\"/></w:rPr><w:t xml:space=\"preserve\">• {}</w:t></w:r></w:p>",
                        xml_escape(it)
                    ));
                }
            }
            DocBlock::Table { headers, rows } => {
                body.push_str("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>\
                    <w:top w:val=\"single\" w:sz=\"4\" w:color=\"CBD5E1\"/>\
                    <w:left w:val=\"single\" w:sz=\"4\" w:color=\"CBD5E1\"/>\
                    <w:bottom w:val=\"single\" w:sz=\"4\" w:color=\"CBD5E1\"/>\
                    <w:right w:val=\"single\" w:sz=\"4\" w:color=\"CBD5E1\"/>\
                    <w:insideH w:val=\"single\" w:sz=\"4\" w:color=\"E2E8F0\"/>\
                    <w:insideV w:val=\"single\" w:sz=\"4\" w:color=\"E2E8F0\"/>\
                    </w:tblBorders></w:tblPr>");
                // 表头行
                body.push_str("<w:tr>");
                for h in headers {
                    body.push_str(&format!(
                        "<w:tc><w:tcPr><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"EEF2FF\"/></w:tcPr><w:p><w:r><w:rPr><w:b/><w:sz w:val=\"20\"/></w:rPr><w:t>{}</w:t></w:r></w:p></w:tc>",
                        xml_escape(h)
                    ));
                }
                body.push_str("</w:tr>");
                // 数据行
                for row in rows {
                    body.push_str("<w:tr>");
                    for cell in row {
                        body.push_str(&format!(
                            "<w:tc><w:p><w:r><w:rPr><w:sz w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p></w:tc>",
                            xml_escape(cell)
                        ));
                    }
                    body.push_str("</w:tr>");
                }
                body.push_str("</w:tbl><w:p/>");
            }
        }
    }

    let document_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:body>{body}<w:sectPr/></w:body></w:document>"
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
  <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
  <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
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
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{wb_rels}</Relationships>"
    );

    let tmp = out_path.with_extension("xlsx.tmp");
    let file = File::create(&tmp).map_err(|e| format!("创建 Excel 文件失败: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for (name, data) in [
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", workbook_rels.as_bytes()),
    ] {
        zip.start_file(name, opts).map_err(|e| format!("写入 XLSX 失败: {e}"))?;
        zip.write_all(data).map_err(|e| format!("写入 XLSX 失败: {e}"))?;
    }

    for (i, sh) in sheets.iter().enumerate() {
        let mut sheet_xml = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
            <worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>",
        );
        // Header row (r=1)
        sheet_xml.push_str("<row r=\"1\">");
        for (c_idx, h) in sh.headers.iter().enumerate() {
            let cell_ref = format!("{}1", col_letter(c_idx));
            sheet_xml.push_str(&format!(
                "<c r=\"{cell_ref}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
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
                        sheet_xml.push_str(&format!("<c r=\"{cell_ref}\"><v>{n:.2}</v></c>"));
                    }
                    CellVal::Text(t) => {
                        sheet_xml.push_str(&format!(
                            "<c r=\"{cell_ref}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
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

/// 将共享文档模型渲染为印刷级中文 HTML，调用本机 Chrome/Edge 无头打印成 PDF
fn write_pdf(doc: &DocModel, out_path: &Path) -> Result<(), String> {
    let browser = find_headless_browser().ok_or_else(|| {
        "未检测到 Chrome / Edge 浏览器用于渲染高质量中文 PDF，请改选 Word (.docx) 或安装 Chrome/Edge".to_string()
    })?;

    let mut body_html = format!(
        "<h1>{}</h1><div class=\"sub\">{}</div>",
        html_escape(&doc.title),
        html_escape(&doc.subtitle)
    );
    for block in &doc.blocks {
        match block {
            DocBlock::Heading(h) => body_html.push_str(&format!("<h2>{}</h2>", html_escape(h))),
            DocBlock::Paragraph(p) => body_html.push_str(&format!("<p>{}</p>", html_escape(p))),
            DocBlock::Bullets(items) => {
                body_html.push_str("<ul>");
                for it in items {
                    body_html.push_str(&format!("<li>{}</li>", html_escape(it)));
                }
                body_html.push_str("</ul>");
            }
            DocBlock::Table { headers, rows } => {
                body_html.push_str("<table><thead><tr>");
                for h in headers {
                    body_html.push_str(&format!("<th>{}</th>", html_escape(h)));
                }
                body_html.push_str("</tr></thead><tbody>");
                for row in rows {
                    body_html.push_str("<tr>");
                    for cell in row {
                        body_html.push_str(&format!("<td>{}</td>", html_escape(cell)));
                    }
                    body_html.push_str("</tr>");
                }
                body_html.push_str("</tbody></table>");
            }
        }
    }

    let full_html = format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"UTF-8\"/><style>\
        @page{{size:A4;margin:16mm 14mm;}}\
        body{{font-family:-apple-system,\"PingFang SC\",\"Microsoft YaHei\",\"Noto Sans SC\",sans-serif;color:#0f172a;font-size:12.5px;line-height:1.65;}}\
        h1{{font-size:21px;margin:0 0 4px;color:#0f172a;}}\
        .sub{{font-size:11px;color:#64748b;margin-bottom:18px;padding-bottom:10px;border-bottom:1px solid #cbd5e1;}}\
        h2{{font-size:14.5px;color:#1e3a8a;margin:18px 0 8px;page-break-after:avoid;}}\
        p{{margin:6px 0;white-space:pre-wrap;}}\
        ul{{margin:6px 0 12px 18px;padding:0;}}\
        table{{width:100%;border-collapse:collapse;margin:8px 0 14px;font-size:11.5px;}}\
        th,td{{border:1px solid #cbd5e1;padding:6px 8px;text-align:left;vertical-align:top;word-break:break-word;}}\
        th{{background:#eef2ff;font-weight:600;color:#1e293b;}}\
        tr{{page-break-inside:avoid;}}\
        </style></head><body>{body_html}</body></html>"
    );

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
            let base = export_candidate_markdown(cand);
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
            let sheets = vec![
                SheetData {
                    name: "五维评分与结论".to_string(),
                    headers: vec!["维度/项目".to_string(), "数值".to_string(), "说明".to_string()],
                    rows: vec![
                        vec![CellVal::Text("候选人".into()), CellVal::Text(cand.name.clone()), CellVal::Text(format!("{} · {}", cand.tier, cand.role_tag))],
                        vec![CellVal::Text("应聘岗位".into()), CellVal::Text(rubric.role_title.clone()), CellVal::Text(cand.slot.clone())],
                        vec![CellVal::Text("综合均分".into()), CellVal::Num(avg_score(cand)), CellVal::Text(cand.verdict.clone())],
                        vec![CellVal::Text("专业底子".into()), CellVal::Num(cand.scores.tech_base.score as f64), CellVal::Text(cand.scores.tech_base.note.clone())],
                        vec![CellVal::Text("AI 提效".into()), CellVal::Num(cand.scores.ai_leverage.score as f64), CellVal::Text(cand.scores.ai_leverage.note.clone())],
                        vec![CellVal::Text("可塑性".into()), CellVal::Num(cand.scores.coachable.score as f64), CellVal::Text(cand.scores.coachable.note.clone())],
                        vec![CellVal::Text("抗压吃苦".into()), CellVal::Num(cand.scores.grit.score as f64), CellVal::Text(cand.scores.grit.note.clone())],
                        vec![CellVal::Text("FDE 潜质".into()), CellVal::Num(cand.scores.fde_pm.score as f64), CellVal::Text(cand.scores.fde_pm.note.clone())],
                    ],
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
                    headers: vec![
                        "候选人".into(),
                        "初评".into(),
                        "场次".into(),
                        "专业底子".into(),
                        "AI提效".into(),
                        "可塑性".into(),
                        "抗压吃苦".into(),
                        "FDE潜质".into(),
                        "综合均分".into(),
                        "当前定性".into(),
                        "一句话进度".into(),
                    ],
                    rows: pos
                        .candidates
                        .iter()
                        .map(|c| {
                            vec![
                                CellVal::Text(c.name.clone()),
                                CellVal::Text(c.tier.clone()),
                                CellVal::Text(c.slot.clone()),
                                CellVal::Num(c.scores.tech_base.score as f64),
                                CellVal::Num(c.scores.ai_leverage.score as f64),
                                CellVal::Num(c.scores.coachable.score as f64),
                                CellVal::Num(c.scores.grit.score as f64),
                                CellVal::Num(c.scores.fde_pm.score as f64),
                                CellVal::Num(avg_score(c)),
                                CellVal::Text(c.verdict.clone()),
                                CellVal::Text(if !c.progress_summary.is_empty() {
                                    c.progress_summary.clone()
                                } else {
                                    c.summary.clone()
                                }),
                            ]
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
}
