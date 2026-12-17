//! 近重复页面：正文级（body 级）的重复检测。
//!
//! 做法：正文切成词 shingle，算 MinHash 签名，用 banding 找候选对，
//! 再估 Jaccard。相似度超过阈值就报「这两页正文几乎是同一篇」。
//!
//! 为什么不用标题词集（那是 `overlap` 的事）：标题会改，正文不会。
//! 两篇标题不同但正文九成一样，才是真正的重复内容 —— 引擎把它当同一篇看，
//! 自己跟自己抢。
//!
//! 为什么用 MinHash 而不是直接算 Jaccard：直接算是 O(n² × 集合大小)，
//! 一万篇文档跑不动。MinHash 把集合压成固定长度的签名，
//! banding 只比较**可能**相似的候选对。
//!
//! 边界：**这是词面信号，不是语义判断。** 两篇讲同一件事但用词完全不同，
//! 词面看不出来；两篇共享了词但意思不同，词面也看不出来。
//! 我们只说「这两页正文有多像」，不说「搜索引擎会怎么判」。

use std::collections::{BTreeMap, BTreeSet};

use crate::report::types::NearDuplicate;

/// shingle 的长度（词数）。
///
/// 五个词：太短（一两个词）会把排版差异当成内容差异，
/// 太长（一百个词）会让改一句就认不出是同一篇。
const SHINGLE: usize = 5;

/// 签名长度（哈希函数个数）。
///
/// 64 个：估计误差约 1/√64 ≈ 12%。够用 —— 我们报的是「九成一样」这类判断，
/// 不是要精确到 3%。
const NUM_PERM: usize = 64;

/// banding 的段数。每段 NUM_PERM / BANDS 行。
///
/// 16 段 × 4 行：两篇相似度约 0.5 以上就几乎必然会共享一段，
/// 于是 0.8 这个阈值以下的候选不会被漏掉。
const BANDS: usize = 16;

/// 一篇文档的 MinHash 签名。
#[derive(Debug, Clone)]
pub struct Signature {
    pub path: String,
    /// NUM_PERM 个最小哈希值。
    pub sig: Vec<u64>,
}

/// 64 位混合哈希（splitmix64 的 finalizer）。
///
/// 为什么要自己混：Rust 的默认哈希器**每个进程都换种子**（防哈希碰撞攻击），
/// 同一个词在两次运行里哈希值不同 —— 索引就不能复现了，
/// 而这个工具承诺「同样输入两次跑出的报告完全一致」。
fn mix(x: u64, seed: u64) -> u64 {
    let mut z = x.wrapping_add(seed).wrapping_mul(0x9E3779B97F4A7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

/// 一段 shingle 的哈希（FNV-1a）。
///
/// 不足 SHINGLE 个词时按实际词数算 —— 短文档（不足五个词）
/// 也要有签名，不能越界也不能空。
fn shingle_hash(tokens: &[String], start: usize) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for t in tokens[start..].iter().take(SHINGLE) {
        for b in t.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        // 词边界标记：免得 "ab"+"c" 与 "a"+"bc" 撞出同一个哈希
        h ^= 0xff;
    }
    h
}

/// 算一篇文档的 MinHash 签名。
///
/// 词数不足一个 shingle 时（短页面），整篇当一个 shingle ——
/// 短文档之间本来就不该判成近重复，但也不能算出空签名来。
pub fn signature(tokens: &[String]) -> Vec<u64> {
    let mut sig = vec![u64::MAX; NUM_PERM];
    if tokens.is_empty() {
        return sig;
    }
    if tokens.len() < SHINGLE {
        let h = shingle_hash(&tokens, 0);
        for (i, s) in sig.iter_mut().enumerate() {
            *s = mix(h, i as u64);
        }
        return sig;
    }
    for start in 0..=tokens.len() - SHINGLE {
        let h = shingle_hash(tokens, start);
        for (i, s) in sig.iter_mut().enumerate() {
            let v = mix(h, i as u64);
            if v < *s {
                *s = v;
            }
        }
    }
    sig
}

/// 两篇签名相似度的估计值：位置相同的比例。
pub fn similarity(a: &[u64], b: &[u64]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let same = a.iter().zip(b.iter()).filter(|(x, y)| x == y).count();
    same as f32 / a.len() as f32
}

/// 找出正文近重复的页面对。
///
/// banding：把签名切成 BANDS 段，共享同一段的文档才可能是候选。
/// 这是 MinHash 的标准做法 —— 直接两两比较是 O(n² × NUM_PERM)，
/// 一万篇文档要跑几十亿次比较。
pub fn near_duplicate_pairs(docs: &[Signature], threshold: f32) -> Vec<NearDuplicate> {
    let rows_per_band = NUM_PERM / BANDS;
    let mut buckets: BTreeMap<u64, Vec<usize>> = BTreeMap::new();

    for (i, d) in docs.iter().enumerate() {
        for band in 0..BANDS {
            let mut h: u64 = 0xcbf29ce484222325;
            for r in 0..rows_per_band {
                let v = d.sig[band * rows_per_band + r];
                h ^= v;
                h = h.wrapping_mul(0x100000001b3);
            }
            buckets.entry(h).or_default().push(i);
        }
    }

    // 候选对：共享过一段的两篇
    let mut candidates: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (_, members) in buckets.iter() {
        if members.len() < 2 {
            continue;
        }
        for (i, &a) in members.iter().enumerate() {
            for &b in members.iter().skip(i + 1) {
                candidates.insert((a, b));
            }
        }
    }

    let mut out = Vec::new();
    for (a, b) in candidates {
        let sim = similarity(&docs[a].sig, &docs[b].sig);
        if sim >= threshold {
            out.push(NearDuplicate {
                a: docs[a].path.clone(),
                b: docs[b].path.clone(),
                similarity: sim,
            });
        }
    }
    // 相似度高的排前面
    out.sort_by(|x, y| {
        y.similarity
            .partial_cmp(&x.similarity)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| x.a.cmp(&y.a))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<String> {
        text.split_whitespace().map(|s| s.to_string()).collect()
    }

    #[test]
    fn identical_documents_are_near_duplicates() {
        let a = signature(&tokens("webhook retry is a safe way to deliver events"));
        let b = signature(&tokens("webhook retry is a safe way to deliver events"));
        assert_eq!(similarity(&a, &b), 1.0);
    }

    #[test]
    fn different_documents_are_not() {
        let a = signature(&tokens("webhook retry is a safe way to deliver events"));
        let b = signature(&tokens("pricing plans for teams of every size"));
        assert!(similarity(&a, &b) < 0.5);
    }

    #[test]
    fn short_documents_still_get_a_signature() {
        let a = signature(&tokens("hello"));
        assert_eq!(a.len(), NUM_PERM);
        assert_ne!(a[0], u64::MAX);
    }

    #[test]
    fn pairs_below_threshold_are_not_reported() {
        let docs = vec![
            Signature {
                path: "a.md".into(),
                sig: signature(&tokens("webhook retry delivery safety")),
            },
            Signature {
                path: "b.md".into(),
                sig: signature(&tokens("pricing plans for teams")),
            },
        ];
        let pairs = near_duplicate_pairs(&docs, 0.8);
        assert!(pairs.is_empty(), "{pairs:?}");
    }
}
