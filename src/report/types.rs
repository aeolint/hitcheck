//! 报告的数据结构。serde 的字段名就是对外契约，别随手改。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 整体汇总。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Summary {
    pub total_queries: usize,
    pub fully_hit: usize,
    pub partial_hit: usize,
    pub miss: usize,
}

/// 一条 query 的状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QueryStatus {
    /// 所有词都在某篇命中文档里出现过。
    FullyHit,
    /// 只命中部分词。
    PartialHit,
    /// 零命中。
    Miss,
}

/// 一篇命中文档。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HitDoc {
    pub rank: usize,
    pub path: String,
    pub score: f32,
    pub matched_terms: Vec<String>,
    pub missing_terms: Vec<String>,
    /// 只在正文（body，含图片 alt 文本）里出现的词。
    ///
    /// 弱不是缺：这些词确实出现了，只是出现在权重最低的字段里。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weak_terms: Vec<String>,
}

/// 一篇「咬得紧」的竞争者。
///
/// 咬得紧 = 它的分数与第一名之比不低于争抢阈值。
/// 只有同一条 query 内的分数才能比，所以 gap 永远是相对第一名的。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Contender {
    pub path: String,
    pub score: f32,
    /// 与第一名的分差（第一名是 0.0）。
    pub gap: f32,
}

/// 一条被多篇页面争抢的 query。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContestedQuery {
    pub query: String,
    /// 参与争抢的页面（按分数降序，第一名在前）。
    pub contenders: Vec<Contender>,
}

/// 一对「在抢同一批词」的页面。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OverlappingPages {
    /// 页面 A 的路径。
    pub a: String,
    /// 页面 B 的路径。
    pub b: String,
    /// 标题与小标题词集的 Jaccard 相似度。
    pub similarity: f32,
    /// 两篇共享的词。
    pub shared_terms: Vec<String>,
}

/// 全站没有页面能答的一条 query。
///
/// 判定：**没有任何一篇页面同时覆盖了这条 query 的全部词**。
///
/// 为什么不是「零命中」：BM25 是 OR 语义，候选集是「至少含一个词的文档」。
/// 只要有一个词出现过，这页就算命中 —— 于是「零命中」几乎不会发生，
/// 而真正的问题被掩盖了：站点有讲 aeolint 的页、有讲 sitemap 的页，
/// 就是没有一页讲 aeolint 怎么生成 sitemap。
///
/// 引擎面对一条 query 只会挑**一篇**。挑出来的那篇如果缺词，就是答不全。
/// 所以缺的词就是选题。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContentGap {
    pub query: String,
    /// 这条 query 用的语言。
    pub lang: String,
    /// 全站一个都没出现过的词 —— 缺的就是这些。
    pub missing_terms: Vec<String>,
    /// 全站至少在一篇里出现过的词。
    pub covered_terms: Vec<String>,
}

/// 一组共用同一个缺口的 query。
///
/// 三条 query 都缺 `robots.txt`，那是**一篇**文章的事，不是三篇。
/// 缺口按词归并，是把「缺什么」变成「写哪一篇」。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GapTopic {
    /// 全站都没出现过的词。
    pub term: String,
    /// 需要这个词的 query。
    pub queries: Vec<String>,
}

/// 一条 query 的赢家缺了竞争页有的词。
///
/// 与内容缺口的区别很重要：
/// **内容缺口**是全站都没这个词 —— 该写一篇新页面。
/// **这一条**是全站有这个词，只是排第一的那页没有 —— 该往那一页补这个词。
/// 前者要新写一篇，后者改一句话 —— 报告把它们混在一起，
/// 用户就会为了一个已经有的词去写新文章。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RankingGap {
    pub query: String,
    /// 该补词的页面 —— 排名第一的那篇。
    pub path: String,
    /// 竞争页有、它没有的词。
    pub missing_terms: Vec<String>,
}

/// 这个词是不是问句词。
fn is_question_word(term: &str) -> bool {
    QUESTION_WORDS.contains(&term.to_ascii_lowercase().as_str())
}

/// 一对正文几乎一样的页面。
///
/// 与 `OverlappingPages` 的区别：那一对看的是**标题与小标题**
/// （页面「声称自己讲什么」），这一对看的是**正文**
/// （页面实际上写了什么）。标题会改，正文不会 ——
/// 两篇标题不同但正文九成一样，才是真正的重复内容。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NearDuplicate {
    /// 页面 A 的路径。
    pub a: String,
    /// 页面 B 的路径。
    pub b: String,
    /// 正文相似度（MinHash 估计的 Jaccard）。
    pub similarity: f32,
}

/// 一条 query 的结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QueryResultOut {
    pub query: String,
    pub terms: Vec<String>,
    pub status: QueryStatus,
    /// Top-K 命中；不足 K 就是实际数量，零命中是空数组。
    pub top10: Vec<HitDoc>,
    /// 候选集里都没出现过的词。
    pub missing_terms_global: Vec<String>,
    /// 候选集里没有任何一篇文档把它放进标题/小标题的词。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weak_terms_global: Vec<String>,
    /// 被停用词过滤掉的词 —— 帮判断「字面有但被切掉」。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped_terms: Vec<String>,
    /// 这条 query 用的语言。
    pub lang: String,
    /// 这条 query 有没有多篇页面咬得紧 —— 它们在抢同一批流量。
    ///
    /// 这是词面信号，不是判决：BM25 排第一不等于真会被选中。
    pub contested: bool,
    /// 咬紧的那些篇（按分数降序）。不争抢时不给这个字段。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contenders: Vec<Contender>,
}

/// 完整报告。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub summary: Summary,
    /// 索引了哪些字段 —— 让读者知道「我们在哪儿找词」。
    ///
    /// 缺词只给一个词，用户会以为工具错了。说清楚索引范围，
    /// 才能解释「为什么这个词算命中」与「为什么这个字段不算数」。
    pub indexed_fields: Vec<String>,
    pub results: Vec<QueryResultOut>,
    /// 被多篇页面争抢的 query —— 引擎只会挑一篇，其余的流量就没了。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contested_queries: Vec<ContestedQuery>,
    /// 两篇标题与小标题词集高度重合的页面 —— 它们在抢同一批关键词。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlapping_pages: Vec<OverlappingPages>,
    /// 全站没有页面能答的 query —— 该写什么新文章，这里就是答案。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content_gaps: Vec<ContentGap>,
    /// 缺口按词归并 —— 同一个词缺多条 query，该由同一篇新页面来答。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gap_topics: Vec<GapTopic>,
    /// 排第一的页面缺了竞争页有的词 —— 该往那一页补，而不是写新页。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranking_gaps: Vec<RankingGap>,
    /// 正文近乎一样的页面 —— 自己跟自己抢。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub near_duplicate_pages: Vec<NearDuplicate>,
}

impl Report {
    /// 由各条 query 的结果汇总出 summary。
    pub fn summarize(results: Vec<QueryResultOut>) -> Self {
        let mut fully_hit = 0;
        let mut partial_hit = 0;
        let mut miss = 0;
        for r in &results {
            match r.status {
                QueryStatus::FullyHit => fully_hit += 1,
                QueryStatus::PartialHit => partial_hit += 1,
                QueryStatus::Miss => miss += 1,
            }
        }
        let (content_gaps, gap_topics) = gaps_from(&results);
        let ranking_gaps = ranking_gaps_from(&results);
        Report {
            summary: Summary {
                total_queries: results.len(),
                fully_hit,
                partial_hit,
                miss,
            },
            indexed_fields: INDEXED_FIELDS.iter().map(|s| s.to_string()).collect(),
            results,
            contested_queries: Vec::new(),
            overlapping_pages: Vec::new(),
            content_gaps,
            gap_topics,
            ranking_gaps,
            near_duplicate_pages: Vec::new(),
        }
    }
}

/// 找出「赢家缺了竞争页有的词」的那些 query。
///
/// 判据：排第一的那篇缺某个 query 词，而**别的候选页有**这个词。
/// 全站都没有的词不算 —— 那是内容缺口，要写新页，不是补词。
fn ranking_gaps_from(results: &[QueryResultOut]) -> Vec<RankingGap> {
    let mut out = Vec::new();
    for r in results {
        let top = match r.top10.first() {
            Some(t) => t,
            None => continue,
        };
        // 竞争页有这个词
        let mut elsewhere: Vec<String> = Vec::new();
        for h in r.top10.iter().skip(1) {
            for t in h.matched_terms.iter().chain(h.weak_terms.iter()) {
                if !elsewhere.contains(t) {
                    elsewhere.push(t.clone());
                }
            }
        }
        let missing: Vec<String> = top
            .missing_terms
            .iter()
            .filter(|t| elsewhere.contains(t))
            .cloned()
            .collect();
        if missing.is_empty() {
            continue;
        }
        out.push(RankingGap {
            query: r.query.clone(),
            path: top.path.clone(),
            missing_terms: missing,
        });
    }
    out
}

/// 问句词 —— 在缺口这一层不算主题。
///
/// 为什么单独滤：停用词表是保守的（`how` / `what` 都不在里面，
/// 因为 "out" "up" 那种词可能是正文里的内容词）。
/// 但缺口问的是「该写哪一篇文章」——
/// 页面不需要写上 "how" 才算讲了「怎么做」这件事。
/// 把 "how" 报成缺口，是把噪音写进选题单。
const QUESTION_WORDS: &[&str] = &[
    "how", "what", "why", "when", "where", "which", "who", "whom", "whose",
];

/// 从结果里算出内容缺口与缺口主题。
///
/// 缺口 = 至少有一个词全站没出现过（`missing_terms_global` 非空）——
/// 也就是没有任何一篇页面能同时覆盖这条 query 的全部词。
///
/// 停用词吃光的 query 不算缺口：它没有主题，写不出文章来 ——
/// 把「怎么配置」当成一个待写的选题报上去，是噪音不是结论。
fn gaps_from(results: &[QueryResultOut]) -> (Vec<ContentGap>, Vec<GapTopic>) {
    let mut gaps = Vec::new();
    for r in results {
        if r.terms.is_empty() {
            continue;
        }
        let missing: Vec<String> = r
            .missing_terms_global
            .iter()
            .filter(|t| !is_question_word(t))
            .cloned()
            .collect();
        if missing.is_empty() {
            continue;
        }
        gaps.push(ContentGap {
            query: r.query.clone(),
            lang: r.lang.clone(),
            covered_terms: r
                .terms
                .iter()
                .filter(|t| !missing.contains(t))
                .cloned()
                .collect(),
            missing_terms: missing,
        });
    }

    // 按词归并：一个词被几条 query 缺，说明该写的是一篇
    let mut by_term: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for g in &gaps {
        for t in &g.missing_terms {
            let entry = by_term.entry(t.as_str()).or_default();
            if !entry.contains(&g.query) {
                entry.push(g.query.clone());
            }
        }
    }
    let mut topics: Vec<GapTopic> = by_term
        .into_iter()
        // 只收两条以上 query 共用的词。一条 query 缺一个词，那条缺口在
        // `content_gaps` 里已经写得清楚；把它单列成「选题」是灌水 ——
        // 而且像 "vs" 这种词，会把一堆不相干的对比 query 归成一组。
        .filter(|(_, queries)| queries.len() >= 2)
        .map(|(term, queries)| GapTopic {
            term: term.to_string(),
            queries,
        })
        .collect();
    // 缺得最多的词排前面 —— 那是最该写的一篇
    topics.sort_by(|a, b| {
        b.queries
            .len()
            .cmp(&a.queries.len())
            .then_with(|| a.term.cmp(&b.term))
    });
    (gaps, topics)
}

/// 索引了哪些字段 —— 报告的一部分，不是脚注。
///
/// 为什么写出来：报告说「缺 xxx」时，用户第一反应是「工具是不是找错了地方」。
/// 把索引范围摊开，读者才能自己判断这个结论的前提。
///
/// 为什么不索引 meta keywords：搜索引擎 2009 年起就不看它了。
/// 为什么不索引 meta description：它只影响搜索结果的摘要，不影响能不能被检索到。
pub const INDEXED_FIELDS: [&str; 3] = ["title", "headings", "body (incl. image alt text)"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_counts_each_status() {
        let r = Report::summarize(vec![
            QueryResultOut {
                query: "a".into(),
                terms: vec![],
                status: QueryStatus::FullyHit,
                top10: vec![],
                missing_terms_global: vec![],
                weak_terms_global: vec![],
                dropped_terms: vec![],
                lang: "en".into(),
                contested: false,
                contenders: vec![],
            },
            QueryResultOut {
                query: "b".into(),
                terms: vec![],
                status: QueryStatus::PartialHit,
                top10: vec![],
                missing_terms_global: vec![],
                weak_terms_global: vec![],
                dropped_terms: vec![],
                lang: "en".into(),
                contested: false,
                contenders: vec![],
            },
            QueryResultOut {
                query: "c".into(),
                terms: vec![],
                status: QueryStatus::Miss,
                top10: vec![],
                missing_terms_global: vec![],
                weak_terms_global: vec![],
                dropped_terms: vec![],
                lang: "en".into(),
                contested: false,
                contenders: vec![],
            },
        ]);
        assert_eq!(r.summary.total_queries, 3);
        assert_eq!(r.summary.fully_hit, 1);
        assert_eq!(r.summary.partial_hit, 1);
        assert_eq!(r.summary.miss, 1);
    }

    #[test]
    fn report_declares_where_it_searches() {
        let r = Report::summarize(vec![]);
        assert!(r.indexed_fields.contains(&"title".to_string()));
        assert!(r.indexed_fields.contains(&"headings".to_string()));
        assert!(
            r.indexed_fields.iter().any(|f| f.contains("alt text")),
            "{:?}",
            r.indexed_fields
        );
    }

    #[test]
    fn new_signals_default_to_empty_so_old_reports_stay_valid() {
        // 蚕食信号是新增字段：没跑检测时报告不该多出噪音，
        // 反序列化老报告也不该报错。
        let r = Report::summarize(vec![]);
        assert!(r.contested_queries.is_empty());
        assert!(r.overlapping_pages.is_empty());

        let js = serde_json::to_string(&r).unwrap();
        assert!(!js.contains("contested_queries"), "{js}");
        assert!(!js.contains("overlapping_pages"), "{js}");
    }
}
