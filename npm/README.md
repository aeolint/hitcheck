# hitcheck

**文档可检索性检测 CLI** —— Rust + Tantivy。

给定一批文档与一组 query，每次全量建落盘索引，用 BM25 逐条查，输出每个 query 的
Top-10 命中（命中页 / 缺失词 / 排名）。纯本地、离线、可复现、可进 CI。

**不是搜索引擎**：不测语义、不模拟人工排名干预、不做 server、不做增量、不联网。

## 装

```bash
cargo install hitcheck          # crates.io 上的二进制（跨平台）
```

> npm 包目前只占位：hitcheck 是 Rust 写的，二进制带 CJK 词典有 200 MB 出头，
> 一个 npm 包塞不下。等有了按平台分发的 release，npm 这条路才真正可用。

## 用

```bash
hitcheck --docs ./examples/docs --queries ./examples/queries.txt --format json
hitcheck --docs ./docs --queries ./queries.json --top-k 20 --index-dir ./idx
```

三种 query 写法：普通词（OR）、`+强制词`（AND）、`"短语"`（要求相邻）。

## 文档

输入格式、输出格式、多语言 tokenizer 配置与全部 CLI 参数：
<https://github.com/aeolint/hitcheck>

## License

MIT OR Apache-2.0
