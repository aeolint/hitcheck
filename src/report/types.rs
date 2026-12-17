//! 报告的数据结构。serde 的字段名就是对外契约，别随手改。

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
        }
    }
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
