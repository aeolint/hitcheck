//! CLI 入口：薄壳。所有实质逻辑在 lib.rs。
//!
//! 这里只做三件事：解析参数 → 读输入 → 调用 run_check → 打印报告。

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};

use hitcheck::config::{Bm25Params, Boosts, Config, TokenizerFamily};
use hitcheck::report::types::Report;
use hitcheck::{run_check, QueryInput};

#[derive(Parser, Debug)]
#[command(
    name = "hitcheck",
    version,
    about = "基于 Tantivy 的文档可检索性检测 —— 只测词面命中，不测排名、不测语义"
)]
struct Cli {
    /// 文档目录或文件列表（可重复）
    #[arg(long, short = 'd', required = true, value_name = "PATH")]
    docs: Vec<PathBuf>,

    /// 查询文件：一行一条纯文本，或 JSON 数组
    #[arg(long, short = 'q', required = true, value_name = "FILE")]
    queries: PathBuf,

    /// 索引目录（每次运行重建）
    #[arg(long, default_value = "./hitcheck_index", value_name = "DIR")]
    index_dir: PathBuf,

    /// 输出格式
    #[arg(long, value_enum, default_value_t = Format::Json)]
    format: Format,

    /// 每条 query 返回几条命中
    #[arg(long, default_value_t = 10, value_name = "N")]
    top_k: usize,

    /// title 字段 boost
    #[arg(long, default_value_t = 3.0, value_name = "F")]
    boost_title: f32,

    /// h1 字段 boost
    #[arg(long, default_value_t = 2.0, value_name = "F")]
    boost_h1: f32,

    /// h2 字段 boost
    #[arg(long, default_value_t = 1.5, value_name = "F")]
    boost_h2: f32,

    /// body 字段 boost
    #[arg(long, default_value_t = 1.0, value_name = "F")]
    boost_body: f32,

    /// BM25 的 k1
    #[arg(long, default_value_t = 1.2, value_name = "F")]
    k1: f32,

    /// BM25 的 b
    #[arg(long, default_value_t = 0.75, value_name = "F")]
    b: f32,

    /// query 的默认语言（query 文件本身不标语言时用它）
    #[arg(long, default_value = "en", value_name = "LANG")]
    query_lang: String,

    /// 覆盖某个语言的 tokenizer：lang=jieba
    ///
    /// 可重复，形如 `--tokenizer zh=cedict --tokenizer en=simple`。
    /// 值为 simple / jieba / cedict / ipadic / ko-dic。
    #[arg(long = "tokenizer", value_name = "LANG=NAME", value_parser = parse_tokenizer)]
    tokenizer: Vec<(String, TokenizerFamily)>,

    /// 争抢阈值：第二名的分数达到第一名的这个比例，才算「咬得紧」
    ///
    /// 用比值而不是绝对分差：BM25 的绝对分跨 query 不可比，
    /// 只有同一条 query 内部的分数能比。
    #[arg(long, default_value_t = 0.7, value_name = "RATIO")]
    contest_ratio: f32,

    /// 页面重叠阈值：标题与小标题词集的 Jaccard 相似度超过它就报重叠
    #[arg(long, default_value_t = 0.6, value_name = "RATIO")]
    overlap: f32,

    /// 近重复阈值：正文相似度超过它就报近重复页面
    ///
    /// 用比值不用绝对差：正文长度差一截的两篇，相似度天然低，
    /// 绝对差会把「一篇长一篇短」也报成重复。
    #[arg(long, default_value_t = 0.8, value_name = "RATIO")]
    near_dup: f32,

    /// 日志级别
    #[arg(long, default_value = "warn", value_name = "LEVEL")]
    log_level: String,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
enum Format {
    Json,
    Markdown,
}

/// 解析 `--tokenizer zh=jieba`。
fn parse_tokenizer(s: &str) -> Result<(String, TokenizerFamily), String> {
    let (lang, name) = s
        .split_once('=')
        .ok_or_else(|| format!("格式应为 lang=tokenizer，收到: {s}"))?;
    let family = match name.trim().to_ascii_lowercase().as_str() {
        "simple" | "en" | "default" => TokenizerFamily::Simple,
        "jieba" | "zh" => TokenizerFamily::Chinese,
        "cedict" => TokenizerFamily::ChineseCedict,
        "ipadic" | "ja" => TokenizerFamily::Japanese,
        "ko-dic" | "ko" | "kodic" => TokenizerFamily::Korean,
        other => return Err(format!("未知 tokenizer: {other}")),
    };
    Ok((lang.trim().to_string(), family))
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(&cli.log_level)),
        )
        .with_writer(std::io::stderr)
        .init();

    let mut config = Config {
        top_k: cli.top_k,
        boosts: Boosts {
            title: cli.boost_title,
            h1: cli.boost_h1,
            h2: cli.boost_h2,
            body: cli.boost_body,
        },
        bm25: Bm25Params {
            k1: cli.k1,
            b: cli.b,
        },
        default_query_lang: cli.query_lang.clone(),
        contest_ratio: cli.contest_ratio,
        overlap: cli.overlap,
        near_dup: cli.near_dup,
        ..Config::default()
    };
    for (lang, family) in &cli.tokenizer {
        config
            .lang_tokenizers
            .insert(hitcheck::config::normalize_lang(lang), *family);
    }

    let queries = load_queries(&cli.queries, &cli.query_lang)
        .with_context(|| format!("读取查询文件失败: {}", cli.queries.display()))?;

    let report = run_check(&cli.docs, &queries, &cli.index_dir, &config)?;

    let rendered = match cli.format {
        Format::Json => hitcheck::report::json::render(&report)?,
        Format::Markdown => hitcheck::report::markdown::render(&report)?,
    };
    print!("{rendered}");
    Ok(())
}

/// 读查询文件。
///
/// 支持两种形态：
/// - 纯文本：一行一条。`#` 开头是注释（不是 markdown 标题，是配置注释）。
/// - JSON 数组：`["webhook timeout", "+a +b"]` 或 `[{"query": "...", "lang": "zh"}]`。
///
/// 为什么不自动嗅探：JSON 数组的每一行都能被当纯文本读，
/// 自动嗅探会在「query 里带引号」时误判。显式按后缀 `.json` 判断更省心。
fn load_queries(path: &std::path::Path, default_lang: &str) -> Result<Vec<QueryInput>> {
    let raw = std::fs::read_to_string(path)?;

    let is_json = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false);

    if is_json {
        return parse_json_queries(&raw, default_lang);
    }

    let mut out = Vec::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // 行尾的 `  # 注释` 也剥掉：让人能在查询旁边写注释
        let text = match line.find(" #") {
            Some(idx) => line[..idx].trim(),
            None => line,
        };
        if text.is_empty() {
            continue;
        }
        out.push(QueryInput {
            text: text.to_string(),
            lang: default_lang.to_string(),
        });
    }
    Ok(out)
}

/// 解析 JSON 查询。
///
/// 两种元素形态都接受：字符串，或带 `query` / `lang` 的对象。
fn parse_json_queries(raw: &str, default_lang: &str) -> Result<Vec<QueryInput>> {
    let v: serde_json::Value = serde_json::from_str(raw)?;
    let arr = v
        .as_array()
        .context("JSON 查询文件必须是一个数组")?;

    let mut out = Vec::new();
    for item in arr {
        match item {
            serde_json::Value::String(s) => out.push(QueryInput {
                text: s.clone(),
                lang: default_lang.to_string(),
            }),
            serde_json::Value::Object(o) => {
                let text = o
                    .get("query")
                    .and_then(|x| x.as_str())
                    .context("JSON 对象元素必须有 query 字段")?;
                let lang = o
                    .get("lang")
                    .and_then(|x| x.as_str())
                    .unwrap_or(default_lang);
                out.push(QueryInput {
                    text: text.to_string(),
                    lang: lang.to_string(),
                });
            }
            other => anyhow::bail!("JSON 查询元素必须是字符串或对象，收到: {other}"),
        }
    }
    Ok(out)
}

/// 供集成测试引用：把 Report 渲染成 JSON。
pub fn render_json(report: &Report) -> Result<String> {
    hitcheck::report::json::render(report)
}
