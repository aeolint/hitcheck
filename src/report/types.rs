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
    /// 被停用词过滤掉的词 —— 帮判断「字面有但被切掉」。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped_terms: Vec<String>,
    /// 这条 query 用的语言。
    pub lang: String,
}

/// 完整报告。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub summary: Summary,
    pub results: Vec<QueryResultOut>,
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
            results,
        }
    }
}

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
                dropped_terms: vec![],
                lang: "en".into(),
            },
            QueryResultOut {
                query: "b".into(),
                terms: vec![],
                status: QueryStatus::PartialHit,
                top10: vec![],
                missing_terms_global: vec![],
                dropped_terms: vec![],
                lang: "en".into(),
            },
            QueryResultOut {
                query: "c".into(),
                terms: vec![],
                status: QueryStatus::Miss,
                top10: vec![],
                missing_terms_global: vec![],
                dropped_terms: vec![],
                lang: "en".into(),
            },
        ]);
        assert_eq!(r.summary.total_queries, 3);
        assert_eq!(r.summary.fully_hit, 1);
        assert_eq!(r.summary.partial_hit, 1);
        assert_eq!(r.summary.miss, 1);
    }
}
