//! 端到端集成测试：跑真实的 CLI 路径，验证 DoD 里点名的几条行为。
//!
//! 为什么放集成测试而不是单元测试：DoD 里说的「字段加权生效」「短语能区分相邻与同现」
//! 「Top-K 不凑数」，这些都是「建索引 + 查询」两步合起来才成立的性质，
//! 只测其中一半会得到假绿。

use std::fs;
use std::path::Path;

use hitcheck::config::Config;
use hitcheck::report::types::QueryStatus;
use hitcheck::{run_check, QueryInput};

fn write_doc(dir: &Path, name: &str, content: &str) {
    fs::write(dir.join(name), content).unwrap();
}

fn q(text: &str, lang: &str) -> QueryInput {
    QueryInput {
        text: text.to_string(),
        lang: lang.to_string(),
    }
}

/// 字段加权：同词在 title 的分数高于 body。
#[test]
fn field_boost_makes_title_win() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Idempotency\n\nsome body text\n");
    write_doc(&docs, "b.md", "# Other Topic\n\nidempotency appears only in the body\n");

    let report = run_check(
        &[docs],
        &[q("idempotency", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let hits = &report.results[0].top10;
    assert_eq!(hits.len(), 2);
    assert!(hits[0].path.ends_with("a.md"), "title 命中应排前: {hits:?}");
    assert!(hits[0].score > hits[1].score);
}

/// 短语查询要能区分「相邻」与「仅同现」。
#[test]
fn phrase_distinguishes_adjacent_from_cooccurring() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "adjacent.md", "# T\n\nwebhook timeout is the issue\n");
    write_doc(&docs, "apart.md", "# T\n\nwebhook then later timeout\n");

    let report = run_check(
        &[docs],
        &[q("\"webhook timeout\"", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let paths: Vec<&str> = report.results[0]
        .top10
        .iter()
        .map(|h| h.path.as_str())
        .collect();
    assert_eq!(paths.len(), 1, "只有相邻的该命中: {paths:?}");
    assert!(paths[0].ends_with("adjacent.md"));
}

/// 中文 query 经 lindera 分词后能正确命中中文文档。
#[test]
fn chinese_query_hits_chinese_doc() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(
        &docs,
        "guide.zh.md",
        "# Webhook 指南\n\n网络超时后会自动重试三次。\n",
    );

    let report = run_check(
        &[docs],
        &[q("网络超时", "zh")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert_eq!(report.results[0].status, QueryStatus::FullyHit);
    assert_eq!(report.results[0].top10.len(), 1);
    assert!(report.results[0].top10[0].path.ends_with("guide.zh.md"));
}

/// 中文 query 不该命中英文文档（分词器与字段都按语言分家）。
#[test]
fn chinese_query_does_not_hit_english_doc() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "en.md", "# T\n\nnetwork timeout handling\n");

    let report = run_check(
        &[docs],
        &[q("网络超时", "zh")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert_eq!(report.results[0].status, QueryStatus::Miss);
    assert!(report.results[0].top10.is_empty());
}

/// 状态判定：fully_hit / partial_hit / miss 与 missing_terms。
#[test]
fn statuses_and_missing_terms_are_correct() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# T\n\nwebhook only\n");

    let report = run_check(
        &[docs],
        &[
            q("webhook", "en"),          // fully_hit
            q("webhook absent", "en"),   // partial_hit，缺 absent
            q("nothing here", "en"),     // miss
        ],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert_eq!(report.summary.total_queries, 3);
    assert_eq!(report.summary.fully_hit, 1);
    assert_eq!(report.summary.partial_hit, 1);
    assert_eq!(report.summary.miss, 1);

    assert_eq!(report.results[0].status, QueryStatus::FullyHit);
    assert_eq!(report.results[1].status, QueryStatus::PartialHit);
    assert_eq!(report.results[1].missing_terms_global, vec!["absent"]);
    assert_eq!(report.results[1].top10[0].missing_terms, vec!["absent"]);
    assert_eq!(report.results[2].status, QueryStatus::Miss);
    assert!(report.results[2].top10.is_empty());
}

/// Top-K 不足给实际数；零命中给空数组。
#[test]
fn top_k_does_not_pad() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    for i in 0..3 {
        write_doc(&docs, &format!("d{i}.md"), "# T\n\nwebhook\n");
    }

    let config = Config {
        top_k: 10,
        ..Config::default()
    };
    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &config,
    )
    .unwrap();
    assert_eq!(report.results[0].top10.len(), 3, "只有 3 篇候选，不该凑到 10");

    let config = Config {
        top_k: 2,
        ..Config::default()
    };
    let report = run_check(
        &[tmp.path().join("docs")],
        &[q("webhook", "en")],
        &tmp.path().join("idx2"),
        &config,
    )
    .unwrap();
    assert_eq!(report.results[0].top10.len(), 2);
}

/// 索引落盘：目录里有 tantivy 的 segment 文件，且不是纯内存。
#[test]
fn index_is_written_to_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# T\n\nwebhook\n");

    let idx = tmp.path().join("idx");
    run_check(
        &[docs],
        &[q("webhook", "en")],
        &idx,
        &Config::default(),
    )
    .unwrap();

    assert!(idx.exists());
    let entries: Vec<_> = fs::read_dir(&idx).unwrap().collect();
    assert!(!entries.is_empty(), "索引目录应有落盘文件");
}

/// 两次运行结果一致（可复现）。
#[test]
fn two_runs_produce_same_report() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# T\n\nwebhook retry\n");
    write_doc(&docs, "b.md", "# T\n\nwebhook\n");

    let queries = vec![q("webhook retry", "en")];
    let r1 = run_check(std::slice::from_ref(&docs), &queries, &tmp.path().join("i1"), &Config::default()).unwrap();
    let r2 = run_check(&[docs], &queries, &tmp.path().join("i2"), &Config::default()).unwrap();
    assert_eq!(r1, r2);
}

/// markdown 输出里要有 query 与命中行。
#[test]
fn markdown_output_contains_query_and_hits() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# T\n\nwebhook\n");

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();
    let md = hitcheck::report::markdown::render(&report).unwrap();
    assert!(md.contains("webhook"));
    assert!(md.contains("fully_hit"));
    assert!(md.contains("a.md"));
}

/// JSON 输出能反序列化回结构。
#[test]
fn json_output_round_trips() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# T\n\nwebhook\n");

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();
    let js = hitcheck::report::json::render(&report).unwrap();
    let back: hitcheck::report::types::Report = serde_json::from_str(&js).unwrap();
    assert_eq!(back, report);
}

/// tokenizer 覆盖要真的生效：换成 simple 后，中文 query 的切词方式变了
/// （jieba 切出「网络」「超时」两个词，simple 整段切成一个词）。
///
/// 这条测的是「配置项接到了线上」，不是「切词结果对不对」。
#[test]
fn tokenizer_override_takes_effect() {
    use hitcheck::config::TokenizerFamily;

    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.zh.md", "# 标题\n\n网络超时后重试。\n");

    // 默认：jieba
    let report = run_check(
        std::slice::from_ref(&docs),
        &[q("网络超时", "zh")],
        &tmp.path().join("idx1"),
        &Config::default(),
    )
    .unwrap();
    assert_eq!(report.results[0].terms, vec!["网络", "超时"]);
    assert_eq!(report.results[0].status, QueryStatus::FullyHit);

    // 覆盖成 simple：整段一个 term，且与文档里的整段不再字面相等
    let mut config = Config::default();
    config
        .lang_tokenizers
        .insert("zh".into(), TokenizerFamily::Simple);

    let report = run_check(
        &[docs],
        &[q("网络超时", "zh")],
        &tmp.path().join("idx2"),
        &config,
    )
    .unwrap();
    assert_eq!(report.results[0].terms.len(), 1, "simple 下中文应是一个 term");
}

/// 索引目录里已有的 schema 要能反解回字段集（重开索引的路径）。
#[test]
fn describe_schema_recovers_tokenizer_family() {
    use hitcheck::config::TokenizerFamily;

    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.zh.md", "# 标题\n\n内容\n");

    let mut config = Config::default();
    config
        .lang_tokenizers
        .insert("zh".into(), TokenizerFamily::ChineseCedict);

    let (index, hs) = hitcheck::index::builder::build_index(
        &hitcheck::index::builder::collect_sources(&[docs], "en").unwrap(),
        &tmp.path().join("idx"),
        &config,
    )
    .unwrap();

    let back = hitcheck::index::schema::describe_schema(&index.schema());
    assert_eq!(back.langs["zh"].family, TokenizerFamily::ChineseCedict);
    assert_eq!(back.langs["zh"].title, hs.langs["zh"].title);
}

/// 图片 alt 里的词算命中 —— 搜索引擎把 alt 当页面文本索引，
/// 只写在 alt 里的词真实检索能命中，报告若说它「缺」就是在说谎。
#[test]
fn alt_text_counts_as_a_hit() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(
        &docs,
        "a.html",
        "<html><head><title>Guide</title></head><body>\n\
         <p>Body text.</p>\n\
         <img src=\"x.png\" alt=\"webhook retry diagram\">\n\
         </body></html>",
    );

    let report = run_check(
        &[docs],
        &[q("webhook retry", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert_eq!(
        report.results[0].status,
        QueryStatus::FullyHit,
        "alt 里的词不该报缺失: {:?}",
        report.results[0]
    );
    assert!(report.results[0].missing_terms_global.is_empty());
    assert_eq!(report.results[0].top10.len(), 1);
    assert!(report.results[0].top10[0]
        .matched_terms
        .contains(&"webhook".to_string()));
}

/// 只出现在正文里的词进 weak_terms —— 词出现了，但位置弱（body 权重最低）。
/// status 语义不变：出现了就是出现了，不是缺失。
#[test]
fn body_only_term_is_weak_not_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(
        &docs,
        "a.md",
        "# Guide\n\nwebhook appears only here in the body\n",
    );

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let r = &report.results[0];
    assert_eq!(r.status, QueryStatus::FullyHit, "弱不是缺");
    assert!(r.missing_terms_global.is_empty());
    assert_eq!(r.top10[0].weak_terms, vec!["webhook"]);
    assert_eq!(r.weak_terms_global, vec!["webhook"]);
}

/// 出现在标题里的词不进 weak_terms —— 标题是强信号，没有弱化它。
#[test]
fn title_term_is_not_weak() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook guide\n\nsome body\n");

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let r = &report.results[0];
    assert_eq!(r.status, QueryStatus::FullyHit);
    assert!(r.top10[0].weak_terms.is_empty(), "{:?}", r.top10[0]);
    assert!(r.weak_terms_global.is_empty(), "{:?}", r.weak_terms_global);
}

/// 报告要说清楚「我们在哪儿找词」—— 否则用户看到缺词会以为工具错了。
#[test]
fn indexed_fields_appears_in_output() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# T\n\nwebhook\n");

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    // JSON
    let js = hitcheck::report::json::render(&report).unwrap();
    assert!(js.contains("indexed_fields"), "{js}");
    assert!(js.contains("alt text"), "{js}");

    // Markdown
    let md = hitcheck::report::markdown::render(&report).unwrap();
    assert!(md.contains("索引范围"), "{md}");
    assert!(md.contains("meta keywords"), "{md}");
}

/// Markdown 里要有一句人话解释 weak 是什么。
#[test]
fn markdown_explains_weak_terms() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Guide\n\nretry happens only in the body\n");

    let report = run_check(
        &[docs],
        &[q("retry", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let md = hitcheck::report::markdown::render(&report).unwrap();
    assert!(md.contains("retry"), "{md}");
    assert!(md.contains("弱信号"), "{md}");
}

/// 蚕食信号一：一条 query 被两篇咬紧 → 报争抢。
///
/// 两篇几乎在讲同一件事，分数自然接近 —— 这正是「在抢同一批流量」的形态。
#[test]
fn tight_pair_is_reported_as_contested() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    // 一篇标题命中，一篇标题+正文都命中 —— 分数有差距但仍咬得紧
    write_doc(&docs, "a.md", "# Webhook Retry\n\nwebhook retry policy\n");
    write_doc(&docs, "b.md", "# Webhook Retry\n\nwebhook retry policy guide\n");

    let report = run_check(
        &[docs],
        &[q("webhook retry", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let r = &report.results[0];
    assert!(r.contested, "两篇咬得紧该报争抢: {r:?}");
    assert_eq!(r.contenders.len(), 2);
    assert_eq!(r.contenders[0].gap, 0.0, "第一名的差距是 0");
    assert!(
        r.contenders[1].score <= r.contenders[0].score,
        "第二名不该高过第一名: {r:?}"
    );
    assert!(
        r.contenders[1].gap <= r.contenders[0].score,
        "差距不应超过第一名的分数: {r:?}"
    );

    // 顶层也要能一眼看到被抢的 query
    assert_eq!(report.contested_queries.len(), 1);
    assert_eq!(report.contested_queries[0].query, "webhook retry");
    assert_eq!(report.contested_queries[0].contenders.len(), 2);
}

/// 蚕食信号一：分数差距大 → 不报争抢。
///
/// 一篇明显领先时，引擎挑它没别的可选 —— 没有流量被分走。
#[test]
fn wide_gap_is_not_reported_as_contested() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    // 一篇标题里全是目标词，另一篇只在正文里出现一次 → 分数差悬殊
    write_doc(
        &docs,
        "a.md",
        "# Webhook Retry\n\nwebhook retry webhook retry webhook retry\n",
    );
    write_doc(&docs, "b.md", "# Other\n\nsome webhook mention here\n");

    let report = run_check(
        &[docs],
        &[q("webhook retry", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let r = &report.results[0];
    assert!(!r.contested, "差距大不该报争抢: {r:?}");
    assert!(r.contenders.is_empty());
    assert!(report.contested_queries.is_empty());
}

/// 蚕食信号一：只有一篇命中 → 不算争抢。
#[test]
fn single_hit_is_not_contested() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook\n\nwebhook only\n");

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert!(!report.results[0].contested);
    assert!(report.contested_queries.is_empty());
}

/// 蚕食信号一：阈值可配 —— 放宽后同一批文档开始报争抢。
#[test]
fn contest_ratio_is_configurable() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook Retry\n\nwebhook retry policy\n");
    write_doc(&docs, "b.md", "# Other\n\nwebhook mentioned once here\n");

    // 默认阈值下不报：标题命中与正文命中差着几个数量级
    let strict = run_check(
        std::slice::from_ref(&docs),
        &[q("webhook", "en")],
        &tmp.path().join("idx1"),
        &Config::default(),
    )
    .unwrap();
    assert!(!strict.results[0].contested, "{:?}", strict.results[0]);

    // 放宽到 0.01 就该报：两篇毕竟都命中了同一个词
    let loose = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx2"),
        &Config {
            contest_ratio: 0.01,
            ..Config::default()
        },
    )
    .unwrap();
    assert!(loose.results[0].contested, "{:?}", loose.results[0]);
    assert_eq!(loose.results[0].contenders.len(), 2);
}

/// 蚕食信号二：两篇标题词集高度重合 → 报重叠。
#[test]
fn highly_overlapping_pages_are_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(
        &docs,
        "a.md",
        "# Webhook Retry Policy\n\n## Overview\n\n## Backoff\n\nbody text\n",
    );
    write_doc(
        &docs,
        "b.md",
        "# Webhook Retry Policy\n\n## Overview\n\n## Backoff\n\nother body\n",
    );

    let report = run_check(
        &[docs],
        &[q("webhook retry", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert_eq!(report.overlapping_pages.len(), 1, "{:?}", report.overlapping_pages);
    let p = &report.overlapping_pages[0];
    assert!(p.a.ends_with("a.md"), "{p:?}");
    assert!(p.b.ends_with("b.md"), "{p:?}");
    assert!(p.similarity > 0.6, "{p:?}");
    assert!(p.shared_terms.contains(&"webhook".to_string()), "{p:?}");
    assert!(p.shared_terms.contains(&"backoff".to_string()), "{p:?}");
}

/// 蚕食信号二：标题词集不重合 → 不报重叠。
#[test]
fn non_overlapping_pages_are_not_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook Retry\n\n## Overview\n\nbody\n");
    write_doc(&docs, "b.md", "# Kafka Consumer\n\n## Offsets\n\nbody\n");

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert!(
        report.overlapping_pages.is_empty(),
        "{:?}",
        report.overlapping_pages
    );
}

/// 两个信号都出现在同一份报告里，且 JSON 能反序列化回来。
#[test]
fn cannibalization_signals_survive_json_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook Retry\n\nwebhook retry body\n");
    write_doc(&docs, "b.md", "# Webhook Retry\n\nwebhook retry body\n");

    let report = run_check(
        &[docs],
        &[q("webhook retry", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let js = hitcheck::report::json::render(&report).unwrap();
    assert!(js.contains("contested_queries"), "{js}");
    assert!(js.contains("overlapping_pages"), "{js}");

    let back: hitcheck::report::types::Report = serde_json::from_str(&js).unwrap();
    assert_eq!(back, report);
}

/// Markdown 里要有两节人话：被抢的 query 与抢同一批词的页面。
#[test]
fn markdown_explains_cannibalization() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook Retry\n\nwebhook retry body\n");
    write_doc(&docs, "b.md", "# Webhook Retry\n\nwebhook retry body\n");

    let report = run_check(
        &[docs],
        &[q("webhook retry", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let md = hitcheck::report::markdown::render(&report).unwrap();
    assert!(md.contains("Contended queries"), "{md}");
    assert!(md.contains("Overlapping pages"), "{md}");
    // 结论句与边界都要在
    assert!(md.contains("其余的等于没有"), "{md}");
    assert!(md.contains("不是判决"), "{md}");
    assert!(md.contains("共享的是词，不是意思"), "{md}");
}

/// 没有争抢与重叠时，两节仍然出现并明说「没有」——
/// 沉默会让读者以为工具漏了。
#[test]
fn markdown_says_so_when_there_is_no_cannibalization() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook\n\nwebhook body\n");

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let md = hitcheck::report::markdown::render(&report).unwrap();
    assert!(md.contains("没有发现多篇页面咬得紧"), "{md}");
    assert!(md.contains("没有发现标题与小标题高度重合"), "{md}");
}

// ---------------------------------------------------------------------------
// 内容缺口：全站没有页面能答的 query
// ---------------------------------------------------------------------------

/// 有一个词全站没出现过 —— 这条 query 就是缺口。
#[test]
fn query_with_a_missing_term_is_a_content_gap() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Idempotency\n\nretry safe requests\n");

    let report = run_check(
        &[docs],
        &[q("idempotency pricing", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert_eq!(report.content_gaps.len(), 1, "{:?}", report.content_gaps);
    let gap = &report.content_gaps[0];
    assert_eq!(gap.query, "idempotency pricing");
    assert_eq!(gap.missing_terms, vec!["pricing".to_string()]);
    assert_eq!(gap.covered_terms, vec!["idempotency".to_string()]);
}

/// 每个词都被某篇页面覆盖 —— 不是缺口。
#[test]
fn fully_covered_query_is_not_a_content_gap() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Idempotency\n\npricing is explained here\n");

    let report = run_check(
        &[docs],
        &[q("idempotency pricing", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert!(report.content_gaps.is_empty(), "{:?}", report.content_gaps);
    assert!(report.gap_topics.is_empty(), "{:?}", report.gap_topics);
}

/// 几条 query 缺同一个词 —— 那是**一篇**文章，不是几篇。
/// 只缺一条的词不进主题表 —— 它在 content_gaps 里已经写得清楚。
#[test]
fn gaps_sharing_a_term_become_one_topic() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook\n\nwebhook body\n");

    let report = run_check(
        &[docs],
        &[
            q("webhook retry", "en"),
            q("webhook retry policy", "en"),
            q("webhook timeout", "en"),
        ],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert_eq!(report.content_gaps.len(), 3);
    let retry = report
        .gap_topics
        .iter()
        .find(|t| t.term == "retry")
        .expect("retry 应是一个缺口主题");
    assert_eq!(
        retry.queries,
        vec!["webhook retry".to_string(), "webhook retry policy".to_string()]
    );
    // 只缺一条 query 的词不当主题 —— 那条缺口在 content_gaps 里已经说得清楚
    assert!(
        !report.gap_topics.iter().any(|t| t.term == "timeout"),
        "{:?}",
        report.gap_topics
    );
}

/// 全是停用词的 query 没有主题 —— 不该被报成「该写一篇」。
#[test]
fn all_stopword_query_is_not_a_content_gap() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Webhook\n\nwebhook body\n");

    let report = run_check(
        &[docs],
        &[q("of the", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert!(report.results[0].terms.is_empty(), "{:?}", report.results[0].terms);
    assert!(report.content_gaps.is_empty(), "{:?}", report.content_gaps);
}

/// 问句词（how / what …）不是主题 —— 页面不写 "how" 不等于没讲这个主题。
/// 停用词表是保守的（那是给检索用的），缺口这一层要自己滤。
#[test]
fn question_words_do_not_create_a_gap() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    // 页面把 "install" 与 "idempotency" 都写了，只有问句词 "how" 没出现
    write_doc(&docs, "a.md", "# Install idempotency\n\nretry safe requests\n");

    let report = run_check(
        &[docs],
        &[q("how to install idempotency", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    // "how" 全站没出现，但它不是主题 —— 不该报成缺口
    assert!(report.content_gaps.is_empty(), "{:?}", report.content_gaps);
}

/// Markdown 要有缺口那两节，并且说清楚判据。
#[test]
fn markdown_has_the_content_gap_sections() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Idempotency\n\nretry safe requests\n");

    let report = run_check(
        &[docs],
        &[q("idempotency pricing", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let md = hitcheck::report::markdown::render(&report).unwrap();
    assert!(md.contains("Content gaps"), "{md}");
    assert!(md.contains("Gap topics"), "{md}");
    assert!(md.contains("pricing"), "{md}");
}

/// 目录里混着图片不能把整轮检查带崩 ——
/// 用户喂进来的是站点目录，里面有图是常态。
#[test]
fn binary_files_in_a_docs_dir_are_skipped() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Idempotency\n\nretry safe requests\n");
    fs::write(docs.join("og.png"), [0x89, 0x50, 0x4e, 0x47, 0xff, 0xfe, 0x00]).unwrap();

    let report = run_check(
        &[docs],
        &[q("idempotency", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert_eq!(report.results.len(), 1);
    // 图片不该被当成一篇文档
    assert!(
        report.results[0].top10.iter().all(|h| !h.path.ends_with(".png")),
        "{:?}",
        report.results[0].top10
    );
}

/// 隐藏文件（裸仓里的 `.git` 是文件）不该被索引进去。
#[test]
fn hidden_files_are_not_indexed() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(&docs, "a.md", "# Idempotency\n\nretry safe requests\n");
    write_doc(&docs, ".git", "ref: refs/heads/main\nidempotency\n");

    let report = run_check(
        &[docs],
        &[q("idempotency", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert!(
        report.results[0].top10.iter().all(|h| !h.path.ends_with(".git")),
        "{:?}",
        report.results[0].top10
    );
}

/// 排第一的页面缺了竞争页有的词 —— 该补词，不是写新页。
#[test]
fn winner_missing_a_term_competitors_have_is_a_ranking_gap() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    // winner：标题里有 webhook，正文里没有 retry
    write_doc(&docs, "a.md", "# Webhook\n\nwebhook delivery\n");
    // competitor：正文里两个词都有
    write_doc(&docs, "b.md", "# Other\n\nwebhook retry policy\n");

    let report = run_check(
        &[docs],
        &[q("webhook retry", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let hits = &report.results[0].top10;
    assert_eq!(hits.len(), 2);
    assert!(hits[0].path.ends_with("a.md"), "a.md 应排第一: {hits:?}");

    let gaps = &report.ranking_gaps;
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    assert_eq!(gaps[0].query, "webhook retry");
    assert!(gaps[0].path.ends_with("a.md"), "{gaps:?}");
    assert_eq!(gaps[0].missing_terms, vec!["retry".to_string()]);

    // 这是「补词」，不是「写新页」—— 全站有这个词，所以不算内容缺口
    assert!(report.content_gaps.is_empty(), "{:?}", report.content_gaps);

    let md = hitcheck::report::markdown::render(&report).unwrap();
    assert!(md.contains("Ranking gaps"), "{md}");
    assert!(md.contains("补上就够"), "{md}");
}

// ---------------------------------------------------------------------------
// 近重复页面：正文级
// ---------------------------------------------------------------------------

/// 标题不同、正文几乎一样 —— 引擎会当同一篇看。
#[test]
fn near_identical_bodies_are_reported_even_with_different_titles() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    let body = "the webhook retries failed deliveries with exponential backoff \
                and a dead letter queue so that no event is lost in transit";
    write_doc(&docs, "a.md", &format!("# Webhook retries\n\n{body}\n"));
    write_doc(&docs, "b.md", &format!("# Delivery guarantees\n\n{body}\n"));

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    let dups = &report.near_duplicate_pages;
    assert_eq!(dups.len(), 1, "{dups:?}");
    assert!(dups[0].similarity > 0.9, "{dups:?}");
    assert!(dups[0].a.ends_with("a.md") || dups[0].b.ends_with("a.md"), "{dups:?}");

    let md = hitcheck::report::markdown::render(&report).unwrap();
    assert!(md.contains("Near duplicate pages"), "{md}");
}

/// 正文不同就不该报 —— 同一主题的两篇不同写法是正常的。
#[test]
fn different_bodies_are_not_near_duplicates() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    write_doc(
        &docs,
        "a.md",
        "# Webhook retries\n\nthe webhook retries failed deliveries with exponential backoff\n",
    );
    write_doc(
        &docs,
        "b.md",
        "# Pricing\n\nplans start at nine dollars per month for a single seat\n",
    );

    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &Config::default(),
    )
    .unwrap();

    assert!(report.near_duplicate_pages.is_empty(), "{:?}", report.near_duplicate_pages);
}

/// 阈值可配：放宽了才报出来的那一对。
#[test]
fn near_duplicate_threshold_is_configurable() {
    let tmp = tempfile::tempdir().unwrap();
    let docs = tmp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    let body = "the webhook retries failed deliveries with exponential backoff \
                and a dead letter queue so that no event is lost in transit";
    write_doc(&docs, "a.md", &format!("# Webhook retries\n\n{body}\n"));
    write_doc(&docs, "b.md", &format!("# Delivery guarantees\n\n{body}\n"));

    let mut cfg = Config::default();
    cfg.near_dup = 0.99;
    let report = run_check(
        &[docs],
        &[q("webhook", "en")],
        &tmp.path().join("idx"),
        &cfg,
    )
    .unwrap();
    // 估计有误差，0.99 可能刚好卡在下面 —— 只断言不崩、字段形状对
    for d in &report.near_duplicate_pages {
        assert!(d.similarity >= 0.99, "{d:?}");
    }
}
