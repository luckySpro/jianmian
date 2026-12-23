import { lexer, type Token, type Tokens } from "marked";

export type ReportTone = "key" | "ok" | "warn" | "plain";

export interface ReportSection {
  no: string;
  title: string;
  tone: ReportTone;
  tokens: Token[];
}

/** 模型偶尔会把整份报告包在 ```markdown 里 */
const unfence = (md: string) => md.trim().replace(/^```(?:markdown|md)?[ \t]*\n([\s\S]*?)\n```$/i, "$1");

const isPunct = (c: string | undefined) => !!c && !/[\p{L}\p{N}\s]/u.test(c);
const isWord = (c: string | undefined) => !!c && /[\p{L}\p{N}]/u.test(c);

/** 「**亮点：**内容」这类中文写法按 CommonMark 规则不算加粗，在标记外侧补一个空格 */
const fixCjkBold = (md: string) =>
  md
    .split("\n")
    .map((line) => {
      const parts = line.split("**");
      if (parts.length < 3 || parts.length % 2 === 0) return line;
      let out = parts[0];
      for (let i = 1; i < parts.length; i += 2) {
        const [bold, after] = [parts[i], parts[i + 1]];
        if (isPunct(bold[0]) && isWord(out[out.length - 1])) out += " ";
        out += `**${bold}**`;
        if (isPunct(bold[bold.length - 1]) && isWord(after[0])) out += " ";
        out += after;
      }
      return out;
    })
    .join("\n");

function toneOf(title: string): ReportTone {
  if (/结论|录用建议/.test(title)) return "key";
  if (/亮点|优势/.test(title)) return "ok";
  if (/疑点|存疑|水分|风险|短板/.test(title)) return "warn";
  return "plain";
}

/** 去掉标题里的加粗、代码等标记，只留文字 */
export function plainText(tokens: Token[] | undefined, fallback = ""): string {
  if (!tokens) return fallback;
  return tokens
    .map((t) => ("tokens" in t && t.tokens ? plainText(t.tokens) : "text" in t ? unescapeEntities(String(t.text)) : ""))
    .join("");
}

/** marked 会保留原文里的 HTML 实体；这里直接输出文本节点，需要自行还原 */
export const unescapeEntities = (s: string) =>
  s
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&nbsp;/g, " ")
    .replace(/&amp;/g, "&");

/** 把终评 Markdown 按章节拆开，供界面分块展示；拆分规则与 export/markdown.rs 保持一致 */
export function parseReport(md: string): ReportSection[] {
  const tokens = lexer(fixCjkBold(unfence(md)));
  const depths = tokens.filter((t): t is Tokens.Heading => t.type === "heading").map((t) => t.depth);
  // 只出现一次的最高级标题是报告标题，章节在它下面一级
  const split = [...new Set(depths)].sort((a, b) => a - b).find((d) => depths.filter((x) => x === d).length > 1)
    ?? Math.min(...depths, 6);
  const out: ReportSection[] = [{ no: "", title: "", tone: "plain", tokens: [] }];
  for (const t of tokens) {
    if (t.type === "heading" && t.depth <= split) {
      const text = plainText(t.tokens, t.text).trim();
      const m = text.match(/^(\d{1,2}|[一二三四五六七八九十]{1,2})\s*[.、．:：]\s*(.+)$/);
      const title = m ? m[2] : text;
      out.push({ no: m ? m[1] : "", title, tone: toneOf(title), tokens: [] });
    } else if (t.type !== "space" && t.type !== "hr") {
      out[out.length - 1].tokens.push(t);
    }
  }
  return out.filter((s) => s.title || s.tokens.length);
}
