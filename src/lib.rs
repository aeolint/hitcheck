//! hitcheck —— 基于 Tantivy 的文档可检索性检测。
//!
//! 定位：只测**词面命中**。给定一批文档和一组 query，用 BM25 跑一遍，
//! 报告每个 query 命中哪些页面、排第几、缺哪些词。
//!
//! 不测排名干预、不测语义、不联网、不做增量。语义层的评估交给另一个工具；
//! 这里的结论只有一个前提 —— 纯词面检索下能不能被找到。

pub mod config;
pub mod contest;
pub mod dup;
pub mod index;
pub mod report;
pub mod search;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tracing::info;

use config::{normalize_lang, Config};
use contest::overlap::HeadingTerms;
use report::types::{ContestedQuery, HitDoc, QueryResultOut, QueryStatus, Report};

/// 跑一次检测。
///
/// 流程固定三步：全量建索引 → 逐条 query 检索 → 组装报告。
/// 每次都重建索引 —— 这不是缺陷，是刻意的：
/// 报告要反映「此刻这批文档」的状态，增量索引做不到这一点。
///
/// 第四步是蚕食检测：在已有结果上再问两个问题
/// ——「这条 query 被几篇抢」与「哪两篇在抢同一批词」。
pub fn run_check(
    docs: &[PathBuf],
    queries: &[QueryInput],
    index_dir: &Path,
    config: &Config,
) -> Result<Report> {
    info!("收集文档...");
    let sources = index::builder::collect_sources(docs, &config.default_query_lang)?;
    info!("共 {} 篇文档", sources.len());

    info!("建索引 -> {}", index_dir.display());
    let (index, hs) = index::builder::build_index(&sources, index_dir, config)?;

    let ranker = search::ranker::Ranker::new(index, hs, config.clone())?;

    let mut results = Vec::with_capacity(queries.len());
    for q in queries {
        let lang = normalize_lang(&q.lang);
        let r = ranker
            .search(&q.text, &lang)
            .with_context(|| format!("检索失败: {}", q.text))?;

        let status = if r.hits.is_empty() {
            QueryStatus::Miss
        } else if r.missing_global.is_empty() {
            QueryStatus::FullyHit
        } else {
            QueryStatus::PartialHit
        };

        let top10: Vec<HitDoc> = r
            .hits
            .iter()
            .enumerate()
            .map(|(i, h)| HitDoc {
                rank: i + 1,
                path: h.path.clone(),
                score: h.score,
                matched_terms: h.matched_terms.clone(),
                missing_terms: h.missing_terms.clone(),
                weak_terms: h.weak_terms.clone(),
            })
            .collect();

        // 蚕食信号一：这条 query 有没有多篇咬得紧。
        // 判定放在这里而不是检索层 —— 它只需要 top-k 的分数，是纯后处理。
        let contenders = contest::contenders_of(&top10, config.contest_ratio);
        let contested = contenders.len() >= 2;

        results.push(QueryResultOut {
            query: q.text.clone(),
            terms: r.parsed.terms.clone(),
            status,
            top10,
            missing_terms_global: r.missing_global.clone(),
            weak_terms_global: r.weak_global.clone(),
            dropped_terms: r.parsed.dropped.clone(),
            lang,
            contested,
            contenders: if contested { contenders } else { Vec::new() },
        });
    }

    let mut report = Report::summarize(results);

    // 顶层汇总：被抢的 query 列表
    report.contested_queries = report
        .results
        .iter()
        .filter(|r| r.contested)
        .map(|r| ContestedQuery {
            query: r.query.clone(),
            contenders: r.contenders.clone(),
        })
        .collect();

    // 蚕食信号二：哪两篇在抢同一批词。
    // 词集从标题与小标题来 —— 这是页面「声称自己讲什么」的地方。
    report.overlapping_pages = contest::overlap::overlapping_pairs(
        &heading_terms(&ranker, &sources),
        config.overlap,
    );

    // 近重复页面：正文级。标题会改，正文不会 ——
    // 两篇标题不同但正文九成一样，才是真正的重复内容。
    report.near_duplicate_pages = dup::near_duplicate_pairs(
        &body_signatures(&ranker, &sources),
        config.near_dup,
    );

    Ok(report)
}

/// 抽出每篇文档正文的 MinHash 签名。
///
/// 与索引同源分词：混用分词器会让「像不像」这件事判错。
fn body_signatures(
    ranker: &search::ranker::Ranker,
    sources: &[index::builder::SourceDoc],
) -> Vec<dup::Signature> {
    sources
        .iter()
        .map(|d| {
            let tokens = ranker.analyze(&d.body, &d.lang);
            dup::Signature {
                path: d.path.clone(),
                sig: dup::signature(&tokens),
            }
        })
        .collect()
}

/// 抽出每篇文档的标题与小标题词集。
///
/// 为什么用文档自己的语言分词器：中文标题用 jieba 切成词、
/// 英文用 simple 切成词，混用会让「同一批词」这件事判错。
/// 与索引、查询同源，分词口径才一致。
fn heading_terms(
    ranker: &search::ranker::Ranker,
    sources: &[index::builder::SourceDoc],
) -> Vec<HeadingTerms> {
    sources
        .iter()
        .map(|d| {
            let text = format!("{} {} {}", d.title, d.h1, d.h2);
            let terms: BTreeSet<String> = ranker
                .analyze(&text, &d.lang)
                .into_iter()
                .collect();
            HeadingTerms {
                path: d.path.clone(),
                terms,
            }
        })
        .collect()
}

/// 一条输入的 query。
#[derive(Debug, Clone)]
pub struct QueryInput {
    /// query 文本。
    pub text: String,
    /// 语言码，决定用哪套 tokenizer 与字段。
    pub lang: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(dir: &Path, name: &str, content: &str) {
        fs::write(dir.join(name), content).unwrap();
    }

    fn cfg() -> Config {
        Config::default()
    }

    #[test]
    fn end_to_end_finds_and_misses() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        fs::create_dir_all(&docs).unwrap();
        write(
            &docs,
            "a.md",
            "# Webhook Guide\n\nWebhook retry with exponential backoff.\n",
        );
        write(&docs, "b.md", "# Other\n\nNothing relevant here.\n");

        let queries = vec![
            QueryInput {
                text: "webhook retry".into(),
                lang: "en".into(),
            },
            QueryInput {
                text: "kubernetes ingress".into(),
                lang: "en".into(),
            },
        ];

        let report = run_check(
            std::slice::from_ref(&docs),
            &queries,
            &tmp.path().join("idx"),
            &cfg(),
        )
        .unwrap();

        assert_eq!(report.summary.total_queries, 2);
        assert_eq!(report.results[0].status, QueryStatus::FullyHit);
        assert_eq!(report.results[1].status, QueryStatus::Miss);
        assert!(report.results[1].top10.is_empty());
        assert_eq!(report.results[1].missing_terms_global, vec!["kubernetes", "ingress"]);
    }

    #[test]
    fn title_scores_higher_than_body() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        fs::create_dir_all(&docs).unwrap();
        // 两篇都含 "retry"，一篇在 title，一篇只在 body
        write(&docs, "title.md", "# Retry policy\n\nbody text\n");
        write(&docs, "body.md", "# Something else\n\nretry happens here\n");

        let queries = vec![QueryInput {
            text: "retry".into(),
            lang: "en".into(),
        }];
        let report = run_check(&[docs], &queries, &tmp.path().join("idx"), &cfg()).unwrap();

        let hits = &report.results[0].top10;
        assert_eq!(hits.len(), 2);
        assert!(hits[0].path.contains("title.md"), "title 命中应排前: {:?}", hits);
        assert!(hits[0].score > hits[1].score);
    }

    #[test]
    fn phrase_requires_adjacency() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        fs::create_dir_all(&docs).unwrap();
        write(&docs, "adjacent.md", "# T\n\nwebhook timeout is the issue\n");
        write(&docs, "apart.md", "# T\n\nwebhook then later timeout\n");

        let queries = vec![QueryInput {
            text: "\"webhook timeout\"".into(),
            lang: "en".into(),
        }];
        let report = run_check(&[docs], &queries, &tmp.path().join("idx"), &cfg()).unwrap();

        let paths: Vec<&str> = report.results[0]
            .top10
            .iter()
            .map(|h| h.path.as_str())
            .collect();
        assert!(paths.iter().any(|p| p.contains("adjacent.md")), "{paths:?}");
        assert!(!paths.iter().any(|p| p.contains("apart.md")), "非相邻不该命中: {paths:?}");
    }

    #[test]
    fn required_terms_narrow_candidates() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        fs::create_dir_all(&docs).unwrap();
        write(&docs, "both.md", "# T\n\nwebhook and timeout\n");
        write(&docs, "one.md", "# T\n\nonly webhook here\n");

        let queries = vec![QueryInput {
            text: "+webhook +timeout".into(),
            lang: "en".into(),
        }];
        let report = run_check(&[docs], &queries, &tmp.path().join("idx"), &cfg()).unwrap();

        let paths: Vec<&str> = report.results[0]
            .top10
            .iter()
            .map(|h| h.path.as_str())
            .collect();
        assert_eq!(paths.len(), 1, "{paths:?}");
        assert!(paths[0].contains("both.md"));
    }

    #[test]
    fn top_k_limits_but_does_not_pad() {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        fs::create_dir_all(&docs).unwrap();
        for i in 0..5 {
            write(&docs, &format!("d{i}.md"), "# T\n\nwebhook content\n");
        }
        let mut c = cfg();
        c.top_k = 3;

        let queries = vec![QueryInput {
            text: "webhook".into(),
            lang: "en".into(),
        }];
        let report = run_check(&[docs], &queries, &tmp.path().join("idx"), &c).unwrap();
        assert_eq!(report.results[0].top10.len(), 3);

        // 候选不足 K 时给实际数
        let docs2 = tmp.path().join("docs2");
        fs::create_dir_all(&docs2).unwrap();
        write(&docs2, "only.md", "# T\n\nwebhook\n");
        let report2 = run_check(&[docs2], &queries, &tmp.path().join("idx2"), &c).unwrap();
        assert_eq!(report2.results[0].top10.len(), 1);
    }
}
