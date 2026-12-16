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

    out.push_str("| # | query | lang | status | 命中数 | 全局缺失词 |\n");
    out.push_str("|---|---|---|---|---|---|\n");
    for (i, r) in report.results.iter().enumerate() {
        out.push_str(&format!(
            "| {} | `{}` | {} | {} | {} | {} |\n",
            i + 1,
            r.query,
            r.lang,
            status_label(r.status),
            r.top10.len(),
            if r.missing_terms_global.is_empty() {
                "-".to_string()
            } else {
                r.missing_terms_global.join(", ")
            }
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
        if !r.dropped_terms.is_empty() {
            out.push_str(&format!(
                "- 停用词已丢弃: {}\n",
                r.dropped_terms.join(", ")
            ));
        }
        out.push('\n');

        if r.top10.is_empty() {
            out.push_str("_零命中_\n\n");
            continue;
        }

        out.push_str("| rank | path | score | matched | missing |\n");
        out.push_str("|---|---|---|---|---|\n");
        for h in &r.top10 {
            out.push_str(&format!(
                "| {} | `{}` | {:.4} | {} | {} |\n",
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
                }
            ));
        }
        out.push('\n');
    }

    Ok(out)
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
        dropped_terms: Vec::new(),
        lang: lang.to_string(),
    }
}
