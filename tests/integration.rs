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
