//! Markdown 输出。给人看的：汇总一张表，每条 query 一节。

use crate::report::types::{QueryResultOut, QueryStatus, Report};

pub fn render(report: &Report) -> anyhow::Result<String> {
    let mut out = String::new();

    out.push_str("# hitcheck 可检索性报告\n\n");
    out.push_str(&format!(
        "- query 总数: {}\n- fully_hit: {}\n- partial_hit: {}\n- miss: {}\n\n",
        report.summary.total_queries,
        report.summary.fully_hit,
        report.summary.partial_hit,
        report.summary.miss
    ));

    // 说清楚「我们在哪儿找词」—— 缺词只给一个词，用户会以为工具错了
    out.push_str(&indexed_fields_note(report));
    out.push('\n');

    out.push_str("| # | query | lang | status | 命中数 | 全局缺失词 | 争抢 |\n");
    out.push_str("|---|---|---|---|---|---|---|\n");
    for (i, r) in report.results.iter().enumerate() {
        out.push_str(&format!(
            "| {} | `{}` | {} | {} | {} | {} | {} |\n",
            i + 1,
            r.query,
            r.lang,
            status_label(r.status),
            r.top10.len(),
            if r.missing_terms_global.is_empty() {
                "-".to_string()
            } else {
                r.missing_terms_global.join(", ")
            },
            if r.contested { "是" } else { "-" }
        ));
    }
    out.push('\n');

    for r in &report.results {
        out.push_str(&format!("## `{}`\n\n", r.query));
        out.push_str(&format!("- 语言: {}\n", r.lang));
        out.push_str(&format!("- 状态: {}\n", status_label(r.status)));
        if !r.terms.is_empty() {
            out.push_str(&format!("- query 词: {}\n", r.terms.join(", ")));
        }
        if !r.missing_terms_global.is_empty() {
            out.push_str(&format!(
                "- 全局缺失词: {}\n",
                r.missing_terms_global.join(", ")
            ));
        }
        if !r.weak_terms_global.is_empty() {
            out.push_str(&format!(
                "- 全局弱词（只在正文出现）: {}\n",
                r.weak_terms_global.join(", ")
            ));
        }
        if !r.dropped_terms.is_empty() {
            out.push_str(&format!(
                "- 停用词已丢弃: {}\n",
                r.dropped_terms.join(", ")
            ));
        }
        if r.contested {
            out.push_str(&format!(
                "- 争抢: 是 —— {} 篇咬得紧\n",
                r.contenders.len()
            ));
        }
        out.push('\n');

        if r.top10.is_empty() {
            out.push_str("_零命中_\n\n");
            continue;
        }

        out.push_str("| rank | path | score | matched | missing | weak |\n");
        out.push_str("|---|---|---|---|---|---|\n");
        for h in &r.top10 {
            out.push_str(&format!(
                "| {} | `{}` | {:.4} | {} | {} | {} |\n",
                h.rank,
                h.path,
                h.score,
                if h.matched_terms.is_empty() {
                    "-".to_string()
                } else {
                    h.matched_terms.join(", ")
                },
                if h.missing_terms.is_empty() {
                    "-".to_string()
                } else {
                    h.missing_terms.join(", ")
                },
                if h.weak_terms.is_empty() {
                    "-".to_string()
                } else {
                    h.weak_terms.join(", ")
                }
            ));
        }
        out.push('\n');

        // 只在有弱词时才解释 —— 每次都放这句就成了噪音
        if r.top10.iter().any(|h| !h.weak_terms.is_empty()) {
            out.push_str(
                "> weak 列里的词只出现在正文里 —— 对检索来说这是弱信号，\
                 它们确实出现了，但没进标题或小标题。\n\n",
            );
        }
    }

    // 蚕食检测的两节
    out.push_str(&contended_section(report));
    out.push_str(&overlapping_section(report));

    Ok(out)
}

/// 「被抢的 query」一节。
///
/// 为什么要单独一节而不是塞进每条 query：争抢是跨页面的现象，
/// 读者想一眼看到「哪些 query 有流量被分走」，而不是翻遍全文去找。
fn contended_section(report: &Report) -> String {
    let mut out = String::from("## Contended queries（被抢的 query）\n\n");
    if report.contested_queries.is_empty() {
        out.push_str("_没有发现多篇页面咬得紧的 query。_\n\n");
        return out;
    }

    out.push_str(
        "> 答案引擎与搜索引擎都会挑一篇 —— 其余的等于没有。\n> \
         这是词面层面的信号，不是判决：BM25 排第一不等于真会被选中。\n\n",
    );
    out.push_str("| query | 页面 | score | 与第一名的差距 |\n");
    out.push_str("|---|---|---|---|\n");
    for cq in &report.contested_queries {
        for (i, c) in cq.contenders.iter().enumerate() {
            out.push_str(&format!(
                "| {} | `{}` | {:.4} | {:.4} |\n",
                if i == 0 {
                    format!("`{}`", cq.query)
                } else {
                    String::new()
                },
                c.path,
                c.score,
                c.gap
            ));
        }
    }
    out.push('\n');
    out
}

/// 「抢同一批词的页面对」一节。
fn overlapping_section(report: &Report) -> String {
    let mut out = String::from("## Overlapping pages（抢同一批词的页面）\n\n");
    if report.overlapping_pages.is_empty() {
        out.push_str("_没有发现标题与小标题高度重合的页面对。_\n\n");
        return out;
    }

    out.push_str(
        "> 这两篇的标题与小标题词集高度重合 —— 它们在抢同一批关键词。\n> \
         这是词面信号：共享的是词，不是意思。两篇讲同一件事但用词不同，词面看不出来。\n\n",
    );
    out.push_str("| A | B | 相似度 | 共享的词 |\n");
    out.push_str("|---|---|---|---|\n");
    for p in &report.overlapping_pages {
        out.push_str(&format!(
            "| `{}` | `{}` | {:.4} | {} |\n",
            p.a,
            p.b,
            p.similarity,
            if p.shared_terms.is_empty() {
                "-".to_string()
            } else {
                p.shared_terms.join(", ")
            }
        ));
    }
    out.push('\n');
    out
}

/// 说明索引了哪些字段、没索引哪些字段。
///
/// 为什么要说「不索引 meta keywords / description」：
/// 用户看到报告说缺某个词，第一反应是「这个词明明在 meta 里」。
/// 说清楚不索引它们，就不会有这种困惑 —— 而不索引是有理由的：
/// meta keywords 搜索引擎 2009 年起就不看了，meta description 只影响摘要。
fn indexed_fields_note(report: &Report) -> String {
    format!(
        "> 索引范围: {}\n> \
         不索引 meta keywords（搜索引擎 2009 年起就不看它）与 meta description（只影响摘要，不影响检索）。\n",
        report.indexed_fields.join("、")
    )
}

fn status_label(s: QueryStatus) -> &'static str {
    match s {
        QueryStatus::FullyHit => "fully_hit",
        QueryStatus::PartialHit => "partial_hit",
        QueryStatus::Miss => "miss",
    }
}

/// 给一条 query 结果补上默认字段（给测试与内部调用用）。
pub fn empty_result(query: &str, lang: &str) -> QueryResultOut {
    QueryResultOut {
        query: query.to_string(),
        terms: Vec::new(),
        status: QueryStatus::Miss,
        top10: Vec::new(),
        missing_terms_global: Vec::new(),
        weak_terms_global: Vec::new(),
        dropped_terms: Vec::new(),
        lang: lang.to_string(),
        contested: false,
        contenders: Vec::new(),
    }
}
