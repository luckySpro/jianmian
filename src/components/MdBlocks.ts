import { h, type FunctionalComponent, type VNodeChild } from "vue";
import type { Token, Tokens } from "marked";
import { plainText, unescapeEntities } from "../markdown";

/** 报告内容来自模型，全部输出为文本节点，不解析其中的 HTML，链接也只显示文字 */
function inline(tokens: Token[] | undefined): VNodeChild[] {
  return (tokens ?? []).map((t) => {
    switch (t.type) {
      case "strong":
        return h("strong", inline(t.tokens));
      case "em":
        return h("em", inline(t.tokens));
      case "del":
        return h("del", inline(t.tokens));
      case "codespan":
        return h("code", unescapeEntities(t.text));
      case "br":
        return h("br");
      case "html":
        return /^<br\s*\/?>$/i.test(t.raw.trim()) ? h("br") : t.raw;
      default:
        return "tokens" in t && t.tokens ? inline(t.tokens) : unescapeEntities("text" in t ? String(t.text) : t.raw);
    }
  });
}

const SCORE_HEAD = /得分|评分|分数/;

/** 「8.5」「8.5/10」「8.5 分」→ 8.5；其他写法不画分数条 */
function scoreOf(text: string): number | null {
  const m = text.trim().match(/^(\d+(?:\.\d+)?)\s*(?:\/\s*10|分)?$/);
  const n = m ? Number(m[1]) : NaN;
  return n >= 0 && n <= 10 ? n : null;
}

function table(t: Tokens.Table) {
  const isScore = t.header.map((c) => SCORE_HEAD.test(c.text));
  return h("div", { class: "md-table" }, [
    h("table", [
      h("thead", h("tr", t.header.map((c) => h("th", inline(c.tokens))))),
      h(
        "tbody",
        t.rows.map((row) =>
          h(
            "tr",
            row.map((c, i) => {
              const score = isScore[i] ? scoreOf(plainText(c.tokens, c.text)) : null;
              if (score === null) return h("td", inline(c.tokens));
              return h("td", { class: "md-score" }, [
                h("b", { class: "num" }, score.toFixed(1)),
                h("span", { class: "rf-bar" }, h("i", { style: { width: `${score * 10}%` } })),
              ]);
            })
          )
        )
      ),
    ]),
  ]);
}

function block(t: Token): VNodeChild {
  switch (t.type) {
    case "space":
    case "hr":
      return null;
    case "heading":
      return h("h5", inline(t.tokens));
    case "paragraph":
      return h("p", inline(t.tokens));
    case "text":
      return "tokens" in t && t.tokens ? inline(t.tokens) : unescapeEntities(t.text);
    case "blockquote":
      return h("blockquote", (t.tokens ?? []).map(block));
    case "code":
      return h("pre", t.text);
    case "list": {
      const list = t as Tokens.List;
      return h(
        list.ordered ? "ol" : "ul",
        list.ordered && list.start ? { start: list.start } : null,
        list.items.map((it) => h("li", it.tokens.map(block)))
      );
    }
    case "table":
      return table(t as Tokens.Table);
    default:
      return h("p", t.raw);
  }
}

const MdBlocks: FunctionalComponent<{ tokens: Token[] }> = (props) => props.tokens.map(block);
MdBlocks.props = ["tokens"];
export default MdBlocks;
