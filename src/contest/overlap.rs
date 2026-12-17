//! 页面级重叠：两篇写的是不是同一件事（词面上）。
//!
//! 做法：对每一对文档，算 **title + headings 的词集 Jaccard 相似度**，
//! 超过阈值就报「这两篇在抢同一批词」。
//!
//! 为什么只看 title 与 headings：这两处是页面「声称自己讲什么」的地方。
//! 两篇在这里的词高度重合，就是两篇都声称在回答同一批查询 ——
//! 引擎分流量时必然只挑一个。正文里的重合是正常现象（都提到「API」不算重叠）。
//!
//! 为什么用词集而不是词频：词频差是写作风格的差异，词集重合才是争同一批词。
//! 词集还让中文/英文的粒度差异不至于扭曲结论（jieba 与 simple 切出的
//! 词数不同，但「这两篇讲同一件事」的性质不变）。
//!
//! 边界：**这是词面信号，不是语义判断。** 两篇讲同一件事但用词完全不同，
//! 词面看不出来；两篇共享了词但意思不同，词面也看不出来。
//! 我们只说「这两篇在抢同一批词」，不说「这两篇是重复内容」。

use std::collections::BTreeSet;

use crate::report::types::OverlappingPages;

/// 一篇文档的标题与小标题词集。
#[derive(Debug, Clone)]
pub struct HeadingTerms {
    pub path: String,
    pub terms: BTreeSet<String>,
}

impl HeadingTerms {
    /// 与另一篇的 Jaccard 相似度：交集 / 并集。
    ///
    /// 空词集（标题与小标题都没有）返回 0 —— 没有词就谈不上共享词。
    pub fn jaccard(&self, other: &HeadingTerms) -> f32 {
        let inter = self.terms.intersection(&other.terms).count();
        let union = self.terms.union(&other.terms).count();
        if union == 0 {
            return 0.0;
        }
        inter as f32 / union as f32
    }

    /// 与另一篇共享的词（已排序，便于报告稳定可复现）。
    pub fn shared_with(&self, other: &HeadingTerms) -> Vec<String> {
        self.terms
            .intersection(&other.terms)
            .cloned()
            .collect()
    }
}

/// 找出所有词集高度重合的页面对。
///
/// 相似度严格大于阈值才报 —— 阈值取 0.6 时，「刚好 0.6」不算重合，
/// 避免边界上的抖动造成「这次报下次不报」。
///
/// 结果按相似度降序、同分按路径排序，保证两次运行输出一致。
pub fn overlapping_pairs(docs: &[HeadingTerms], threshold: f32) -> Vec<OverlappingPages> {
    let mut out = Vec::new();
    for i in 0..docs.len() {
        for j in (i + 1)..docs.len() {
            let sim = docs[i].jaccard(&docs[j]);
            if sim > threshold {
                out.push(OverlappingPages {
                    a: docs[i].path.clone(),
                    b: docs[j].path.clone(),
                    similarity: sim,
                    shared_terms: docs[i].shared_with(&docs[j]),
                });
            }
        }
    }
    out.sort_by(|x, y| {
        y.similarity
            .partial_cmp(&x.similarity)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| x.a.cmp(&y.a))
            .then_with(|| x.b.cmp(&y.b))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(path: &str, terms: &[&str]) -> HeadingTerms {
        HeadingTerms {
            path: path.to_string(),
            terms: terms.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn jaccard_of_identical_sets_is_one() {
        let a = doc("a.md", &["webhook", "retry"]);
        let b = doc("b.md", &["webhook", "retry"]);
        assert!((a.jaccard(&b) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn jaccard_of_disjoint_sets_is_zero() {
        let a = doc("a.md", &["webhook"]);
        let b = doc("b.md", &["kafka"]);
        assert_eq!(a.jaccard(&b), 0.0);
    }

    #[test]
    fn jaccard_counts_partial_overlap() {
        // {webhook,retry} ∩ {webhook,timeout} = 1，并集 = 3 → 1/3
        let a = doc("a.md", &["webhook", "retry"]);
        let b = doc("b.md", &["webhook", "timeout"]);
        assert!((a.jaccard(&b) - 1.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn empty_term_set_has_no_similarity() {
        let a = doc("a.md", &[]);
        let b = doc("b.md", &["webhook"]);
        assert_eq!(a.jaccard(&b), 0.0);
    }

    #[test]
    fn highly_overlapping_pair_is_reported() {
        let docs = vec![
            doc("a.md", &["webhook", "retry", "policy"]),
            doc("b.md", &["webhook", "retry", "policy"]),
        ];
        let out = overlapping_pairs(&docs, 0.6);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].a, "a.md");
        assert_eq!(out[0].b, "b.md");
        assert!((out[0].similarity - 1.0).abs() < 1e-6);
        assert_eq!(out[0].shared_terms, vec!["policy", "retry", "webhook"]);
    }

    #[test]
    fn non_overlapping_pair_is_not_reported() {
        let docs = vec![
            doc("a.md", &["webhook", "retry"]),
            doc("b.md", &["kafka", "consumer"]),
        ];
        assert!(overlapping_pairs(&docs, 0.6).is_empty());
    }

    #[test]
    fn threshold_is_respected() {
        // {webhook, retry} ∩ {webhook, timeout} = 1，并集 = 3 → 1/3 ≈ 0.333
        let docs = vec![
            doc("a.md", &["webhook", "retry"]),
            doc("b.md", &["webhook", "timeout"]),
        ];
        assert!(overlapping_pairs(&docs, 0.6).is_empty());
        // 放宽到 0.3 就该报
        assert_eq!(overlapping_pairs(&docs, 0.3).len(), 1);
    }

    #[test]
    fn similarity_just_above_threshold_is_reported() {
        // {a,b,c} ∩ {a,b,d} = 2，并集 = 4 → 0.5；阈值 0.4 时报
        let docs = vec![
            doc("a.md", &["a", "b", "c"]),
            doc("b.md", &["a", "b", "d"]),
        ];
        assert_eq!(overlapping_pairs(&docs, 0.6).len(), 0);
        let out = overlapping_pairs(&docs, 0.4);
        assert_eq!(out.len(), 1);
        assert!((out[0].similarity - 0.5).abs() < 1e-6, "{out:?}");
        assert_eq!(out[0].shared_terms, vec!["a", "b"]);
    }

    #[test]
    fn results_are_sorted_by_similarity_desc() {
        let docs = vec![
            doc("a.md", &["x", "y", "z"]),
            doc("b.md", &["x", "y"]),
            doc("c.md", &["x"]),
        ];
        let out = overlapping_pairs(&docs, 0.0);
        assert_eq!(out.len(), 3);
        assert!(out[0].similarity >= out[1].similarity);
        assert!(out[1].similarity >= out[2].similarity);
    }
}
