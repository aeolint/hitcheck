//! Query 解析：把一行文本拆成 OR / +AND / "phrase" 三种语义。
//!
//! 为什么不直接用 tantivy 的 QueryParser：
//! tantivy 的语法是 `AND` / `OR` 关键字，没有 `+term` 前缀写法
//! （查证：tantivy-query-grammar 0.27 的词法里只有 AND/OR/NOT/IN 标签）。
//! 而这套工具的查询串是给「不懂检索语法的人」写的，`+` 和引号更符合直觉，
//! 所以自己解析、自己拼 Boolean 树。

use tantivy::query::{AllQuery, BooleanQuery, Occur, PhraseQuery, Query, TermQuery};
use tantivy::schema::{Field, Term};
use tantivy::tokenizer::TextAnalyzer;

/// 解析出的一条 query 的结构。
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedQuery {
    /// 原始 query 文本。
    pub raw: String,
    /// 参与召回的 term（按 query 语言分词后得到，已去重）。
    pub terms: Vec<String>,
    /// 强制词（`+` 前缀）：必须全部命中。
    pub required: Vec<String>,
    /// 短语（引号）：要求位置相邻。
    pub phrases: Vec<Vec<String>>,
    /// 被停用词过滤掉的词（记录下来帮判断「字面有但被切掉」）。
    pub dropped: Vec<String>,
}

/// 一个 query 分句的语义。
#[derive(Debug, Clone, PartialEq)]
enum Clause {
    /// 普通词：OR 语义。
    Term(String),
    /// 强制词：AND 语义。
    Required(String),
    /// 短语：位置相邻。
    Phrase(Vec<String>),
}

/// 把 query 文本切成子句。
///
/// 规则：
/// - `"..."` → 短语（可以和其他子句混在一行里）
/// - `+word` → 强制词
/// - 其余按空白切分 → 普通词
fn split_clauses(input: &str) -> Vec<Clause> {
    let mut clauses = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }

        if c == '"' {
            // 引号内是短语
            i += 1;
            let mut phrase = String::new();
            while i < chars.len() && chars[i] != '"' {
                phrase.push(chars[i]);
                i += 1;
            }
            // 跳过闭引号
            if i < chars.len() {
                i += 1;
            }
            if !phrase.trim().is_empty() {
                clauses.push(Clause::Phrase(
                    phrase.split_whitespace().map(|s| s.to_string()).collect(),
                ));
            }
            continue;
        }

        if c == '+' {
            i += 1;
            let mut word = String::new();
            while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '"' {
                word.push(chars[i]);
                i += 1;
            }
            if !word.is_empty() {
                clauses.push(Clause::Required(word));
            }
            continue;
        }

        // 普通词：吃到下一个空白或引号为止
        let mut word = String::new();
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '"' {
            word.push(chars[i]);
            i += 1;
        }
        if !word.is_empty() {
            clauses.push(Clause::Term(word));
        }
    }

    clauses
}

/// 停用词表。
///
/// 只收英文常见虚词 —— 英文停用词表现成的是一大包（100+ 词），
/// 但对「SEO 关键词命中」这个场景，收太多反而误伤：
/// 用户查 "webhook to" 的时候 "to" 被丢掉是合理的，
/// 但把 "out" "up" 这种也丢掉，会让报告说「缺 up」而用户根本不关心。
/// 所以这里用一张小而保守的表。
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "if", "in", "into", "is", "it",
    "no", "not", "of", "on", "or", "such", "that", "the", "their", "then", "there", "these", "they",
    "this", "to", "was", "will", "with",
];

fn is_stop_word(t: &str) -> bool {
    STOP_WORDS.contains(&t.to_ascii_lowercase().as_str())
}

/// 解析一条 query（不指定语言时用默认语言）。
///
/// `analyzer` 必须是该 query 语言对应的分词器 —— 与建索引时同一套，
/// 否则 term 词形对不上，短语查询必挂。
pub fn parse_query(raw: &str, analyzer: &mut TextAnalyzer) -> ParsedQuery {
    let clauses = split_clauses(raw);

    let mut terms: Vec<String> = Vec::new();
    let mut required: Vec<String> = Vec::new();
    let mut phrases: Vec<Vec<String>> = Vec::new();
    let mut dropped: Vec<String> = Vec::new();

    for clause in clauses {
        match clause {
            Clause::Term(w) => {
                for t in super::tokenize_terms(analyzer, &w) {
                    if is_stop_word(&t) {
                        if !dropped.contains(&t) {
                            dropped.push(t);
                        }
                        continue;
                    }
                    if !terms.contains(&t) {
                        terms.push(t);
                    }
                }
            }
            Clause::Required(w) => {
                for t in super::tokenize_terms(analyzer, &w) {
                    if is_stop_word(&t) {
                        if !dropped.contains(&t) {
                            dropped.push(t);
                        }
                        continue;
                    }
                    if !required.contains(&t) {
                        required.push(t);
                    }
                }
            }
            Clause::Phrase(words) => {
                // 短语整体分词：保留词序，位置信息是短语查询的命门
                let mut toks = Vec::new();
                for w in &words {
                    for t in super::tokenize_terms(analyzer, w) {
                        if is_stop_word(&t) {
                            if !dropped.contains(&t) {
                                dropped.push(t);
                            }
                            continue;
                        }
                        toks.push(t);
                    }
                }
                if !toks.is_empty() {
                    phrases.push(toks);
                }
            }
        }
    }

    ParsedQuery {
        raw: raw.to_string(),
        terms,
        required,
        phrases,
        dropped,
    }
}

/// 把解析结果拼成 tantivy 查询。
///
/// 结构：`所有强制词 AND 所有短语 AND (所有普通词的 OR)`。
/// 普通词部分没有时退化成 `AllQuery`（匹配全部），
/// 否则「只有强制词」的 query 会变成空集。
///
/// boost 在这里生效：每个字段上的 term 查询用 `BoostQuery` 乘上字段权重，
/// 同词在 title 的得分因此高于 body。
pub fn build_query(
    parsed: &ParsedQuery,
    fields: &[Field],
    boosts: &[f32],
) -> Box<dyn Query> {
    let mut must: Vec<(Occur, Box<dyn Query>)> = Vec::new();

    for t in &parsed.required {
        must.push((Occur::Must, field_term_query(t, fields, boosts)));
    }

    for phrase in &parsed.phrases {
        // 短语必须在同一个字段里相邻，所以逐字段建一个 PhraseQuery 再 OR 起来
        let mut per_field: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        for (field, boost) in fields.iter().zip(boosts.iter()) {
            let terms: Vec<Term> = phrase
                .iter()
                .map(|t| Term::from_field_text(*field, t))
                .collect();
            if terms.is_empty() {
                continue;
            }
            per_field.push((
                Occur::Should,
                Box::new(tantivy::query::BoostQuery::new(
                    Box::new(PhraseQuery::new(terms)),
                    *boost,
                )),
            ));
        }
        if per_field.is_empty() {
            continue;
        }
        must.push((Occur::Must, Box::new(BooleanQuery::new(per_field))));
    }

    if !parsed.terms.is_empty() {
        let mut per_field: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        for (field, boost) in fields.iter().zip(boosts.iter()) {
            for t in &parsed.terms {
                per_field.push((
                    Occur::Should,
                    Box::new(tantivy::query::BoostQuery::new(
                        Box::new(TermQuery::new(
                            Term::from_field_text(*field, t),
                            tantivy::schema::IndexRecordOption::WithFreqs,
                        )),
                        *boost,
                    )),
                ));
            }
        }
        must.push((Occur::Must, Box::new(BooleanQuery::new(per_field))));
    } else if parsed.required.is_empty() && parsed.phrases.is_empty() {
        // 一个词都没有（例如全是停用词）→ 匹配全部，避免误报成 miss
        must.push((Occur::Must, Box::new(AllQuery)));
    }

    Box::new(BooleanQuery::new(must))
}

/// 单个词在所有字段上的 OR 查询，字段各自带 boost。
fn field_term_query(term: &str, fields: &[Field], boosts: &[f32]) -> Box<dyn Query> {
    let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
    for (field, boost) in fields.iter().zip(boosts.iter()) {
        clauses.push((
            Occur::Should,
            Box::new(tantivy::query::BoostQuery::new(
                Box::new(TermQuery::new(
                    Term::from_field_text(*field, term),
                    tantivy::schema::IndexRecordOption::WithFreqs,
                )),
                *boost,
            )),
        ));
    }
    Box::new(BooleanQuery::new(clauses))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tantivy::tokenizer::{LowerCaser, RemoveLongFilter, SimpleTokenizer, TextAnalyzer};

    fn analyzer() -> TextAnalyzer {
        TextAnalyzer::builder(SimpleTokenizer::default())
            .filter(RemoveLongFilter::limit(40))
            .filter(LowerCaser)
            .build()
    }

    #[test]
    fn plain_terms_are_or_semantics() {
        let mut a = analyzer();
        let q = parse_query("webhook timeout", &mut a);
        assert_eq!(q.terms, vec!["webhook", "timeout"]);
        assert!(q.required.is_empty());
        assert!(q.phrases.is_empty());
    }

    #[test]
    fn plus_prefix_marks_required() {
        let mut a = analyzer();
        let q = parse_query("+webhook +timeout retry", &mut a);
        assert_eq!(q.required, vec!["webhook", "timeout"]);
        assert_eq!(q.terms, vec!["retry"]);
    }

    #[test]
    fn quotes_make_phrase() {
        let mut a = analyzer();
        let q = parse_query("\"webhook timeout\"", &mut a);
        assert_eq!(q.phrases, vec![vec!["webhook".to_string(), "timeout".to_string()]]);
        assert!(q.terms.is_empty());
    }

    #[test]
    fn stop_words_are_dropped_and_recorded() {
        let mut a = analyzer();
        let q = parse_query("webhook to timeout", &mut a);
        assert_eq!(q.terms, vec!["webhook", "timeout"]);
        assert_eq!(q.dropped, vec!["to"]);
    }

    #[test]
    fn mixed_syntax_parses_all_three_kinds() {
        let mut a = analyzer();
        let q = parse_query("+webhook \"retry policy\" latency", &mut a);
        assert_eq!(q.required, vec!["webhook"]);
        assert_eq!(q.phrases, vec![vec!["retry".to_string(), "policy".to_string()]]);
        assert_eq!(q.terms, vec!["latency"]);
    }
}
