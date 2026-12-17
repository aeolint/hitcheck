//! 文档抽取：把 HTML / Markdown / 纯文本变成 title / h1 / h2 / body 四段纯文本。
//!
//! 为什么自己写而不用现成的 html2md 之类：我们要的不是「渲染后的 markdown」，
//! 而是「给检索引擎看的那几段文字」。多一分转换就多一份噪声，
//! 噪声会直接变成 BM25 里的假 term，把「缺哪个词」的结论带偏。

use anyhow::{Context, Result};
use scraper::{Html, Selector};

/// 抽出来的文档内容。
#[derive(Debug, Clone, Default)]
pub struct Extracted {
    pub title: String,
    pub h1: String,
    pub h2: String,
    pub body: String,
}

/// 按扩展名判断文档类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Html,
    Markdown,
    Text,
}

pub fn kind_of(path: &std::path::Path) -> DocKind {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" | "xhtml" => DocKind::Html,
        "md" | "markdown" | "mdx" => DocKind::Markdown,
        _ => DocKind::Text,
    }
}

/// 从原始内容抽取字段。
pub fn extract(path: &std::path::Path, raw: &str) -> Result<Extracted> {
    match kind_of(path) {
        DocKind::Html => extract_html(raw),
        DocKind::Markdown => Ok(extract_markdown(raw)),
        DocKind::Text => Ok(extract_text(raw)),
    }
}

/// HTML 抽取：只取 title / h1 / h2 / 正文纯文本。
///
/// 关键点：`<script>` / `<style>` / `<noscript>` 的内容必须剔掉。
/// 它们常含大量标识符词（"webpack"、"module"、"config"），
/// 留在 body 里会让「你的页面其实提到了 webpack」变成假阳性。
///
/// scraper 0.29 没有「删除节点」的 API，所以正文靠遍历树来攒：
/// 遇到要剔除的标签就整棵子树跳过。
fn extract_html(raw: &str) -> Result<Extracted> {
    let document = Html::parse_document(raw);

    let title_sel = Selector::parse("title").context("解析 title 选择器")?;
    let h1_sel = Selector::parse("h1").context("解析 h1 选择器")?;
    let h2_sel = Selector::parse("h2").context("解析 h2 选择器")?;

    let title = document
        .select(&title_sel)
        .next()
        .map(|e| clean_text(&e.text().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();

    let h1 = document
        .select(&h1_sel)
        .map(|e| clean_text(&e.text().collect::<Vec<_>>().join(" ")))
        .collect::<Vec<_>>()
        .join(" ");
    let h2 = document
        .select(&h2_sel)
        .map(|e| clean_text(&e.text().collect::<Vec<_>>().join(" ")))
        .collect::<Vec<_>>()
        .join(" ");

    // 正文 = 遍历树，剔除 script/style/noscript/template/svg 的整棵子树
    let mut body_parts: Vec<String> = Vec::new();
    collect_visible_text(document.tree.root(), &mut body_parts);

    // 图片的 alt 文本也进正文。
    //
    // 为什么：搜索引擎把 alt 当成页面文本索引（John Mueller：「it's like other text
    // on the page」），图片是链接时 alt 还充当锚文本。
    // 所以一个只写在 alt 里的词，真实检索能命中 —— 报告若说它「缺」就是在说谎。
    // 为什么进 body 而不是单开字段：alt 是图片的文字替代，属于正文级信息；
    // 单开字段会牵动 schema 与 boost，而这次的结论不该改权重。
    let mut alt_parts: Vec<String> = Vec::new();
    collect_alt_text(document.tree.root(), &mut alt_parts);
    body_parts.extend(alt_parts);

    let body = clean_text(&body_parts.join(" "));

    Ok(Extracted {
        title,
        h1,
        h2,
        body,
    })
}

/// 会带 alt 文本的标签。
///
/// `area` 与 `img` 同理：它是图片热区，alt 承担同样的文字替代作用。
const ALT_TAGS: [&str; 2] = ["img", "area"];

/// 需要整棵跳过的标签。
const SKIP_TAGS: [&str; 5] = ["script", "style", "noscript", "template", "svg"];

/// 递归收集可见文本。
///
/// 用 ego_tree 的 NodeRef 遍历：scraper 把树藏在自己的类型里，
/// 但没有「删除节点」的 API，所以剔除只能靠「跳过整棵子树」实现。
fn collect_visible_text(node: ego_tree::NodeRef<'_, scraper::node::Node>, out: &mut Vec<String>) {
    if let Some(el) = node.value().as_element() {
        let name = el.name().to_ascii_lowercase();
        if SKIP_TAGS.contains(&name.as_str()) {
            return;
        }
    }
    if let Some(text) = node.value().as_text() {
        out.push(text.text.to_string());
    }
    for child in node.children() {
        collect_visible_text(child, out);
    }
}

/// 收集 `<img alt>` / `<area alt>` 的替代文本。
///
/// 为什么单独走一遍而不是在 `collect_visible_text` 里顺手取：
/// alt 是属性不是文本节点，遍历文本节点拿不到它；而这个文本该不该进索引
/// 与「它在树上是不是可见」是两个独立判断，分开写更清楚。
///
/// 空 alt（`alt=""`）不收 —— 那表达的是「装饰性图片」，不是文字替代，
/// 收进去只会给索引添噪音。
fn collect_alt_text(node: ego_tree::NodeRef<'_, scraper::node::Node>, out: &mut Vec<String>) {
    if let Some(el) = node.value().as_element() {
        let name = el.name().to_ascii_lowercase();
        if ALT_TAGS.contains(&name.as_str()) {
            if let Some(alt) = el.attr("alt") {
                let alt = clean_text(alt);
                if !alt.is_empty() {
                    out.push(alt);
                }
            }
        }
    }
    for child in node.children() {
        collect_alt_text(child, out);
    }
}

/// Markdown 抽取：靠行首标记切结构。
///
/// 标题一律按 ATX 风格（`# xxx`）认，Setext 风格（`===` 下划线）也认——
/// 两种都是真实项目里会出现的写法，只认一种会漏掉标题字段。
fn extract_markdown(raw: &str) -> Extracted {
    let mut title = String::new();
    let mut h1 = Vec::new();
    let mut h2 = Vec::new();
    let mut body = Vec::new();

    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();

        if let Some(rest) = trimmed.strip_prefix('#') {
            let level = 1 + rest.chars().take_while(|c| *c == '#').count();
            let text = rest.trim_start_matches('#').trim();
            match level {
                1 => {
                    if title.is_empty() {
                        title = text.to_string();
                    }
                    h1.push(text.to_string());
                }
                2 => h2.push(text.to_string()),
                _ => body.push(text.to_string()),
            }
            i += 1;
            continue;
        }

        // Setext：`---` / `===` 上一行是标题
        if i + 1 < lines.len() {
            let next = lines[i + 1].trim();
            if !trimmed.is_empty() && (next == "===" || next == "---") && !trimmed.starts_with('-') {
                if next == "===" {
                    if title.is_empty() {
                        title = trimmed.to_string();
                    }
                    h1.push(trimmed.to_string());
                } else {
                    h2.push(trimmed.to_string());
                }
                i += 2;
                continue;
            }
        }

        // 代码块内的 `#` 不是标题，但要进 body（代码里可能就有目标词）
        body.push(line.to_string());

        // Markdown 图片 `![alt](url)` 的 alt 文本也要进 body。
        //
        // 为什么 HTML 与 Markdown 要对齐：同一份文档的两种写法，
        // 搜索引擎看到的 alt 是一样的；只认一种会让「换个格式就误报缺失」。
        // 空 alt（`![]()`）不收 —— 那是装饰性图片的写法。
        for alt in markdown_alt_text(line) {
            body.push(alt);
        }

        i += 1;
    }

    Extracted {
        title,
        h1: h1.join(" "),
        h2: h2.join(" "),
        body: clean_text(&body.join("\n")),
    }
}

/// 取出 Markdown 行里所有图片的 alt 文本。
///
/// 只认最常见的 `![alt](url)` 与 `![alt][ref]` 两种写法：
/// 目标是「能收进绝大多数真实文档里的 alt」，不是做一个完整的 Markdown 解析器。
/// 嵌套括号（`![a](b(c))`）不特殊处理 —— 括号里的内容对 alt 判定没有影响。
fn markdown_alt_text(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // 找 `![`
        if bytes[i] == b'!' && bytes.get(i + 1) == Some(&b'[') {
            let alt_start = i + 2;
            // alt 段到第一个 `]` 为止
            let Some(rel_end) = bytes[alt_start..].iter().position(|c| *c == b']') else {
                break;
            };
            let alt_end = alt_start + rel_end;
            let alt = clean_text(&line[alt_start..alt_end]);
            if !alt.is_empty() {
                out.push(alt);
            }
            // 跳过 `]` 之后的 `(` 或 `[`，避免把链接目标当成 alt 再来一遍
            i = alt_end + 1;
            continue;
        }
        i += 1;
    }
    out
}

/// 纯文本：第一行当标题（常见约定），其余当正文。
fn extract_text(raw: &str) -> Extracted {
    let mut lines = raw.lines();
    let title = lines.next().unwrap_or("").trim().to_string();
    let body = clean_text(&lines.collect::<Vec<_>>().join("\n"));
    Extracted {
        title,
        h1: String::new(),
        h2: String::new(),
        body,
    }
}

/// 归一空白：折叠成单空格，避免换行/缩进把一个词拆成两个 term。
fn clean_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_extracts_only_visible_text() {
        let html = r#"
        <html><head><title>Webhook 指南</title>
        <script>var webpack_config = 1;</script>
        <style>.a{color:red}</style></head>
        <body><h1>Webhook 重试</h1><h2>超时处理</h2>
        <p>网络超时后重试三次。</p></body></html>"#;
        let e = extract(std::path::Path::new("a.html"), html).unwrap();
        assert_eq!(e.title, "Webhook 指南");
        assert_eq!(e.h1, "Webhook 重试");
        assert_eq!(e.h2, "超时处理");
        assert!(e.body.contains("网络超时后重试三次"));
        assert!(!e.body.contains("webpack"), "script 内容不该进 body: {}", e.body);
        assert!(!e.body.contains("color:red"), "style 内容不该进 body: {}", e.body);
    }

    #[test]
    fn markdown_splits_headings_and_body() {
        let md = "# 标题\n\n正文里有 webhook。\n\n## 二级\n\n更多内容\n";
        let e = extract(std::path::Path::new("a.md"), md).unwrap();
        assert_eq!(e.title, "标题");
        assert_eq!(e.h1, "标题");
        assert_eq!(e.h2, "二级");
        assert!(e.body.contains("webhook"));
    }

    #[test]
    fn markdown_setext_heading() {
        let md = "标题\n===\n\n正文\n";
        let e = extract(std::path::Path::new("a.md"), md).unwrap();
        assert_eq!(e.title, "标题");
    }

    #[test]
    fn clean_text_collapses_whitespace() {
        assert_eq!(clean_text("  a \n\n  b  "), "a b");
    }

    #[test]
    fn html_alt_text_enters_body() {
        // alt 是图片的文字替代，搜索引擎当页面文本索引 —— 漏掉它报告就会说谎
        let html = r#"
        <html><head><title>T</title></head><body>
        <p>正文</p>
        <img src="a.png" alt="webhook retry diagram">
        <area shape="rect" alt="idempotency chart">
        </body></html>"#;
        let e = extract(std::path::Path::new("a.html"), html).unwrap();
        assert!(e.body.contains("webhook retry diagram"), "{}", e.body);
        assert!(e.body.contains("idempotency chart"), "{}", e.body);
    }

    #[test]
    fn html_empty_alt_is_skipped() {
        // alt="" 是装饰性图片的意思，不该进索引
        let html = r#"<html><body><img src="a.png" alt=""><p>正文</p></body></html>"#;
        let e = extract(std::path::Path::new("a.html"), html).unwrap();
        assert_eq!(e.body, "正文");
    }

    #[test]
    fn markdown_image_alt_enters_body() {
        let md = "# 标题\n\n![webhook retry 示意图](a.png)\n\n正文\n";
        let e = extract(std::path::Path::new("a.md"), md).unwrap();
        assert!(e.body.contains("webhook retry 示意图"), "{}", e.body);
    }

    #[test]
    fn markdown_empty_alt_is_skipped() {
        // 空 alt 不额外收一段文字：body 里只剩原始行本身
        let md = "![](a.png)\n\n正文\n";
        let e = extract(std::path::Path::new("a.md"), md).unwrap();
        assert_eq!(e.body, "![](a.png) 正文");
    }
}
