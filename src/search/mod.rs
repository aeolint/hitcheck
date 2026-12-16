pub mod query;
pub mod ranker;

use tantivy::tokenizer::TextAnalyzer;

/// 用某个 analyzer 把文本切成 term 列表。
///
/// 抽成独立函数是为了让「查询侧切词」和「测试里验证切词」走同一条路径，
/// 不会出现「测试用的是另一套切法」这种假绿。
pub fn tokenize_terms(analyzer: &mut TextAnalyzer, text: &str) -> Vec<String> {
    let mut stream = analyzer.token_stream(text);
    let mut out = Vec::new();
    while let Some(token) = stream.next() {
        out.push(token.text.to_string());
    }
    out
}
