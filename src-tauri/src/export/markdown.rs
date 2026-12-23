//! 终评报告的 Markdown → PDF（HTML）/ Word / 纯文本。报告来自模型，其中的 HTML、链接和图片一律不执行、不加载
use super::{col_weights, docx_cell, docx_para, docx_run, docx_table, RunStyle, BRAND};
use pulldown_cmark::{html, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// 模型偶尔会把整份报告包在 ```markdown 里
fn unfence(md: &str) -> &str {
    let t = md.trim();
    let Some((first, rest)) = t.split_once('\n') else { return t };
    if !matches!(first.trim(), "```" | "```markdown" | "```md") {
        return t;
    }
    rest.strip_suffix("```").map(str::trim).unwrap_or(t)
}

fn is_punct(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

/// 「**亮点：**内容」这类中文写法按 CommonMark 规则不算加粗，在标记外侧补一个空格。与前端 markdown.ts 保持一致
fn fix_cjk_bold(md: &str) -> String {
    md.lines()
        .map(|line| {
            let parts: Vec<&str> = line.split("**").collect();
            if parts.len() < 3 || parts.len() & 1 == 0 {
                return line.to_string();
            }
            let mut out = parts[0].to_string();
            for pair in parts[1..].chunks(2) {
                let (bold, after) = (pair[0], pair[1]);
                if bold.starts_with(is_punct) && out.ends_with(char::is_alphanumeric) {
                    out.push(' ');
                }
                out.push_str(&format!("**{bold}**"));
                if bold.ends_with(is_punct) && after.starts_with(char::is_alphanumeric) {
                    out.push(' ');
                }
                out.push_str(after);
            }
            out
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn events(md: &str) -> Vec<Event<'static>> {
    let src = fix_cjk_bold(unfence(md));
    let mut out: Vec<Event<'static>> = Vec::new();
    for ev in Parser::new_ext(&src, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        out.push(match ev {
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) | Event::End(TagEnd::Link | TagEnd::Image) => continue,
            Event::Html(h) | Event::InlineHtml(h) => match h.trim().to_lowercase().as_str() {
                "<br>" | "<br/>" | "<br />" => Event::HardBreak,
                _ => Event::Text(h.into_string().into()),
            },
            ev => ev.into_static(),
        });
    }
    out
}

/// 只出现一次的最高级标题是报告标题，章节在它下面一级。与前端 markdown.ts 保持一致
fn section_level(evs: &[Event]) -> HeadingLevel {
    let levels: Vec<HeadingLevel> = evs
        .iter()
        .filter_map(|e| match e {
            Event::Start(Tag::Heading { level, .. }) => Some(*level),
            _ => None,
        })
        .collect();
    let mut sorted = levels.clone();
    sorted.sort();
    sorted.dedup();
    let repeated = sorted.iter().find(|l| levels.iter().filter(|x| x == l).count() > 1);
    repeated.or(sorted.first()).copied().unwrap_or(HeadingLevel::H6)
}

pub fn to_html(md: &str) -> String {
    let mut evs = events(md);
    let split = section_level(&evs);
    let map = |l: HeadingLevel| if l <= split { HeadingLevel::H4 } else { HeadingLevel::H5 };
    for ev in &mut evs {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => *level = map(*level),
            Event::End(TagEnd::Heading(level)) => *level = map(*level),
            _ => {}
        }
    }
    let mut out = String::from("<div class=\"report\">");
    html::push_html(&mut out, evs.into_iter());
    out.push_str("</div>");
    out
}

pub fn to_docx(md: &str) -> String {
    let evs = events(md);
    let split = section_level(&evs);
    let mut out = String::new();
    let mut runs = String::new();
    let mut style = RunStyle::default();
    // 每层列表的下一个序号，None 为无序列表
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut marker = String::new();
    let (mut header, mut rows, mut row): (Vec<String>, Vec<Vec<String>>, Vec<String>) = Default::default();
    // 单元格的纯文本，用来分配列宽
    let (mut texts, mut cell_text): (Vec<Vec<String>>, String) = Default::default();

    fn flush(out: &mut String, runs: &mut String, marker: &mut String, depth: usize) {
        if runs.is_empty() {
            return;
        }
        let mut body = docx_run(&std::mem::take(marker), &RunStyle::default());
        body.push_str(&std::mem::take(runs));
        let indent = depth * 360;
        out.push_str(&docx_para(
            &format!("<w:spacing w:after=\"80\" w:line=\"320\" w:lineRule=\"auto\"/><w:ind w:left=\"{indent}\"/>"),
            &body,
        ));
    }

    for ev in evs {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut out, &mut runs, &mut marker, lists.len());
                style.bold = true;
                if level <= split {
                    style.color = BRAND;
                    style.size = 23;
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                out.push_str(&docx_para(
                    "<w:keepNext/><w:spacing w:before=\"200\" w:after=\"80\"/>",
                    &std::mem::take(&mut runs),
                ));
                style = RunStyle::default();
            }
            Event::Start(Tag::Strong) => style.bold = true,
            Event::End(TagEnd::Strong) => style.bold = false,
            Event::Start(Tag::List(start)) => {
                flush(&mut out, &mut runs, &mut marker, lists.len());
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "• ".to_string(),
                };
            }
            Event::End(TagEnd::Item | TagEnd::Paragraph | TagEnd::CodeBlock) => {
                flush(&mut out, &mut runs, &mut marker, lists.len())
            }
            Event::Start(Tag::TableHead | Tag::TableRow) => {
                style.bold = matches!(ev, Event::Start(Tag::TableHead));
                texts.push(Vec::new());
            }
            Event::Start(Tag::TableCell) => cell_text.clear(),
            Event::End(TagEnd::TableHead) => {
                style.bold = false;
                header = std::mem::take(&mut row);
            }
            Event::End(TagEnd::TableCell) => {
                row.push(std::mem::take(&mut runs));
                if let Some(t) = texts.last_mut() {
                    t.push(std::mem::take(&mut cell_text));
                }
            }
            Event::End(TagEnd::TableRow) => rows.push(std::mem::take(&mut row)),
            Event::End(TagEnd::Table) => {
                let head: Vec<String> = header.drain(..).map(|c| docx_cell(&c, Some("EEF2FF"))).collect();
                let body: Vec<Vec<String>> = rows
                    .drain(..)
                    .map(|r| r.iter().map(|c| docx_cell(c, None)).collect())
                    .collect();
                let weights = col_weights(texts.iter().map(Vec::as_slice));
                out.push_str(&docx_table(&weights, &head, &body));
                texts.clear();
            }
            Event::Text(t) | Event::Code(t) => {
                runs.push_str(&docx_run(&t, &style));
                cell_text.push_str(&t);
            }
            Event::SoftBreak | Event::HardBreak => runs.push_str(&docx_run("\n", &style)),
            _ => {}
        }
    }
    flush(&mut out, &mut runs, &mut marker, 0);
    out
}

/// 按章节拆成（标题，纯文本），供 Excel 使用
pub fn sections(md: &str) -> Vec<(String, String)> {
    let evs = events(md);
    let split = section_level(&evs);
    let mut out: Vec<(String, String)> = vec![Default::default()];
    let mut in_title = false;
    for ev in evs {
        match ev {
            Event::Start(Tag::Heading { level, .. }) if level <= split => {
                out.push(Default::default());
                in_title = true;
            }
            Event::End(TagEnd::Heading(_)) if in_title => in_title = false,
            Event::Text(t) | Event::Code(t) => {
                if let Some(last) = out.last_mut() {
                    if in_title { last.0.push_str(&t) } else { last.1.push_str(&t) }
                }
            }
            other => {
                let sep = match other {
                    Event::Start(Tag::Item) => "• ",
                    Event::End(TagEnd::TableCell) => " | ",
                    Event::SoftBreak
                    | Event::HardBreak
                    | Event::Start(Tag::List(_))
                    | Event::End(
                        TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_) | TagEnd::TableHead | TagEnd::TableRow,
                    ) => "\n",
                    _ => continue,
                };
                if let Some(last) = out.last_mut() {
                    if sep != "\n" || !(last.1.is_empty() || last.1.ends_with('\n')) {
                        last.1.push_str(sep);
                    }
                }
            }
        }
    }
    out.into_iter()
        .map(|(t, b)| {
            let body: Vec<&str> = b.lines().map(|l| l.trim_end_matches([' ', '|'])).collect();
            (t.trim().to_string(), body.join("\n").trim().to_string())
        })
        .filter(|(t, b)| !t.is_empty() || !b.is_empty())
        .collect()
}

/// 嵌入更大的 Markdown 文档时把标题整体降级，使最高一级标题落在 `top` 级
pub fn demote(md: &str, top: usize) -> String {
    let src = unfence(md);
    let depth = |l: &str| {
        let n = l.chars().take_while(|c| *c == '#').count();
        ((1..=6).contains(&n) && l[n..].starts_with(' ')).then_some(n)
    };
    let mut fenced = false;
    let lines: Vec<(&str, Option<usize>)> = src
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("```") {
                fenced = !fenced;
            }
            (l, if fenced { None } else { depth(l) })
        })
        .collect();
    let min = lines.iter().filter_map(|(_, d)| *d).min().unwrap_or(top);
    lines
        .into_iter()
        .map(|(l, d)| match d {
            Some(n) => format!("{}{}", "#".repeat((n + top).saturating_sub(min).clamp(1, 6)), &l[n..]),
            None => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "```markdown\n# 面评纪要\n## 1. 结论\n**建议：**进入二面 <img src=x onerror=alert(1)>\n## 2. 评分\n| 维度 | 得分 |\n| --- | --- |\n| 专业底子 | 7.5 |\n\n- 甲\n  - 乙\n```";

    #[test]
    fn html_is_formatted_and_inert() {
        let h = to_html(REPORT);
        assert!(h.contains("<h4>1. 结论</h4>"));
        assert!(h.contains("<strong>建议：</strong>"));
        assert!(h.contains("<td>7.5</td>"));
        assert!(h.contains("&lt;img"));
        assert!(!h.contains("<img"));
        let linked = to_html("![图](file:///etc/passwd) [官网](https://example.com)");
        assert!(!linked.contains("file:") && !linked.contains("href"));
    }

    #[test]
    fn docx_has_no_markdown_marks() {
        let x = to_docx(REPORT);
        assert!(x.contains("<w:tbl>") && x.contains("1. 结论") && x.contains("• "));
        assert!(!x.contains("##") && !x.contains("**") && !x.contains("---"));
    }

    #[test]
    fn sections_split_below_the_document_title() {
        let s = sections(REPORT);
        assert_eq!(s[1].0, "1. 结论");
        assert!(s[1].1.starts_with("建议： 进入二面"));
        assert_eq!(s[2].1, "维度 | 得分\n专业底子 | 7.5\n• 甲\n• 乙");
    }

    #[test]
    fn demote_keeps_relative_levels() {
        assert_eq!(demote("## 甲\n### 乙\n#标签", 4), "#### 甲\n##### 乙\n#标签");
    }
}
