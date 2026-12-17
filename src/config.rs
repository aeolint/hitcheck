//! 可调参数集中在这里：boost、k1/b、top_k、语言与 tokenizer 的映射。
//!
//! 为什么要单独一层：报告里的分数是 BM25 算出来的，而 BM25 的 k1/b 与字段 boost
//! 决定了分数的含义。把这堆东西散落在建索引和搜索两处，早晚会对不上，
//! 而「索引和查询用同一套参数」是这套工具唯一的正确性前提。

use serde::{Deserialize, Serialize};

/// 单个字段的 BM25 权重。
///
/// 用 f32 而不是 u32：boost 允许 0.5 这种降权。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Boosts {
    pub title: f32,
    pub h1: f32,
    pub h2: f32,
    pub body: f32,
}

impl Default for Boosts {
    fn default() -> Self {
        Self {
            title: 3.0,
            h1: 2.0,
            h2: 1.5,
            body: 1.0,
        }
    }
}

/// BM25 的两个饱和参数。
///
/// k1 控制词频饱和速度（越大越接近线性），b 控制文档长度归一化强度。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bm25Params {
    pub k1: f32,
    pub b: f32,
}

impl Default for Bm25Params {
    fn default() -> Self {
        Self { k1: 1.2, b: 0.75 }
    }
}

/// 一个语言对应的 tokenizer 家族。
///
/// 索引和查询必须用同一个 tokenizer，否则 term 词形对不上，短语查询必挂。
/// 所以这里存的是「家族」而不是具体 tokenizer 实例：实例由 tokenizer 工厂按语言创建。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TokenizerFamily {
    /// tantivy 内置的 simple + lowercaser，适用于拉丁字母语言。
    Simple,
    /// lindera + 中文词典（jieba）。
    Chinese,
    /// lindera + 中文词典（cc-cedict）。
    ///
    /// 与 jieba 分词粒度不同：jieba 对网络新词与专有名词切得更细，
    /// cedict 覆盖更广但粒度偏粗。两种都要留着，因为「同一个词被切成什么」
    /// 直接决定短语查询能不能命中。
    ChineseCedict,
    /// lindera + 日文词典（ipadic）。
    Japanese,
    /// lindera + 韩文词典（ko-dic）。
    Korean,
}

impl TokenizerFamily {
    /// tokenizer 注册名。schema 与查询都靠这个名字找到同一套分词器。
    pub fn name(&self) -> &'static str {
        match self {
            TokenizerFamily::Simple => "tok_simple",
            TokenizerFamily::Chinese => "tok_zh",
            TokenizerFamily::ChineseCedict => "tok_zh_cedict",
            TokenizerFamily::Japanese => "tok_ja",
            TokenizerFamily::Korean => "tok_ko",
        }
    }

    /// 从语言码猜 tokenizer 家族。
    ///
    /// 猜不准就退回 Simple —— 与其猜错导致索引和查询用不同分词，
    /// 不如统一用一套简单分词，让结果至少是可复现的。
    pub fn for_lang(lang: &str) -> Self {
        match lang.to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "zh-tw" | "zh-hans" | "zh-hant" | "chinese" => TokenizerFamily::Chinese,
            "ja" | "jp" | "japanese" => TokenizerFamily::Japanese,
            "ko" | "kr" | "korean" => TokenizerFamily::Korean,
            _ => TokenizerFamily::Simple,
        }
    }
}

/// 语言码归一化：把 zh-CN、ZH、zh_CN 之类都收敛成小写短码，
/// 保证「文档语言」和「字段名后缀」用同一把尺子。
pub fn normalize_lang(lang: &str) -> String {
    let l = lang.trim().to_ascii_lowercase().replace('_', "-");
    match l.as_str() {
        "zh-cn" | "zh-hans" => "zh".to_string(),
        "zh-tw" | "zh-hant" => "zh".to_string(),
        "jp" | "ja-jp" => "ja".to_string(),
        "kr" | "ko-kr" => "ko".to_string(),
        "" => "en".to_string(),
        other => other.to_string(),
    }
}

/// 一次运行的全部可调参数。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// 每条 query 返回几条命中。
    pub top_k: usize,
    /// 字段 boost。
    pub boosts: Boosts,
    /// BM25 参数。
    pub bm25: Bm25Params,
    /// 文档语言 → tokenizer 家族的覆盖表。
    ///
    /// 没列出的语言走 `TokenizerFamily::for_lang` 的默认猜测。
    pub lang_tokenizers: std::collections::BTreeMap<String, TokenizerFamily>,
    /// query 语言的默认值：query 文件本身不标语言时用它。
    pub default_query_lang: String,
    /// 争抢阈值：第二名的分数达到第一名的这个比例，才算「咬得紧」。
    ///
    /// 为什么用比值而不是绝对分差：BM25 的绝对分在不同 query 之间不可比
    /// （query 词越多、文档越长，分数就越大），只有同一条 query 内的分数能比。
    /// 比值把这条 query 内部的相对差距归一化，阈值才有稳定含义。
    pub contest_ratio: f32,
    /// 页面重叠阈值：标题与小标题词集的 Jaccard 相似度超过它就报重叠。
    pub overlap: f32,
    /// 近重复阈值：正文相似度（MinHash 估计）超过它就报近重复。
    ///
    /// 默认 0.8：低于这个数，两篇更可能是「同一主题的不同写法」，
    /// 而正文近乎逐句相同才是真的重复内容。
    pub near_dup: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            top_k: 10,
            boosts: Boosts::default(),
            bm25: Bm25Params::default(),
            lang_tokenizers: Default::default(),
            default_query_lang: "en".to_string(),
            contest_ratio: 0.6,
            overlap: 0.6,
            near_dup: 0.8,
        }
    }
}

impl Config {
    /// 取某个语言的 tokenizer 家族，先查覆盖表再走默认猜测。
    pub fn family_for(&self, lang: &str) -> TokenizerFamily {
        let l = normalize_lang(lang);
        self.lang_tokenizers
            .get(&l)
            .copied()
            .unwrap_or_else(|| TokenizerFamily::for_lang(&l))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_lang_collapses_variants() {
        assert_eq!(normalize_lang("ZH-CN"), "zh");
        assert_eq!(normalize_lang("zh_TW"), "zh");
        assert_eq!(normalize_lang("JA"), "ja");
        assert_eq!(normalize_lang(""), "en");
    }

    #[test]
    fn family_falls_back_to_simple_for_unknown() {
        assert_eq!(TokenizerFamily::for_lang("fr"), TokenizerFamily::Simple);
        assert_eq!(TokenizerFamily::for_lang("zh-CN"), TokenizerFamily::Chinese);
    }

    #[test]
    fn config_override_wins_over_guess() {
        let mut c = Config::default();
        c.lang_tokenizers.insert("zh".into(), TokenizerFamily::Simple);
        assert_eq!(c.family_for("zh"), TokenizerFamily::Simple);
    }
}
