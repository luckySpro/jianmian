//! 简历 / 岗位文件的统一文本提取：PDF、Word（.docx / .doc）、Markdown、纯文本。
//! Word 解析为纯 Rust 实现，三端无需安装 Office。

use crate::cli_detect::find_binary;
use encoding_rs::{GB18030, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::path::Path;
use std::process::Command;

/// 允许导入的单个文档上限，防止误选超大文件卡死
const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// docx 内单个 XML 解压后的上限，防止压缩炸弹
const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;

const OLE_MAGIC: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

pub fn file_ext(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
}

/// 提取简历正文。PDF 没有文本层时返回空串（后续可走视觉识别），其余格式没有文字则报错。
pub fn extract_resume_text(file_path: &str) -> Result<String, String> {
    let path = Path::new(file_path);
    match file_ext(path).as_str() {
        "pdf" | "docx" | "doc" | "md" | "markdown" => extract_text(path),
        _ => Err("不支持的简历格式，请使用 PDF、Word（.doc / .docx）或 Markdown（.md）".to_string()),
    }
}

/// 按扩展名提取文本；未知扩展名按纯文本读取
pub fn extract_text(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|_| "所选文件不存在".to_string())?;
    if !meta.is_file() {
        return Err("所选文件不存在".to_string());
    }
    let ext = file_ext(path);
    if ext == "pdf" {
        return Ok(pdf_text(path));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err("文件超过 50MB，无法导入".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("读取文件失败: {e}"))?;
    let is_word = ext == "docx" || ext == "doc";
    let text = if is_word {
        word_text(path, &bytes)?
    } else {
        decode_plain(&bytes)
    };
    let text = tidy(&text);
    if text.is_empty() {
        return Err(if is_word {
            "文档中没有可提取的文字（内容可能是图片），请另存为 PDF 后再导入".to_string()
        } else {
            "文件内容为空".to_string()
        });
    }
    Ok(text)
}

fn pdf_text(path: &Path) -> String {
    find_binary("pdftotext")
        .and_then(|bin| Command::new(bin).arg("-layout").arg(path).arg("-").output().ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// 依次识别 BOM、UTF-8，最后按国标编码（GBK / GB18030）解码
fn decode_plain(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return UTF_16LE.decode(bytes).0.into_owned();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return UTF_16BE.decode(bytes).0.into_owned();
    }
    let (text, _, malformed) = UTF_8.decode(bytes);
    if !malformed {
        return text.into_owned();
    }
    GB18030.decode(bytes).0.into_owned()
}

/// 去掉行尾空白，并把连续空行压缩为一行
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = false;
    for line in text.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank = true;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank { "\n\n" } else { "\n" });
        }
        blank = false;
        out.push_str(line);
    }
    out.trim().to_string()
}

/// 以文件内容而非扩展名判断真实格式：招聘网站导出的 .doc 常常是 docx / RTF / 网页改的后缀
fn word_text(path: &Path, bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(b"PK") {
        return docx_text(bytes);
    }
    if bytes.starts_with(OLE_MAGIC) {
        return match doc_text(bytes)? {
            Some(text) => Ok(text),
            None => system_convert(path, "doc"),
        };
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_lowercase();
    if head.trim_start().starts_with("{\\rtf") {
        return system_convert(path, "rtf");
    }
    if head.contains("<html") && !head.contains("mime-version") {
        return system_convert(path, "html");
    }
    Err("不是标准的 Word 文档，请用 Word / WPS 打开后另存为 .docx 再导入".to_string())
}

/// 少见的旧格式借助 macOS 自带的 textutil 转换，其他系统提示另存
fn system_convert(path: &Path, format: &str) -> Result<String, String> {
    let converted = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/textutil")
            .args(["-convert", "txt", "-stdout", "-encoding", "UTF-8", "-format", format])
            .arg(path)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    } else {
        None
    };
    converted.ok_or_else(|| {
        "该 Word 文件版本过旧或格式特殊，请用 Word / WPS 打开后另存为 .docx 再导入".to_string()
    })
}

// ───────────────────────────── .docx ─────────────────────────────

fn docx_text(bytes: &[u8]) -> Result<String, String> {
    let bad = |e: String| format!("Word 文档已损坏或不是有效的 .docx：{e}");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;

    // 联系方式常放在页眉；首页 / 奇偶页页眉内容多有重复，只保留首次出现的行
    let mut headers: Vec<String> = zip
        .file_names()
        .filter(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .map(str::to_string)
        .collect();
    headers.sort();

    let mut header_text = String::new();
    for name in &headers {
        header_text.push_str(&docx_part_text(&read_zip_part(&mut zip, name)?).map_err(bad)?);
        header_text.push('\n');
    }
    let body = docx_part_text(&read_zip_part(&mut zip, "word/document.xml")?).map_err(bad)?;
    Ok(format!("{}\n\n{body}", unique_lines(&header_text)))
}

fn read_zip_part(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>, String> {
    let part = zip
        .by_name(name)
        .map_err(|_| "Word 文档缺少正文，可能已损坏".to_string())?;
    let mut buf = Vec::new();
    part.take(MAX_XML_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("解压 Word 文档失败: {e}"))?;
    if buf.len() as u64 > MAX_XML_BYTES {
        return Err("Word 文档内容过大，无法导入".to_string());
    }
    Ok(buf)
}

fn unique_lines(text: &str) -> String {
    let mut seen = HashSet::new();
    text.lines()
        .filter(|l| !l.trim().is_empty() && seen.insert(l.trim().to_string()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 读取 w:t 文本；已删除的修订（w:delText）与域代码（w:instrText）天然被排除
fn docx_part_text(xml: &[u8]) -> Result<String, String> {
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut out = String::new();
    let mut in_text = false;
    // 文本框在 mc:Fallback 中会重复一份，跳过
    let mut fallback_depth = 0usize;
    // 每层表格各自记录：是否位于单元格内
    let mut cells = 0usize;

    loop {
        match reader.read_event_into(&mut buf).map_err(|e| e.to_string())? {
            Event::Eof => break,
            Event::Start(e) => match e.name().as_ref() {
                "mc:Fallback" => fallback_depth += 1,
                _ if fallback_depth > 0 => {}
                "w:t" => in_text = true,
                "w:tc" => cells += 1,
                // 文本框嵌在段落里，另起一行避免与外层文字粘连
                "w:txbxContent" => newline(&mut out),
                "w:tab" => out.push('\t'),
                "w:br" | "w:cr" => out.push('\n'),
                _ => {}
            },
            Event::Empty(e) if fallback_depth == 0 => match e.name().as_ref() {
                "w:tab" => out.push('\t'),
                "w:br" | "w:cr" => out.push('\n'),
                "w:noBreakHyphen" => out.push('-'),
                "w:p" if cells == 0 => out.push('\n'),
                _ => {}
            },
            Event::End(e) => match e.name().as_ref() {
                "mc:Fallback" => fallback_depth = fallback_depth.saturating_sub(1),
                _ if fallback_depth > 0 => {}
                "w:t" => in_text = false,
                "w:p" => out.push('\n'),
                "w:tc" => {
                    cells = cells.saturating_sub(1);
                    while out.ends_with('\n') {
                        out.pop();
                    }
                    out.push('\t');
                }
                "w:tr" => out.push('\n'),
                _ => {}
            },
            Event::Text(t) if in_text && fallback_depth == 0 => {
                out.push_str(&t);
            }
            Event::CData(t) if in_text && fallback_depth == 0 => {
                out.push_str(&t);
            }
            Event::GeneralRef(r) if in_text && fallback_depth == 0 => {
                if let Some(c) = r.resolve_char_ref().map_err(|e| e.to_string())? {
                    out.push(c);
                } else {
                    let name = r.to_string();
                    out.push_str(quick_xml::escape::resolve_predefined_entity(&name).unwrap_or(""));
                }
            }
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn newline(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

// ───────────────────────────── .doc（Word 97-2003） ─────────────────────────────

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// 返回 None 表示早于 Word 97 的格式
fn doc_text(bytes: &[u8]) -> Result<Option<String>, String> {
    const DAMAGED: &str = "Word 文档已损坏，请用 Word / WPS 打开后另存为 .docx 再导入";
    const ENCRYPTED: &str = "Word 文档设有密码，请取消密码保护后再导入";

    let mut ole = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|_| DAMAGED.to_string())?;
    if ole.is_stream("/EncryptedPackage") {
        return Err(ENCRYPTED.to_string());
    }
    let mut read = |name: &str| -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        ole.open_stream(name)
            .and_then(|mut s| s.read_to_end(&mut buf))
            .map_err(|_| DAMAGED.to_string())?;
        Ok(buf)
    };

    let main = read("/WordDocument")?;
    let version = u16_at(&main, 2).ok_or(DAMAGED)?;
    let flags = u16_at(&main, 0x0A).ok_or(DAMAGED)?;
    if flags & 0x0100 != 0 {
        return Err(ENCRYPTED.to_string());
    }
    if version < 0xC1 {
        return Ok(None);
    }
    let table = read(if flags & 0x0200 != 0 { "/1Table" } else { "/0Table" })?;
    doc_stories(&main, &table)
        .map(Some)
        .ok_or_else(|| DAMAGED.to_string())
}

/// 按分段表（piece table）还原全文，再取页眉、正文、文本框三部分
fn doc_stories(main: &[u8], table: &[u8]) -> Option<String> {
    let clx_at = u32_at(main, 0x1A2)?;
    let clx = table.get(clx_at..clx_at.checked_add(u32_at(main, 0x1A6)?)?)?;

    let mut at = 0;
    while *clx.get(at)? == 0x01 {
        at += 3 + u16_at(clx, at + 1)? as usize;
    }
    if *clx.get(at)? != 0x02 {
        return None;
    }
    let plc_len = u32_at(clx, at + 1)?;
    let plc = clx.get(at + 5..(at + 5).checked_add(plc_len)?)?;
    let count = plc.len().checked_sub(4)? / 12;

    // 以 UTF-16 码元为单位存放，下标即 Word 的字符位置（CP）
    let mut units: Vec<u16> = Vec::new();
    for i in 0..count {
        let len = u32_at(plc, (i + 1) * 4)?.checked_sub(u32_at(plc, i * 4)?)?;
        let fc = u32_at(plc, (count + 1) * 4 + i * 8 + 2)?;
        let start = fc & 0x3FFF_FFFF;
        if fc & 0x4000_0000 != 0 {
            let raw = main.get(start / 2..(start / 2).checked_add(len)?)?;
            units.extend(WINDOWS_1252.decode_without_bom_handling(raw).0.encode_utf16());
        } else {
            let raw = main.get(start..start.checked_add(len.checked_mul(2)?)?)?;
            units.extend(raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])));
        }
        // 正常文档的字数不会超过文件字节数；超过说明分段表损坏或被恶意构造
        if units.len() > main.len() {
            return None;
        }
    }

    // 各部分依次相连：正文、脚注、页眉页脚、宏、批注、尾注、文本框
    let mut lens = [0usize; 7];
    for (i, len) in lens.iter_mut().enumerate() {
        *len = u32_at(main, 0x4C + i * 4)?;
    }
    let story = |idx: usize| -> Option<String> {
        let start = lens[..idx].iter().try_fold(0usize, |a, b| a.checked_add(*b))?;
        let end = start.checked_add(lens[idx])?.min(units.len());
        Some(clean_doc_chars(units.get(start..end)?))
    };
    Some(format!(
        "{}\n\n{}\n\n{}",
        unique_lines(&story(2)?),
        story(0)?,
        story(6)?
    ))
}

/// 将 Word 控制字符转成普通文本，并去掉域代码（只留域结果）
fn clean_doc_chars(units: &[u16]) -> String {
    let text = String::from_utf16_lossy(units);
    let mut out = String::with_capacity(text.len());
    // 每层域记录是否仍处于「域代码」部分
    let mut fields: Vec<bool> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{13}' => fields.push(true),
            '\u{14}' => {
                if let Some(f) = fields.last_mut() {
                    *f = false;
                }
            }
            '\u{15}' => {
                fields.pop();
            }
            _ if fields.contains(&true) => {}
            // 单元格结束；连续两个表示一行结束
            '\u{07}' => {
                if chars.next_if_eq(&'\u{07}').is_some() {
                    out.push('\n');
                } else {
                    out.push('\t');
                }
            }
            '\r' | '\u{0B}' | '\u{0C}' | '\u{0E}' => out.push('\n'),
            '\u{1E}' => out.push('-'),
            '\t' | '\n' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    fn with_temp_file<T>(name: &str, bytes: &[u8], f: impl FnOnce(&Path) -> T) -> T {
        let dir = std::env::temp_dir().join(format!("ic_doc_text_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let out = f(&path);
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    fn assert_resume(text: &str) {
        for want in [
            "测试候选人 | 138-0000-0000 | test@example.com",
            "全栈工程师，熟悉 Rust & Vue <TypeScript>，5 年经验。",
            "公司\t职位",
            "示例科技\t后端开发",
            "链接：个人主页",
            "自我评价",
        ] {
            assert!(text.contains(want), "缺少「{want}」：\n{text}");
        }
        assert_eq!(text.matches("文本框技能").count(), 1, "{text}");
        assert!(!text.contains("HYPERLINK"), "{text}");
        assert!(!text.chars().any(|c| c.is_control() && c != '\n' && c != '\t'));
    }

    #[test]
    fn reads_docx() {
        assert_resume(&extract_text(&fixture("resume.docx")).unwrap());
    }

    #[test]
    fn reads_legacy_doc() {
        assert_resume(&extract_text(&fixture("resume.doc")).unwrap());
    }

    #[test]
    fn docx_renamed_to_doc_is_detected_by_content() {
        let bytes = std::fs::read(fixture("resume.docx")).unwrap();
        with_temp_file("a.DOC", &bytes, |p| assert_resume(&extract_text(p).unwrap()));
    }

    #[test]
    fn reads_markdown_in_common_encodings() {
        let md = "# 张三\n\n- 后端开发\n";
        let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
        utf8_bom.extend_from_slice(md.as_bytes());
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(md.encode_utf16().flat_map(u16::to_le_bytes));
        let gbk = GB18030.encode(md).0.into_owned();
        for bytes in [md.as_bytes().to_vec(), utf8_bom, utf16, gbk] {
            with_temp_file("a.md", &bytes, |p| {
                assert_eq!(extract_resume_text(p.to_str().unwrap()).unwrap(), md.trim());
            });
        }
    }

    #[test]
    fn rejects_unusable_files_with_a_reason() {
        for (name, bytes) in [
            ("a.md", &b"  \n"[..]),
            ("a.docx", b"PK broken"),
            ("a.doc", OLE_MAGIC),
            ("a.doc", b"plain text"),
            ("a.exe", b"MZ"),
        ] {
            with_temp_file(name, bytes, |p| {
                assert!(extract_resume_text(p.to_str().unwrap()).is_err(), "{name}");
            });
        }
    }

    #[test]
    fn damaged_doc_never_panics() {
        let good = std::fs::read(fixture("resume.doc")).unwrap();
        for i in (0..good.len()).step_by(7) {
            let mut bad = good.clone();
            bad[i] ^= 0xFF;
            let _ = doc_text(&bad);
            if i % 31 == 0 {
                let _ = doc_text(&good[..i]);
            }
        }
    }
}
