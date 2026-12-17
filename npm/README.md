# hitcheck

**文档可检索性检测 CLI** —— Rust + Tantivy。

给定一批文档与一组 query，每次全量建落盘索引，用 BM25 逐条查，输出每个 query 的
Top-10 命中（命中页 / 缺失词 / 排名），以及**内容缺口**（该写哪一篇新页、该往哪一页补词）。
纯本地、离线、可复现、可进 CI。

**不是搜索引擎**：不测语义、不模拟人工排名干预、不做 server、不做增量、不联网。

## 命令行

```bash
npx hitcheck --docs ./examples/docs --queries ./examples/queries.txt --format json
```

## node 里直接调用

```js
import { check, checkMarkdown } from 'hitcheck';

const report = await check({
  docs: './docs',
  queries: './queries.txt',
  topK: 10,
});

console.log(report.summary);   // { total_queries, fully_hit, partial_hit, miss }
console.log(report.results[0].top10);
console.log(report.content_gaps);  // 全站没页面能答全的 query
console.log(report.gap_topics);    // 缺口按词归并 —— 该写哪一篇
console.log(report.ranking_gaps);  // 排第一的页缺了竞争页有的词
console.log(report.near_duplicate_pages);  // 正文近乎一样的页面

// 阈值也能调（不给就用 CLI 的默认值）
await check({ docs, queries, nearDup: 0.9, overlap: 0.7 });
```

`check()` 返回报告对象；`checkMarkdown()` 返回 Markdown 简报字符串。
底下是同一个 Rust 二进制 —— 逻辑只有一份。

## 装

```bash
npm install hitcheck      # 装的时候自动从 GitHub Release 下对应平台的二进制
```

或者用 crates.io（从源码编译，要 Rust 工具链）：

```bash
cargo install hitcheck
```

> 二进制带 CJK 词典有 200 MB 出头，所以 npm 包里不直接带，改成从
> [GitHub Release](https://github.com/aeolint/hitcheck/releases) 下载（xz 压缩，约 35 MB，
> 校验 sha256）。

## 文档

输入格式、输出格式、多语言 tokenizer 配置与全部 CLI 参数：
<https://github.com/aeolint/hitcheck>

## License

MIT OR Apache-2.0
