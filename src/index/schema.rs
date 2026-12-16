//! Schema 定义：字段、boost、以及「一份文档用哪套字段」。
//!
//! 为什么要按语言开多套字段：tantivy 的一个字段只能挂一个 tokenizer，
//! 而中文要 jieba、日文要 ipadic、英文要 simple + lowercase。
//! 想要「索引和查询用同一套分词」，就只能让不同语言的文档落在不同名字的字段上：
//! `title@zh` / `title@en` / `body@zh` …
//! 查询时按 query 的语言选同一套字段名，两边天然对齐。

use tantivy::schema::{
    Field, IndexRecordOption, Schema, TextFieldIndexing, TextOptions, Value,
};

use crate::config::TokenizerFamily;

/// 文本字段的种类。
///
/// h1/h2 分开而不是合成一个字段：任务书要求 h1 ×2.0、h2 ×1.5，
/// boost 是作用在字段上的，合成一个字段就没法分别加权。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Title,
    H1,
    H2,
    Body,
}

impl TextKind {
    /// 字段名前缀（不含语言后缀）。
    pub fn prefix(&self) -> &'static str {
        match self {
            TextKind::Title => "title",
            TextKind::H1 => "h1",
            TextKind::H2 => "h2",
            TextKind::Body => "body",
        }
    }
}

/// 全部文本字段种类，顺序固定（schema 构建要可复现）。
pub const TEXT_KINDS: [TextKind; 4] = [TextKind::Title, TextKind::H1, TextKind::H2, TextKind::Body];

/// 字段名的分隔符。用 `@` 是因为它不会出现在正常路径里，
/// 而且能被 tantivy 的 `get_field` 直接查。
pub const LANG_SEP: char = '@';

/// 拼出某个语言下某个字段的名字。
pub fn field_name(kind: TextKind, lang: &str) -> String {
    format!("{}{}{}", kind.prefix(), LANG_SEP, lang)
}

/// 一套「某语言下的字段集合」。
#[derive(Debug, Clone)]
pub struct LangFields {
    pub lang: String,
    pub family: TokenizerFamily,
    pub title: Field,
    pub h1: Field,
    pub h2: Field,
    pub body: Field,
}

impl LangFields {
    /// 按种类取字段。
    pub fn get(&self, kind: TextKind) -> Field {
        match kind {
            TextKind::Title => self.title,
            TextKind::H1 => self.h1,
            TextKind::H2 => self.h2,
            TextKind::Body => self.body,
        }
    }

    /// 这套字段里的全部文本字段，供查询时构造 Boolean 树。
    pub fn all(&self) -> Vec<Field> {
        TEXT_KINDS.iter().map(|k| self.get(*k)).collect()
    }
}

/// 建好的 schema + 各语言的字段映射。
pub struct HitcheckSchema {
    pub schema: Schema,
    /// 主键字段（不参与打分，只作标识）。
    pub path: Field,
    /// 语言码字段（用于分组/排查，不参与打分）。
    pub lang: Field,
    /// 语言 → 字段集合。
    pub langs: std::collections::BTreeMap<String, LangFields>,
}

impl HitcheckSchema {
    /// 查某个语言的字段集合；没有就退回 `en`。
    pub fn fields_for(&self, lang: &str) -> Option<&LangFields> {
        self.langs.get(lang)
    }
}

/// 按给定语言列表建 schema。
///
/// `lang_list` 里每个语言会生成 4 个文本字段，全部带上位置信息
/// （`WithFreqsAndPositions`）—— 没有位置信息短语查询就退化成词袋。
///
/// 注意：boost 不在这里生效。tantivy 的 schema 里没有「字段权重」这个东西，
/// 权重是查询时用 `BoostQuery` 乘上去的（见 `search::query`）。
/// 放在 schema 层会让人误以为改 boost 需要重建索引 —— 其实不用。
pub fn build_schema(lang_list: &[String], families: &std::collections::BTreeMap<String, TokenizerFamily>) -> HitcheckSchema {
    let mut builder = Schema::builder();

    let path = builder.add_text_field("path", TextOptions::default().set_stored());
    let lang = builder.add_text_field("lang", TextOptions::default().set_stored());

    let mut langs = std::collections::BTreeMap::new();

    for lang_name in lang_list {
        let family = families
            .get(lang_name)
            .copied()
            .unwrap_or_else(|| TokenizerFamily::for_lang(lang_name));
        let mut make = |kind: TextKind| {
            let options = TextOptions::default()
                .set_indexing_options(
                    TextFieldIndexing::default()
                        .set_tokenizer(family.name())
                        .set_index_option(IndexRecordOption::WithFreqsAndPositions),
                )
                .set_stored();
            builder.add_text_field(&field_name(kind, lang_name), options)
        };
        let title = make(TextKind::Title);
        let h1 = make(TextKind::H1);
        let h2 = make(TextKind::H2);
        let body = make(TextKind::Body);
        langs.insert(
            lang_name.clone(),
            LangFields {
                lang: lang_name.clone(),
                family,
                title,
                h1,
                h2,
                body,
            },
        );
    }

    HitcheckSchema {
        schema: builder.build(),
        path,
        lang,
        langs,
    }
}

/// 从 tokenizer 注册名反查家族。
fn family_by_name(name: &str) -> TokenizerFamily {
    match name {
        "tok_simple" => TokenizerFamily::Simple,
        "tok_zh" => TokenizerFamily::Chinese,
        "tok_zh_cedict" => TokenizerFamily::ChineseCedict,
        "tok_ja" => TokenizerFamily::Japanese,
        "tok_ko" => TokenizerFamily::Korean,
        _ => TokenizerFamily::Simple,
    }
}

/// 从已存在的 schema 反解出各语言的字段集合。
///
/// 索引目录可能被上一次运行留下，字段集合必须能重建，
/// 否则「同一目录 + 同一配置」跑两次结果会不一致。
///
/// tokenizer 家族从 schema 里存的 tokenizer 名反查，而不是重新猜 ——
/// 猜的话，`--tokenizer zh=cedict` 这样的覆盖会在重开索引时丢掉，
/// 索引与查询就会用上两套分词，短语查询必挂。
pub fn describe_schema(schema: &Schema) -> HitcheckSchema {
    let path = schema
        .get_field("path")
        .expect("schema 缺 path 字段，说明索引目录与本版本不兼容");
    let lang = schema
        .get_field("lang")
        .expect("schema 缺 lang 字段，说明索引目录与本版本不兼容");

    let mut langs = std::collections::BTreeMap::new();
    for (field, entry) in schema.fields() {
        let name = schema.get_field_name(field);
        let Some((prefix, lang_name)) = name.split_once(LANG_SEP) else {
            continue;
        };

        // tokenizer 名从字段的 TextOptions 里取
        let family = match entry.field_type() {
            tantivy::schema::FieldType::Str(opts) => {
                family_by_name(opts.get_indexing_options().map(|i| i.tokenizer()).unwrap_or(""))
            }
            _ => TokenizerFamily::for_lang(lang_name),
        };

        let entry = langs
            .entry(lang_name.to_string())
            .or_insert_with(|| LangFields {
                lang: lang_name.to_string(),
                family,
                title: Field::from_field_id(u32::MAX),
                h1: Field::from_field_id(u32::MAX),
                h2: Field::from_field_id(u32::MAX),
                body: Field::from_field_id(u32::MAX),
            });
        let kind = match prefix {
            "title" => TextKind::Title,
            "h1" => TextKind::H1,
            "h2" => TextKind::H2,
            "body" => TextKind::Body,
            _ => continue,
        };
        let slot = match kind {
            TextKind::Title => &mut entry.title,
            TextKind::H1 => &mut entry.h1,
            TextKind::H2 => &mut entry.h2,
            TextKind::Body => &mut entry.body,
        };
        *slot = field;
    }

    HitcheckSchema {
        schema: schema.clone(),
        path,
        lang,
        langs,
    }
}

/// 从文档里取回 path 字符串。
pub fn path_of(doc: &tantivy::TantivyDocument, field: Field) -> String {
    doc.get_first(field)
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_has_one_field_set_per_lang() {
        let langs = vec!["en".to_string(), "zh".to_string()];
        let hs = build_schema(&langs, &Default::default());
        assert_eq!(hs.langs.len(), 2);
        assert!(hs.schema.get_field("title@zh").is_ok());
        assert!(hs.schema.get_field("body@en").is_ok());
        assert!(hs.schema.get_field("title@ja").is_err());
    }

    #[test]
    fn describe_schema_round_trips() {
        let langs = vec!["en".to_string(), "zh".to_string()];
        let hs = build_schema(&langs, &Default::default());
        let back = describe_schema(&hs.schema);
        assert_eq!(back.langs.len(), 2);
        assert_eq!(back.langs["zh"].title, hs.langs["zh"].title);
        assert_eq!(back.langs["en"].body, hs.langs["en"].body);
    }
}
