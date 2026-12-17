//! 蚕食检测：页面之间互相抢流量的两个信号。
//!
//! 背景：AEO/SEO 里有个反复出现的现象叫**蚕食（cannibalization）** ——
//! 同一个 query 有好几篇页面都排得上，而搜索引擎与答案引擎只会挑一篇，
//! 其余的页面就等于没有。
//!
//! 两个信号：
//! - **query 级争抢**：同一条 query 的 top-k 里有多篇「咬得紧」。
//! - **页面级重叠**：两篇页面的标题与小标题词集高度重合，它们在抢同一批关键词。
//!
//! 边界（很重要）：
//! - 这是**词面层面**的信号，不是判决。BM25 排第一不等于真会被选中。
//! - **不做语义相似**。共享的是词，不是意思。
//! - 全部从本地索引算，不联网、不查真实排名。
//! - 它不是 duplicate content 检测，也不是 penalty 检测 ——
//!   我们测的是「会不会互相蚕食流量」，不是「搜索引擎会不会罚你」。

pub mod overlap;

use crate::report::types::{Contender, HitDoc};

/// 算出这条 query 的争抢者。
///
/// 判定标准：候选者的分数达到第一名的 `ratio` 倍即算「咬得紧」。
///
/// 为什么用比值：BM25 的绝对分跨 query 不可比 —— query 的词数、文档长度
/// 都会改写分数量级。同一条 query 内部的名次差距才有意义，比值把这件事
/// 归一化，阈值才有稳定含义。
///
/// 为什么第一名与第二名比，而不是两两比：引擎在这条 query 上只会选一篇，
/// 所以「谁跟得上第一名」才是争抢的判据。跟第三名比没意义。
///
/// 返回按分数降序的竞争者（含第一名自己，gap 为 0）。
/// **只有一篇咬得紧时返回空数组** —— 一篇不算争抢：
/// 引擎挑它没别的可选，不存在流量被分走的问题。
pub fn contenders_of(top: &[HitDoc], ratio: f32) -> Vec<Contender> {
    let Some(first) = top.first() else {
        return Vec::new();
    };
    // 第一名分数为 0 的情形：所有候选都并列 0，此时任何比值都没意义，
    // 保守起见不报争抢 —— 「零分并列」不代表它们在抢流量。
    if first.score <= 0.0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    for h in top {
        if h.score <= 0.0 {
            break;
        }
        let rel = h.score / first.score;
        if rel >= ratio {
            out.push(Contender {
                path: h.path.clone(),
                score: h.score,
                gap: first.score - h.score,
            });
        }
    }
    // 只有一篇就是「没人在抢」，报告不该出现这个字段
    if out.len() < 2 {
        return Vec::new();
    }
    out
}

/// 判断这条 query 有没有多篇咬得紧。
///
/// 一篇不算争抢 —— 引擎挑它没别的可选，不存在流量被分走的问题。
pub fn is_contested(top: &[HitDoc], ratio: f32) -> bool {
    !contenders_of(top, ratio).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(path: &str, score: f32) -> HitDoc {
        HitDoc {
            rank: 1,
            path: path.to_string(),
            score,
            matched_terms: vec![],
            missing_terms: vec![],
            weak_terms: vec![],
        }
    }

    #[test]
    fn tight_pair_is_contested() {
        let top = vec![hit("a.md", 10.0), hit("b.md", 8.0)];
        let c = contenders_of(&top, 0.7);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].path, "a.md");
        assert_eq!(c[0].gap, 0.0);
        assert!((c[1].gap - 2.0).abs() < 1e-6, "{c:?}");
        assert!(is_contested(&top, 0.7));
    }

    #[test]
    fn wide_gap_is_not_contested() {
        let top = vec![hit("a.md", 10.0), hit("b.md", 3.0)];
        assert!(contenders_of(&top, 0.7).is_empty());
        assert!(!is_contested(&top, 0.7));
    }

    #[test]
    fn single_hit_is_never_contested() {
        let top = vec![hit("a.md", 10.0)];
        assert!(contenders_of(&top, 0.7).is_empty());
        assert!(!is_contested(&top, 0.7));
    }

    #[test]
    fn empty_top_is_never_contested() {
        assert!(!is_contested(&[], 0.7));
    }

    #[test]
    fn threshold_is_configurable() {
        let top = vec![hit("a.md", 10.0), hit("b.md", 5.0)];
        // 5/10 = 0.5：默认 0.7 不报，放宽到 0.4 就报
        assert!(!is_contested(&top, 0.7));
        assert!(is_contested(&top, 0.4));
    }

    #[test]
    fn third_place_can_contest_too() {
        // 第三名咬得紧也要报：它同样在抢这一批流量
        let top = vec![hit("a.md", 10.0), hit("b.md", 9.0), hit("c.md", 8.0)];
        let c = contenders_of(&top, 0.7);
        assert_eq!(c.len(), 3);
        assert_eq!(c[2].path, "c.md");
    }
}
