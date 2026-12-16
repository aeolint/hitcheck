//! 检索与结果组装：跑 BM25、算每篇文档命中了哪些词、标出缺哪些词。
//!
//! 关键区分：**召回**由 Boolean 树决定，**排序**才由 BM25 决定。
//! 候选集 = 至少命中一个 query term 的文档；Top-K 从候选里排，
//! 不塞入未命中的文档，不凑数。

use tantivy::collector::TopDocs;
use tantivy::query::Query;
use tantivy::schema::{Field, Value};
use tantivy::{Index, IndexReader, TantivyDocument};

use crate::config::Config;
use crate::index::schema::{HitcheckSchema, TextKind};

use super::query::{build_query, parse_query, ParsedQuery};

/// 一条 query 的命中结果。
pub struct QueryResult {
    pub parsed: ParsedQuery,
    /// 命中的文档（按分数降序）。
    pub hits: Vec<Hit>,
    /// 整个候选集里都没出现过的词。
    pub missing_global: Vec<String>,
}

/// 一篇命中文档。
pub struct Hit {
    pub path: String,
    pub score: f32,
    pub matched_terms: Vec<String>,
    pub missing_terms: Vec<String>,
}

/// 检索器：持有 index、schema 与各语言的 analyzer。
pub struct Ranker {
    index: Index,
    reader: IndexReader,
    hs: HitcheckSchema,
    config: Config,
}

impl Ranker {
    pub fn new(index: Index, hs: HitcheckSchema, config: Config) -> tantivy::Result<Self> {
        let reader = index.reader()?;
        Ok(Self {
            index,
            reader,
            hs,
            config,
        })
    }

    /// 跑一条 query。
    ///
    /// `lang` 决定用哪套字段与哪个分词器 —— 必须与文档语言一致，
    /// 否则中文 query 会去英文字段里找词，永远 miss。
    pub fn search(&self, raw_query: &str, lang: &str) -> tantivy::Result<QueryResult> {
        let lang = crate::config::normalize_lang(lang);
        let fields = self.hs.fields_for(&lang);
        let Some(fields) = fields else {
            // 索引里没有这个语言的字段 → 这条 query 一定全部 miss
            return Ok(QueryResult {
                parsed: ParsedQuery {
                    raw: raw_query.to_string(),
                    terms: Vec::new(),
                    required: Vec::new(),
                    phrases: Vec::new(),
                    dropped: Vec::new(),
                },
                hits: Vec::new(),
                missing_global: Vec::new(),
            });
        };

        // 分词器：从 index 的 TokenizerManager 取，保证与建索引时是同一个实例配置
        let mut analyzer = self
            .index
            .tokenizers()
            .get(fields.family.name())
            .expect("tokenizer 未注册，建索引时必然已注册");

        let parsed = parse_query(raw_query, &mut analyzer);

        let boost_list = [
            self.config.boosts.title,
            self.config.boosts.h1,
            self.config.boosts.h2,
            self.config.boosts.body,
        ];
        let field_list = fields.all();

        let query: Box<dyn Query> = build_query(&parsed, &field_list, &boost_list);

        let searcher = self.reader.searcher();
        let top = searcher.search(&query, &TopDocs::with_limit(self.config.top_k).order_by_score())?;

        let mut hits = Vec::new();
        let mut global_matched: Vec<String> = Vec::new();

        for (rank, (score, doc_address)) in top.into_iter().enumerate() {
            let doc: TantivyDocument = searcher.doc(doc_address)?;
            let path = crate::index::schema::path_of(&doc, self.hs.path);

            // 逐词检查这篇文档是否命中（title/h1/h2/body 四个字段里任一有即可）
            let (matched, missing) = self.match_terms(&parsed, fields, &doc)?;

            for t in &matched {
                if !global_matched.contains(t) {
                    global_matched.push(t.clone());
                }
            }

            hits.push(Hit {
                path,
                score,
                matched_terms: matched,
                missing_terms: missing,
            });
            let _ = rank;
        }

        // 候选集里都没出现的词 = 全局缺失词
        let all_terms = all_query_terms(&parsed);
        let missing_global: Vec<String> = all_terms
            .into_iter()
            .filter(|t| !global_matched.contains(t))
            .collect();

        Ok(QueryResult {
            parsed,
            hits,
            missing_global,
        })
    }

    /// 判断一篇文档命中了哪些词、缺哪些词。
    ///
    /// 直接看文档的 stored 文本里有没有这个词，而不是再跑一次检索 ——
    /// 报告里的「命中」必须与「读者在页面上看得见这个词」一致，
    /// 而 BM25 分数只说明排序，不说明字面是否出现。
    fn match_terms(
        &self,
        parsed: &ParsedQuery,
        fields: &crate::index::schema::LangFields,
        doc: &TantivyDocument,
    ) -> tantivy::Result<(Vec<String>, Vec<String>)> {
        let mut all_terms = all_query_terms(parsed);

        // 短语里的词也算 query 的词
        for phrase in &parsed.phrases {
            for t in phrase {
                if !all_terms.contains(t) {
                    all_terms.push(t.clone());
                }
            }
        }

        let haystack = self.haystack(fields, doc);

        let mut matched = Vec::new();
        let mut missing = Vec::new();
        for t in &all_terms {
            if haystack.contains(t.as_str()) {
                matched.push(t.clone());
            } else {
                missing.push(t.clone());
            }
        }
        Ok((matched, missing))
    }

    /// 把文档四个文本字段拼成一段小写文本。
    fn haystack(
        &self,
        fields: &crate::index::schema::LangFields,
        doc: &TantivyDocument,
    ) -> String {
        let mut parts = Vec::new();
        for kind in [TextKind::Title, TextKind::H1, TextKind::H2, TextKind::Body] {
            let field: Field = fields.get(kind);
            if let Some(v) = doc.get_first(field) {
                if let Some(s) = v.as_str() {
                    parts.push(s.to_ascii_lowercase());
                }
            }
        }
        parts.join(" ")
    }
}

/// 收集 query 里所有参与判定的词（普通词 + 强制词 + 短语里的词）。
///
/// 短语里的词也要算：否则一条纯短语 query 缺失时，报告里会显示
/// 「无缺失词」却 top10 为空 —— 自相矛盾，读者会以为是自己看错了。
fn all_query_terms(parsed: &ParsedQuery) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in parsed
        .terms
        .iter()
        .chain(parsed.required.iter())
        .chain(parsed.phrases.iter().flatten())
    {
        if !out.contains(t) {
            out.push(t.clone());
        }
    }
    out
}
