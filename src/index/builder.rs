//! 全量建索引：扫目录 → 抽字段 → 按语言路由到对应字段 → 写盘。
//!
//! 每次运行都重建，不做增量。理由很直接：这套工具的价值在于「当前这批文档
//! 在当前这批 query 下长什么样」，增量索引会让人分不清结果反映的是哪一次快照。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tantivy::schema::Schema;
use tantivy::{Index, IndexWriter, TantivyDocument};
use tracing::{debug, info, warn};

use crate::config::{normalize_lang, Config};

use super::extract::{extract, kind_of, DocKind};
use super::schema::{build_schema, HitcheckSchema};
use super::tokenizers::register_tokenizers;

/// 一篇待索引的文档。
pub struct SourceDoc {
    /// 主键：相对路径或 URL。
    pub path: String,
    /// 语言码，决定 tokenizer。
    pub lang: String,
    pub title: String,
    pub h1: String,
    pub h2: String,
    pub body: String,
}

/// 收集待索引的文档列表。
///
/// 目录是递归的；文件列表直接用。
/// 顺序排序是为了让索引的 segment 顺序稳定 —— 同样输入两次跑出的报告应完全一致。
pub fn collect_sources(inputs: &[PathBuf], default_lang: &str) -> Result<Vec<SourceDoc>> {
    let mut files: Vec<PathBuf> = Vec::new();

    for input in inputs {
        if input.is_dir() {
            collect_dir(input, &mut files)?;
        } else if input.is_file() {
            files.push(input.clone());
        } else {
            warn!("路径不存在，跳过: {}", input.display());
        }
    }

    files.sort();
    files.dedup();

    let mut docs = Vec::with_capacity(files.len());
    for file in files {
        // 读不出 UTF-8 的不是文档，是二进制。跳过去，不让整轮检查死在一个
        // 图片或字体上 —— 用户喂进来的是站点目录，里面有图是常态。
        let raw = match std::fs::read_to_string(&file) {
            Ok(raw) => raw,
            Err(e) => {
                warn!("跳过非文本文件: {} ({})", file.display(), e);
                continue;
            }
        };
        let ext = extract(&file, &raw)
            .with_context(|| format!("抽取内容失败: {}", file.display()))?;
        let lang = detect_lang(&file, default_lang);
        docs.push(SourceDoc {
            path: file.to_string_lossy().to_string(),
            lang,
            title: ext.title,
            h1: ext.h1,
            h2: ext.h2,
            body: ext.body,
        });
    }

    Ok(docs)
}

/// 递归收集目录下的可索引文件。
fn collect_dir(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("读取目录失败: {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            // 跳过噪声目录：索引目录本身不该被索引进去
            //
            // 隐藏目录一律跳过（.git / .github / .cache …），但 `.well-known` 留着 ——
            // llms.txt 有时放在那儿，那是给爬虫看的正文，不是噪声。
            if name.starts_with('.') && name != ".well-known" {
                continue;
            }
            if matches!(name, "node_modules" | "target" | ".hitcheck") {
                continue;
            }
            collect_dir(&path, out)?;
        } else if path.is_file() {
            // 隐藏文件跳过：`.git`（裸仓里它是个文件）、`.gitignore`、`.env` ——
            // 它们不是页面，索引进去只会让报告里出现莫名其妙的命中。
            if name.starts_with('.') {
                continue;
            }
            if is_binary(&path) {
                continue;
            }
            let kind = kind_of(&path);
            if matches!(kind, DocKind::Html | DocKind::Markdown | DocKind::Text) {
                out.push(path);
            }
        }
    }
    Ok(())
}

/// 已知是二进制的扩展名。
///
/// 为什么要在遍历时跳过，而不是只靠「读不出 UTF-8 就跳过」：
/// 一个站点目录里有几十张图是常态，逐个报警是噪音。
/// 扩展名判断是廉价的；真的漏网了，后面还有 UTF-8 那一道关。
fn is_binary(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "png" | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "avif"
            | "ico"
            | "bmp"
            | "tiff"
            | "svg"
            | "pdf"
            | "zip"
            | "gz"
            | "xz"
            | "bz2"
            | "zst"
            | "tar"
            | "7z"
            | "rar"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "eot"
            | "mp3"
            | "mp4"
            | "webm"
            | "ogg"
            | "wav"
            | "mov"
            | "avi"
            | "flac"
            | "wasm"
            | "so"
            | "dylib"
            | "dll"
            | "exe"
            | "bin"
            | "class"
            | "jar"
            | "pyc"
    )
}

/// 判断文档语言。
///
/// 优先级：文件名里的语言标记 > 默认值。
/// 为什么不做内容检测：语言检测的准确率在短文档上很差，
/// 猜错会导致整篇文档用错 tokenizer，报告结论直接失效 —— 不如让调用方显式指定。
fn detect_lang(path: &Path, default_lang: &str) -> String {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    for lang in ["zh", "ja", "ko", "en", "fr", "de", "es", "ru"] {
        // 形如 `foo.zh.md` / `foo-zh.md` / `foo_zh.md`
        if name.ends_with(&format!(".{lang}"))
            || name.ends_with(&format!("-{lang}"))
            || name.ends_with(&format!("_{lang}"))
        {
            return normalize_lang(lang);
        }
    }
    normalize_lang(default_lang)
}

/// 建索引并写到磁盘。
///
/// 返回打开的 index 与 schema 描述，供后续查询复用同一套字段映射。
pub fn build_index(docs: &[SourceDoc], index_dir: &Path, config: &Config) -> Result<(Index, HitcheckSchema)> {
    // 每次重建：先清掉旧目录，避免残留 segment 影响结果
    if index_dir.exists() {
        std::fs::remove_dir_all(index_dir)
            .with_context(|| format!("清空旧索引目录失败: {}", index_dir.display()))?;
    }
    std::fs::create_dir_all(index_dir)
        .with_context(|| format!("创建索引目录失败: {}", index_dir.display()))?;

    // 参与索引的语言集合 = 文档里出现过的语言 ∪ 配置里指定过的语言
    let mut langs: Vec<String> = docs.iter().map(|d| d.lang.clone()).collect();
    langs.sort();
    langs.dedup();
    for l in config.lang_tokenizers.keys() {
        if !langs.contains(l) {
            langs.push(l.clone());
        }
    }
    if langs.is_empty() {
        langs.push(normalize_lang(&config.default_query_lang));
    }

    let hs = build_schema(&langs, &config.lang_tokenizers);
    let index = Index::create_in_dir(index_dir, hs.schema.clone())
        .with_context(|| format!("创建索引失败: {}", index_dir.display()))?;

    register_tokenizers(&index)?;
    write_docs(&index, &hs, docs)?;

    Ok((index, hs))
}

/// 把文档写进索引。
fn write_docs(index: &Index, hs: &HitcheckSchema, docs: &[SourceDoc]) -> Result<()> {
    let mut writer: IndexWriter = index
        .writer(50_000_000)
        .context("创建 IndexWriter 失败")?;

    for (i, d) in docs.iter().enumerate() {
        let fields = match hs.fields_for(&d.lang) {
            Some(f) => f,
            None => {
                // 理论上不会发生（langs 收集时已含全部文档语言），但不能 panic
                warn!("未知语言 {}，跳过文档 {}", d.lang, d.path);
                continue;
            }
        };

        let mut doc = TantivyDocument::default();
        doc.add_field_value(hs.path, &d.path);
        doc.add_field_value(hs.lang, &d.lang);
        doc.add_field_value(fields.title, &d.title);
        doc.add_field_value(fields.h1, &d.h1);
        doc.add_field_value(fields.h2, &d.h2);
        doc.add_field_value(fields.body, &d.body);

        writer.add_document(doc).context("写入文档失败")?;

        if (i + 1) % 5000 == 0 {
            debug!("已写入 {} 篇文档", i + 1);
        }
    }

    writer.commit().context("提交索引失败")?;
    writer.wait_merging_threads().context("等待索引合并失败")?;
    info!("索引完成，共 {} 篇文档", docs.len());
    Ok(())
}

/// 打开已有索引（供「只查询不重建」的场景使用）。
pub fn open_index(index_dir: &Path) -> Result<(Index, HitcheckSchema)> {
    let index = Index::open_in_dir(index_dir)
        .with_context(|| format!("打开索引失败: {}", index_dir.display()))?;
    let schema: Schema = index.schema();
    let hs = super::schema::describe_schema(&schema);
    register_tokenizers(&index)?;
    Ok((index, hs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_lang_from_filename() {
        let p = Path::new("docs/guide.zh.md");
        assert_eq!(detect_lang(p, "en"), "zh");
        let p = Path::new("docs/guide.md");
        assert_eq!(detect_lang(p, "en"), "en");
        let p = Path::new("docs/guide-ja.md");
        assert_eq!(detect_lang(p, "en"), "ja");
    }
}
