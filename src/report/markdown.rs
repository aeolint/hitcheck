//! Markdown 输出。给人看的：汇总一张表，每条 query 一节。

use crate::report::types::{QueryResultOut, QueryStatus, Report};

pub fn render(report: &Report) -> anyhow::Result<String> {
    let mut out = String::new();

    out.push_str("# hitcheck 可检索性报告\n\n");
    out.push_str(&format!(
        "- query 总数: {}\n- fully_hit: {}\n- partial_hit: {}\n- miss: {}\n",
        report.summary.total_queries,
        report.summary.fully_hit,
        report.summary.partial_hit,
        report.summary.miss
    ));
    if !report.content_gaps.is_empty() {
        out.push_str(&format!(
            "- 内容缺口: {} 条（全站没有页面能答的 query，见末尾一节）\n",
            report.content_gaps.len()
        ));
    }
    out.push('\n');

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

    // 跨页面的四节：先说该写什么、该补什么，再说流量被谁分走了
    out.push_str(&content_gap_section(report));
    out.push_str(&gap_topics_section(report));
    out.push_str(&ranking_gap_section(report));
    out.push_str(&contended_section(report));
    out.push_str(&overlapping_section(report));
    out.push_str(&near_duplicate_section(report));

    Ok(out)
}

/// 「近重复页面」一节 —— 正文级。
///
/// 与「标题重合」那节是两件事：那一节看页面**声称**自己讲什么，
/// 这一节看页面**实际上**写了什么。标题会改，正文不会 ——
/// 两篇标题不同但正文九成一样，引擎会当同一篇看。
fn near_duplicate_section(report: &Report) -> String {
    let mut out = String::from("## Near duplicate pages（正文近乎一样）\n\n");
    if report.near_duplicate_pages.is_empty() {
        out.push_str("_没有正文近乎一样的页面。_\n\n");
        return out;
    }

    out.push_str(
        "> 正文相似度（MinHash 估计的 Jaccard）超过阈值。\n\
         > 这两页在抢同一批词 —— 引擎会挑其中一篇，另一篇等于没有。\n\
         > 合并它们，或者把其中一篇改写成另一个角度。\n\n",
    );
    out.push_str("| 页面 A | 页面 B | 正文相似度 |\n");
    out.push_str("|---|---|---|\n");
    for p in &report.near_duplicate_pages {
        out.push_str(&format!(
            "| `{}` | `{}` | {:.2} |\n",
            p.a, p.b, p.similarity
        ));
    }
    out.push('\n');
    out
}

/// 「内容缺口」一节 —— 全站没有页面能答的 query。
///
/// 判定：**没有任何一篇页面同时覆盖这条 query 的全部词**。
///
/// 为什么不是「零命中」：BM25 是 OR 语义，只要有一个词出现就算命中，
/// 于是零命中几乎不发生，真正的问题被掩盖 ——
/// 站点有讲 aeolint 的页、有讲 sitemap 的页，就是没有一页讲两者怎么合起来。
fn content_gap_section(report: &Report) -> String {
    let mut out = String::from("## Content gaps（全站没有页面能答的 query）\n\n");
    if report.content_gaps.is_empty() {
        out.push_str("_每条 query 都有一篇页面能同时覆盖它的全部词。_\n\n");
        return out;
    }

    out.push_str(
        "> 这些 query 里，至少有一个词**全站没出现过** —— 没有任何一页能同时答全。\n\
         > 引擎面对一条 query 只会挑一篇；缺的那些词就是选题。\n\n",
    );
    out.push_str("| query | lang | 全站没出现的词 | 已覆盖的词 |\n");
    out.push_str("|---|---|---|---|\n");
    for g in &report.content_gaps {
        out.push_str(&format!(
            "| `{}` | {} | {} | {} |\n",
            g.query,
            g.lang,
            g.missing_terms.join(", "),
            if g.covered_terms.is_empty() {
                "-".to_string()
            } else {
                g.covered_terms.join(", ")
            }
        ));
    }
    out.push('\n');
    out
}

/// 「缺口主题」一节 —— 把缺口按词归并。
///
/// 三条 query 都缺 `robots.txt`，那是**一篇**文章的事，不是三篇。
/// 这一节回答的是「写哪一篇」，而不只是「缺什么」。
fn gap_topics_section(report: &Report) -> String {
    let mut out = String::from("## Gap topics（该写哪一篇）\n\n");
    if report.gap_topics.is_empty() {
        out.push_str("_没有可归并的缺口。_\n\n");
        return out;
    }

    out.push_str(
        "> 同一个词缺了几条 query —— 那就是**一篇**新页面的选题，\n\
         > 而不是几篇。缺得最多的词排最前。\n\n",
    );
    out.push_str("| 缺这个词的 query 数 | 词 | 需要它的 query |\n");
    out.push_str("|---|---|---|\n");
    for t in &report.gap_topics {
        out.push_str(&format!(
            "| {} | `{}` | {} |\n",
            t.queries.len(),
            t.term,
            t.queries.join("; ")
        ));
    }
    out.push('\n');
    out
}

/// 「该补词的页面」一节。
///
/// 与内容缺口是两件事：
/// **内容缺口**是全站都没这个词 —— 该写一篇新页面。
/// **这一节**是全站有这个词，只是排第一的那一页没有 —— 补上就够。
/// 报告把它们分开，是因为一个要花一天，一个要改一句话。
fn ranking_gap_section(report: &Report) -> String {
    let mut out = String::from("## Ranking gaps（该往哪一页补词）\n\n");
    if report.ranking_gaps.is_empty() {
        out.push_str("_排第一的页面没有缺竞争页有的词。_\n\n");
        return out;
    }

    out.push_str(
        "> 这些词**全站都有**，只是排第一的那一页没有。\n\
         > 补上就够 —— 不需要为它写新文章。\n\n",
    );
    out.push_str("| query | 该补词的页面 | 缺的词 |\n");
    out.push_str("|---|---|---|\n");
    for g in &report.ranking_gaps {
        out.push_str(&format!(
            "| `{}` | `{}` | {} |\n",
            g.query,
            g.path,
            g.missing_terms.join(", ")
        ));
    }
    out.push('\n');
    out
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
