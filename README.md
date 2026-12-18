# hitcheck

> **这个项目已经并进 [AEOLint](https://github.com/aeolint/aeolint)（2026-12-19）。**
>
> 词面层（BM25 索引 + 覆盖面判断）现在是 AEOLint 的一个模块：
> `aeolint scan <url> --query "…"` 在抓下来的页面上建索引、跑 query，
> 说清谁被检索到、命中了哪些词、缺哪些词，并据此判覆盖面。
>
> 本仓保留，是为了不打断已经装了它的人（crates.io 与 npm 上的包还在）。
> **新东西别在这里加了** —— 词面层的代码现在在
> [`aeolint/aeolint/crates/aeolint/src/lexical/`](https://github.com/aeolint/aeolint/tree/main/crates/aeolint/src/lexical)。

**基于 Tantivy 的文档可检索性检测 CLI。**

给定一批文档和一组 query，每次运行全量建落盘索引，用 BM25 逐条查询，
为每个 query 输出 Top-10 命中文档（命中页 / 缺失词 / 排名），形成可检索性报告。

纯本地、离线、可复现、可进 CI。

---

## 定位：它测什么，不测什么

hitcheck 测的是**词面可检索性**：在你的这批文档里，纯 BM25 词面检索能不能命中某个关键词，
排第几，缺哪些词，以及**几篇页面在互相抢同一批流量**（蚕食检测）。

它**不是**：

| 不是 | 因为 |
|---|---|
| 搜索引擎 | 不做召回优化、不做查询改写、不做排序学习 |
| 排名/权威度工具 | 没有 PageRank、没有外链权重、没有域名权威、不模拟人工干预 |
| 语义工具 | 只做 lexical（词面/BM25）层；语义相似度交给另一个工具 |
| 浏览器 | 不做真实渲染，只索引喂进来的文本（见下） |
| 链接检查器 | 链接存活检查属于另一个工具，不在这里 |
| schema 检测器 | 不测富媒体结果、结构化数据是否被搜索引擎采用 |
| 重复内容/惩罚检测 | 蚕食检测测的是「会不会互相抢流量」，不是「搜索引擎会不会罚你」 |

**lint 的宾语是文档/页面的可检索性，不是 query。**

---

## 安装与构建

```bash
cargo build --release
```

依赖全部是 Rust 原生：tantivy、lindera。零 C FFI、零 Apple Framework，可纯 Rust 交叉编译。

---

## 快速开始

```bash
cargo run -- --docs ./examples/docs --queries ./examples/queries.txt --format json
```

仓库里自带可直接跑的样例：

- `examples/docs/` —— 4 篇示例文档（英文 Markdown、英文 HTML、中文 Markdown）
- `examples/queries.txt` —— 5 条纯文本 query（覆盖 OR / +AND / "phrase" / miss / partial）
- `examples/queries.json` —— 6 条 JSON query（含中文，演示每条 query 单独指定语言）

Markdown 输出：

```bash
cargo run -- --docs ./examples/docs --queries ./examples/queries.txt --format markdown
```

---

## 输入格式

### 文档集

`--docs` 可给目录（递归）或文件列表，可重复。支持的扩展名：

| 扩展名 | 处理方式 |
|---|---|
| `.html` `.htm` `.xhtml` | 抽 `<title>`、`<h1>`、`<h2>`、正文纯文本、图片 alt 文本 |
| `.md` `.markdown` `.mdx` | 抽 ATX / Setext 标题，其余当正文，含 `![alt](url)` 的 alt 文本 |
| 其他 | 纯文本：第一行当标题，其余当正文 |

**索引哪些字段**：title、小标题（h1/h2）、正文与图片 alt 文本。

**不索引 meta keywords 与 meta description。** meta keywords 搜索引擎 2009 年起就不看了；
meta description 只影响搜索结果里显示的摘要，不影响能不能被检索到。
报告里每个结果都带 `indexed_fields` 字段，说明「我们在哪儿找词」——
不然看到「缺 xxx」会以为工具找错了地方。

**图片 alt 文本进索引。** 搜索引擎把 alt 当作页面文本索引（图片是链接时 alt 还充当锚文本），
所以只写在 alt 里的词真实检索能命中 —— 报告若说它「缺」就是在说谎。
HTML 的 `<img alt>` / `<area alt>` 与 Markdown 的 `![alt](url)` 都收进正文（正文级，不单开字段）。
空 alt（`alt=""`）不收 —— 那是「装饰性图片」的意思。

**HTML 只抽可见文本。** `<script>` / `<style>` / `<noscript>` / `<template>` / `<svg>`
的整棵子树会被跳过 —— 它们常含大量标识符词（`webpack`、`config`），
留在索引里会让「你的页面其实提到了 webpack」变成假阳性。

**渲染内容由调用方保证。** 本工具不执行 JavaScript。SPA / CSR 页面请先用渲染器抓成
静态 HTML 再喂进来，否则索引到的只会是一个空壳。

**语言标记。** 文件名带语言后缀的自动识别：`foo.zh.md`、`foo-ja.md`、`foo_zh.md`。
没标记的用 `--query-lang`（默认 `en`）作为默认语言。

> 为什么不做内容语言检测：检测在短文档上准确率很差，猜错会让整篇文档用错分词器，
> 报告结论直接失效 —— 不如让调用方显式指定。

### 查询集

`--queries` 指向一个文件，两种形态（**按扩展名 `.json` 区分，不做自动嗅探**，
因为自动嗅探会在「query 里带引号」时误判）：

**纯文本**：一行一条，`#` 开头是注释，行尾 `  # 注释` 也会被剥掉。

```
webhook timeout          # 普通词 → OR 语义
+webhook +timeout        # 强制词 → AND 语义
"webhook timeout"        # 短语 → Phrase 查询，要求位置相邻
```

**JSON 数组**：元素是字符串，或带 `query` / `lang` 的对象（后者用于逐条指定语言）。

```json
[
  "webhook timeout",
  { "query": "网络超时", "lang": "zh" }
]
```

三种语义可以混在一行里：`+webhook "retry policy" latency` =
「必须有 webhook，且 "retry policy" 要相邻，latency 参与 OR 召回」。

**停用词**：query 里的英文停用词（`the`、`to`、`is` 等，共 31 个）默认丢弃，
但会记进报告的 `dropped_terms` —— 帮判断「字面有但被切掉」。

停用词表刻意保守：像 `out`、`up` 这种没收进来 —— 对 SEO 关键词命中这个场景，
把用户真正在搜的词当噪音丢掉，会让报告说「缺 up」而用户根本不关心。

---

## 输出格式

### JSON（默认）

```json
{
  "summary": { "total_queries": 10, "fully_hit": 6, "partial_hit": 3, "miss": 1 },
  "indexed_fields": ["title", "headings", "body (incl. image alt text)"],
  "results": [
    {
      "query": "webhook timeout retry",
      "terms": ["webhook", "timeout", "retry"],
      "status": "partial_hit",
      "top10": [
        {
          "rank": 1,
          "path": "/docs/api.md",
          "score": 12.4,
          "matched_terms": ["webhook", "timeout"],
          "missing_terms": ["retry"],
          "weak_terms": ["timeout"]
        }
      ],
      "missing_terms_global": ["retry"],
      "weak_terms_global": [],
      "lang": "en",
      "contested": false
    }
  ],
  "contested_queries": [],
  "overlapping_pages": [],
  "near_duplicate_pages": [
    { "a": "/docs/a.md", "b": "/docs/b.md", "similarity": 0.93 }
  ],
  "content_gaps": [
    {
      "query": "webhook timeout retry",
      "lang": "en",
      "missing_terms": ["retry"],
      "covered_terms": ["webhook", "timeout"]
    }
  ],
  "gap_topics": [
    { "term": "retry", "queries": ["webhook timeout retry"] }
  ],
  "ranking_gaps": [
    {
      "query": "webhook timeout",
      "path": "/docs/api.md",
      "missing_terms": ["timeout"]
    }
  ]
}
```

`contested` / `contenders` / `contested_queries` / `overlapping_pages` 是
**蚕食检测**的字段，见下节「蚕食检测：页面之间互相抢流量」。
没有争抢与重叠时它们是空的或不出现。

`near_duplicate_pages` 是**正文级近重复**的字段，见下节「近重复页面」。
没有近重复时它不出现。

`content_gaps` / `gap_topics` / `ranking_gaps` 是**内容缺口**的字段，
见下节「内容缺口：该写什么新文章」。没有缺口时它们不出现。

### Markdown

`--format markdown` 出汇总表 + 每条 query 一节（rank / path / score / matched / missing / weak）。

### 状态判定

| 状态 | 含义 |
|---|---|
| `fully_hit` | query 所有词，至少在某篇命中文档里出现过 |
| `partial_hit` | 只命中部分词（列出 `missing_terms`） |
| `miss` | 零命中，`top10` 为 `[]` |

`missing_terms_global` = 整个候选集里都没出现过的词；
每篇文档的 `missing_terms` = 这一篇缺哪些词。

### 强命中与弱命中

字段权重不同（title ×3 / h1 ×2 / h2 ×1.5 / body ×1），
所以「词在标题」与「词只在正文」对能不能被检索到不是一回事。

- **强命中**：词出现在 title 或小标题（h1/h2）里
- **弱命中**：词只出现在正文里（含图片 alt 文本）
- **缺失**：词整个文档里都没有

**弱不是缺。** 弱命中的词仍然算命中，`status` 与 `missing_terms` 的语义不变 ——
弱信息只体现在 `weak_terms` / `weak_terms_global` 上，用来提醒「这个词的位置不理想」。

`weak_terms` = 这一篇文档里只在正文出现的词；
`weak_terms_global` = 整个候选集里没有任何一篇把它放进标题/小标题的词。
候选不足 K 就给实际数量。

---

## 内容缺口：该写什么新文章

「这页写得不好」和「这个站没有这一页」是两件事。
这一节回答后者 —— 它不评价已有的页面，它指出**还不存在**的页面。

### 判据

**没有任何一篇页面能同时覆盖这条 query 的全部词。**

为什么不用「零命中」：BM25 是 OR 语义，候选集是「至少含一个词的文档」。
只要有一个词出现过，这页就算命中 —— 于是零命中几乎不会发生，
真正的问题被掩盖了：站点有讲 `aeolint` 的页、有讲 `sitemap` 的页，
就是没有一页讲 `aeolint` 怎么生成 sitemap。

引擎面对一条 query 只会挑**一篇**。挑出来的那篇如果缺词，就是答不全。

| 字段 | 含义 |
|---|---|
| `content_gaps` | 一条 query 一个条目：全站没出现的词（`missing_terms`）与已覆盖的词（`covered_terms`） |
| `gap_topics` | 缺口按词归并 —— 三条 query 都缺 `robots.txt`，那是**一篇**文章的事 |
| `ranking_gaps` | 排第一的页面缺了**竞争页有**的词 —— 该往那一页补，不是写新页 |

### 两种缺口不是一回事

| | 全站有这个词吗 | 该做什么 |
|---|---|---|
| `content_gaps` | 没有 | **写一篇新页面** |
| `ranking_gaps` | 有，只是赢家那页没有 | **往那一页补这个词** |

报告把它们分开，是因为一个要花一天，一个要改一句话。

### 两条边界

- **问句词不算主题。** `how` / `what` 这类词全站没出现，不构成缺口 ——
  页面不需要写上 "how" 才算讲了「怎么做」这件事。
- **停用词表是保守的。** 它服务于检索（少丢词），所以 `how` / `what` 不在表里；
  缺口这一层自己滤掉它们。

---

## 蚕食检测：页面之间互相抢流量

AEO/SEO 里有个反复出现的现象叫**蚕食（cannibalization）**：
**同一个 query 有好几篇页面都排得上，而搜索引擎与答案引擎只会挑一篇** ——
其余的页面就等于没有。

原来的报告只说「这条 query 谁排第几」，说不出「这条 query 被好几篇抢」。
现在补两个信号。

### 信号一：query 级争抢（`contested` / `contenders`）

对每条 query，看它的 top-k 命中里**有没有多篇咬得紧**。

**怎么定「咬得紧」**：第二名的分数达到第一名的 `--contest-ratio` 倍（默认 `0.7`）就算咬得紧。

**为什么用分数比而不是绝对分差**：BM25 的绝对分在不同 query 之间不可比 ——
query 的词越多、文档越长，分数量级就越大。只有**同一条 query 内**的分数才能比。
比值把这条 query 内部的相对差距归一化，阈值才有稳定含义。

**为什么第一名与第二名比，而不是两两比**：引擎在这条 query 上只会选一篇，
所以「谁跟得上第一名」才是争抢的判据，跟第三名比没意义。

一篇命中不算争抢 —— 引擎挑它没别的可选，不存在流量被分走的问题。
所以 `contested` 为 `false` 时，报告里**不出现** `contenders` 字段。

### 信号二：页面级重叠（`overlapping_pages`）

对每一对文档，算 **title + headings 的词集 Jaccard 相似度**，
超过 `--overlap`（默认 `0.6`）就报这一对。

**为什么只看标题与小标题**：这两处是页面「声称自己讲什么」的地方。
两篇在这里的词高度重合，就是两篇都声称在回答同一批查询。
正文里的重合是正常现象 —— 都提到「API」不算重叠。

**为什么用词集而不是词频**：词频差是写作风格的差异，词集重合才是争同一批词。

### 怎么读输出

JSON：

```json
{
  "results": [
    {
      "query": "webhook retry",
      "status": "fully_hit",
      "top10": [
        { "rank": 1, "path": "/docs/a.md", "score": 4.70 },
        { "rank": 2, "path": "/docs/b.md", "score": 4.11 }
      ],
      "lang": "en",
      "contested": true,
      "contenders": [
        { "path": "/docs/a.md", "score": 4.70, "gap": 0.0 },
        { "path": "/docs/b.md", "score": 4.11, "gap": 0.59 }
      ]
    }
  ],
  "contested_queries": [
    {
      "query": "webhook retry",
      "contenders": [
        { "path": "/docs/a.md", "score": 4.70, "gap": 0.0 },
        { "path": "/docs/b.md", "score": 4.11, "gap": 0.59 }
      ]
    }
  ],
  "overlapping_pages": [
    {
      "a": "/docs/a.md",
      "b": "/docs/b.md",
      "similarity": 0.83,
      "shared_terms": ["backoff", "overview", "policy", "retry", "webhook"]
    }
  ]
}
```

Markdown 里是两节：**Contended queries**（被抢的 query：哪几篇在抢、分数与差距）
与 **Overlapping pages**（哪两篇在抢同一批词、共享了哪些词）。

### 边界

**这是词面层面的信号，不是判决。** BM25 排第一不等于真会被选中 ——
真实引擎的排序里还有几百个信号（外链、权威、页面体验、语义模型……）。

- **不做语义相似**：共享的是词，不是意思。两篇讲同一件事但用词完全不同 —— 词面看不出来；
  两篇共享了词但意思不同 —— 词面也看不出来。
- **不联网、不查真实排名**：全部从本地索引算。
- **不是 duplicate content 检测，也不是 penalty 检测**：
  我们测的是「会不会互相蚕食流量」，不是「搜索引擎会不会罚你」。
- 报告里的说法是「这几篇在抢」，**不是**「你的页面会被降权」。

---

## 近重复页面：正文级

「蚕食检测」信号二看的是**标题与小标题** —— 页面「声称自己讲什么」。
这一节看的是**正文** —— 页面实际上写了什么。

标题会改，正文不会。两篇标题不同但正文九成一样，才是真正的重复内容：
引擎把它当同一篇看，另一篇等于没有。

做法：正文切成 5 个词的 shingle，算 **MinHash 签名**（64 个哈希），
用 banding 找候选对，再估 Jaccard。相似度超过 `--near-dup`（默认 0.8）就报。

```json
"near_duplicate_pages": [
  { "a": "/docs/a.md", "b": "/docs/b.md", "similarity": 0.93 }
]
```

**为什么用 MinHash 而不是直接算 Jaccard**：直接算是 O(n² × 集合大小)，
一万篇文档跑不动。MinHash 把集合压成固定长度的签名，
banding 只比较**可能**相似的候选对。

### 三条边界

- **这是词面信号，不是语义判断。** 两篇讲同一件事但用词完全不同，
  词面看不出来；两篇共享了词但意思不同，词面也看不出来。
- **跨语言的重复抓不到。** 中文页与英文页是同一篇内容的两种写法，
  词面毫无重合 —— 这一对**要靠人看**（或者靠模型层）。
- **我们说「这两页有多像」，不说「搜索引擎会怎么判」。** 官方口径是
  重复内容不会被惩罚，只是信号分散、抓取浪费 —— 所以这是该合并的提示，
  不是该害怕的判决。

---

## 多语言 tokenizer

tantivy 的一个字段只能挂一个 tokenizer，而中文要 jieba、日文要 ipadic、韩文要 ko-dic、
英文要 simple + lowercase。所以 schema 按语言开多套字段：

```
title@en  h1@en  h2@en  body@en
title@zh  h1@zh  h2@zh  body@zh
```

建索引时按文档语言选字段，查询时按 query 语言选同一套字段 —— 两边天然对齐。

**这是硬约束：索引和查询必须用同一套 tokenizer，否则 term 词形对不上，短语查询必挂。**
中文 query 去查英文字段，结果一定是全 miss —— 这不是 bug，是设计。

| 语言码 | tokenizer | 词典 |
|---|---|---|
| `zh` | jieba（默认）/ cedict | `embedded://jieba` / `embedded://cc-cedict` |
| `ja` | ipadic | `embedded://ipadic` |
| `ko` | ko-dic | `embedded://ko-dic` |
| 其他 | simple + lowercase + 去超长 | tantivy 内置 |

jieba 与 cedict 的分词粒度不同（jieba 对网络新词切得更细，cedict 覆盖更广），
所以只提供开关切换，不做自动混用。

覆盖某个语言的 tokenizer：

```bash
hitcheck --docs ... --queries ... --tokenizer zh=cedict --tokenizer en=simple
```

词典是**编译期内嵌**进二进制的（lindera 的 `embed-*` feature），运行时不联网、不下载。

---

## CLI 参数

| 参数 | 默认 | 说明 |
|---|---|---|
| `-d, --docs <PATH>` | 必填 | 文档目录或文件，可重复 |
| `-q, --queries <FILE>` | 必填 | 查询文件（`.txt` 纯文本 / `.json` JSON 数组） |
| `--index-dir <DIR>` | `./hitcheck_index` | 索引目录。**每次运行重建**，旧目录会被清空 |
| `--format <json\|markdown>` | `json` | 输出格式 |
| `--top-k <N>` | `10` | 每条 query 返回几条命中 |
| `--boost-title <F>` | `3.0` | title 字段权重 |
| `--boost-h1 <F>` | `2.0` | h1 字段权重 |
| `--boost-h2 <F>` | `1.5` | h2 字段权重 |
| `--boost-body <F>` | `1.0` | body 字段权重 |
| `--k1 <F>` | `1.2` | BM25 k1（词频饱和） |
| `--b <F>` | `0.75` | BM25 b（文档长度归一） |
| `--query-lang <LANG>` | `en` | query 的默认语言；文档没有语言标记时也用它 |
| `--tokenizer <LANG=NAME>` | — | 覆盖 tokenizer，可重复。NAME ∈ `simple`/`jieba`/`cedict`/`ipadic`/`ko-dic` |
| `--contest-ratio <RATIO>` | `0.7` | 争抢阈值：第二名的分数达到第一名的这个比例才算「咬得紧」 |
| `--overlap <RATIO>` | `0.6` | 页面重叠阈值：标题与小标题词集的 Jaccard 相似度超过它就报重叠 |
| `--near-dup <RATIO>` | `0.8` | 近重复阈值：正文相似度（MinHash 估计）超过它就报近重复 |
| `--log-level <LEVEL>` | `warn` | 日志级别（tracing） |

boost 作用在**查询**上（tantivy 的 schema 里没有字段权重这个东西），
所以改 boost 不需要改 schema 结构。

---

## 召回 vs 排序

这是这套工具里最容易搞错的地方，所以写清楚：

- **召回**由 Boolean 树决定：强制词 AND、短语 AND、普通词 OR
- **排序**才由 BM25 决定
- 候选集 = 至少命中一个 query term 的文档

BM25 不是召回器。词频再高也进不了没命中的候选集；boost 再大也不会把没命中的文档拉进来。

---

## 我们模仿搜索引擎的哪些行为

hitcheck 的目标是为 **AEO** 服务的：验证"在词面检索下，我的页面能不能被命中、排第几、缺哪些词"。
所以**索引什么、怎么判覆盖**，都要照着真实引擎的行为来 —— 照错了，报告就在说谎。

### 一、先分层：三个问题，三个归属

问三个问题，就能把一个行为放进哪一层：

| 它问的是 | 归属 | 性质 |
|---|---|---|
| 这个页面**自己**说得对不对？ | **aeolint** | 确定性、单页、离线 |
| 站在检索者的位置，这些页面**能不能被命中**？ | **hitcheck** | 确定性、跨页、离线 |
| 这段内容**答得好不好**？ | **模型层** | 要模型、要钱、要时间 |

前两层是确定性的、离线的、零成本的；第三层要模型。
**词面归 hitcheck，语义归模型层 —— 两边不互相依赖。**

### 二、站内容层：离线能算出来的（hitcheck 的活）

给定一批文档和一组 query，不联网、不建站级图。

| 要模仿的行为 | 怎么模仿 | 状态 |
|---|---|---|
| query 语义：普通词 OR、`+词` AND、`"短语"` 相邻 | 自己解析，自己拼 Boolean 树（tantivy 的 QueryParser 没有 `+term`） | ✅ |
| 字段权重：title ×3 / h1 ×2 / h2 ×1.5 / body ×1 | 查询侧 BoostQuery（schema 里没有字段权重概念） | ✅ |
| 停用词与多语言分词 | lindera（中/日/韩）+ language/simple | ✅ |
| 覆盖强弱：强命中（标题/小标题）vs 弱命中（只在正文） | 分字段取词，分两级 | ✅ v0.2.0 |
| alt 文本算正文 | 属性抽取（Google 把 alt 当页面文本索引） | ✅ v0.2.0 |
| 蚕食（query 级）：多篇排同一个 query | 第二名 ≥ 第一名 × `--contest-ratio` | ✅ v0.3.0 |
| 蚕食（页面级）：两篇抢同一批词 | title+headings 词集 Jaccard > `--overlap` | ✅ v0.3.0 |
| **内容缺口**：哪些 query 没有页面能答全 | 全站没出现过的词（不是零命中 —— OR 语义下零命中几乎不发生） | ✅ v0.4.0 |
| **站内缺词**：排第一的页面缺了竞争页有的词 | 赢家的 `missing_terms` ∩ 竞争页的词 | ✅ v0.4.0 |
| **passage 级可答性**：query 落在哪一节、那节能不能独立成答 | 按标题切块，逐块检索与判定 | ⏳ 待做（「能不能独立成答」那一半已做成 `aeo/passage-self-contained`；「query 落在哪一节」要改索引模型，还没做） |
| **段落自包含性**：段落单独摘出来能不能读懂 | 开头是否指代上文 | ✅ `aeo/passage-self-contained`（aeolint 侧，2026-12-18） |
| **段落粒度**：段落能不能当答案单元 | 引文字符串中位 28 词、检索块 117–134 词 | ⏳ 待做 |
| **query 意图 → 内容结构匹配** | how to 要步骤 / vs 要对比表 / 数字要表格 | ⏳ 待做 |
| **近重复页面**（body 级，不是标题级） | MinHash 签名 + banding，Jaccard 估计 | ✅ v0.5.0 |
| **新鲜度** | 文档日期 | ⏳ 待做 |
| **锚文本分布** | 锚文本被索引，词频分布 | ⏳ 待做 |
| **术语/实体一致性**：同一产品多种叫法 | 站内词形归一与别名聚类 | ⏳ 待做 |

### 三、站点级：需要整站爬取 + 链接图（aeolint 的活）

这一层现在**一行都没有** —— aeolint 目前只审一个 URL。
前提是先有抓取层：读 sitemap → 抓每页 → 抽每页出链 → 建图。

| 要模仿的行为 | 怎么模仿 | 状态 |
|---|---|---|
| **内部链接图：孤儿页、枢纽页、点击深度** | 出链图 + 从首页 BFS 算深度 | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |
| sitemap 一致性：noindex 页在 sitemap / 双向差集 | 逐条探活 + 归一化比对 | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |
| 软 404（200 但内容是不可用页） | 状态码 + 正文判定 | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |
| 重定向链（> 1 跳、成环） | 跟到底并记路径 | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |
| canonical 目标失效 / canonical 与 noindex 冲突 | 抓目标 + 归一化比对 | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |
| URL 变体重复（大小写、尾斜杠、www、参数） | URL 归一化后集合比对 | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |
| 站内 title / description 重复 | 全站集合比对 | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |
| robots.txt 语法与分组匹配 | 只认 user-agent / allow / disallow / sitemap 四条 | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |
| 跨语言 canonical / hreflang 互链 | 每个语言版本自指 canonical | ✅ `aeolint scan`（aeolint 侧，2026-12-18） |

### 四、模型层：现在归成一类，先不做

三条路都想清楚了：

1. **本地模型服务（小的）** —— 起一个小模型服务，hitcheck 通过 HTTP 调它
2. **SaaS：用 Cloudflare 的自定义模型（LoRA）** —— 成本要做到比"正确使用通用大模型"便宜
3. **现在都归成"模型"这一类，先不处理** —— 只要是 embedding 类的，都先归到模型这一类

**为什么现在不做**（不是拖延，是算过账）：embedding 类的东西**都不是能快速扫描出结果的**。
一次全站扫描 = 每个段落一次前向推理。一个 1000 页的站、每页 20 段，就是两万次推理 ——
单机 CPU 上是几分钟到几十分钟。词面扫描是毫秒级。

**模型层是离线批处理工具，不是扫描器** —— 这条决定了它的形态（单独命令、跑一次出一份报告），
而不是塞进同步的 `aeolint check` 路径。
（唯一会发 HTTP 的场合是连 localhost 的模型服务，与"不联网抓站"不冲突。）

选型（2026-12 查证，商用可用）：

| 模型 | 体积 | 许可 | 备注 |
|---|---|---|---|
| Qwen3-Embedding-0.6B | ONNX int8 ≈ 1.12 GB | Apache-2.0 | 官方有 ONNX，100+ 语；Node 侧用 `onnx-community/Qwen3-Embedding-0.6B-ONNX`，要显式设 `pooling:'last_token'` + `normalize:true` |
| Bekko Embedding a8m | ONNX ≈ 124 MiB | MIT | 浏览器可跑；质量低于上面 |
| multilingual-e5-small | ONNX ≈ 129 MB | MIT | 最轻，但只 512 token，中文检索明显弱 |
| ~~jina-embeddings-v3~~ | — | CC BY-NC | **排除**：商用自托管受限 |

Rust 侧要保"单二进制零依赖"就走 tract（纯 Rust 跑 ONNX）或 Candle（慢约 14×）；
Node 侧 `@huggingface/transformers` v4（postinstall 会拉 CUDA 包，要 `ONNXRUNTIME_NODE_INSTALL=skip`）。

### 五、我们有意不做的

| 行为 | 为什么 |
|---|---|
| 索引 meta keywords | Google 2009 年就声明不用，现在的文档写"对索引与排名毫无影响" —— 索引它等于让报告说谎 |
| 索引 llms.txt | Google **明确忽略 llms.txt**（官方文档明说 AI Overviews / AI Mode 不需要它）。作为约定可以留着给人看，但不能让用户以为它影响 Google 排名 |
| 外链权重 / 域名权威（DR / DA） | **站外**的事，要第三方数据，工具做不了 |
| 真实排名、人工干预、Core Update | 不可复现 |
| 关键词密度、最小字数、meta description / title 的字符数上限 | 官方没有这些指标（description 由 Google 自行截断，title 只要求 unique） |

### 六、站内图信号 ≠ 站外权威

这一条容易混，单独写清楚：

**"单站内的文章竞争，域名权威是同一个"** —— 说的是**站内哪一篇赢得过哪一篇**由站外权威决定，
**不是说站内的链接图没用**。

**孤儿页、枢纽页、点击深度照样要做**：

| 信号 | 它回答的是 | 归类 |
|---|---|---|
| **孤儿页**（没有任何内链指向） | 答案引擎能不能爬到你那一页 | **可达性** —— 与权威无关 |
| **点击深度**（从首页点几下才到） | 深度 4 层以上的页对抓取与引用都不友好 | **可达性** —— 与权威无关 |
| **枢纽页**（入链最多） | 权威集中在这儿 | 这条**才是权威** —— 只能当信息提示 |

Google 自己在 Search Console 报孤儿页和点击深度 —— 说明引擎侧承认这是诊断项。
---

## 索引落盘

索引写在 `--index-dir` 指定的目录里，搜索时 tantivy 自动 mmap。
不是纯内存、不常驻 —— 建完索引后进程退出，下次运行重建。

每次都重建是刻意的：报告要反映「此刻这批文档」的状态，增量索引做不到这一点。

---

## 性能

10,000 篇文档（其中 2,000 篇中文，走 jieba）+ 5 条 query：

| 构建 | 耗时 |
|---|---|
| `--release` | 约 2.9 秒 |
| debug | 约 4.7 秒 |

包含全量建索引、合并 segment、全部 query 检索。

### 体积

| 形态 | 体积 |
|---|---|
| release 二进制 | **210.6 MB** |
| release 下载资产（xz） | 34.7 – 36.4 MB（六个平台） |
| npm 包 | 12 KB（只有 JS 壳，二进制靠 postinstall 从 release 下载） |

**95% 是 lindera 的四套 CJK 词典**（jieba / cc-cedict / ipadic / ko-dic），编译期内嵌进二进制。
实测去掉全部 `embed-*` feature 后是 **10.9 MB** —— 差值就是词典。

目前 `embed-*` 是无条件 feature，没有开关。瘦身的两条路：词典外置（编成 `.bin` 随发行包分发，
运行时加载）或按语言出多个发行包。**这件事会挡住"本地模型服务"那条路**（模型 + 词典都进包里太大），
所以做模型层之前得先定这件事。

---

## 不做（Out of Scope）

- server / HTTP / sidecar / 守护进程
- 增量更新 / manifest / 文件监听
- **站外**外链权重 / 域名权威（DR / DA）—— 要第三方数据
- **站外**真实排名 / 人工干预 / Core Update
- 语义与向量检索 → 归「模型层」，见上文
- 真实浏览器渲染
- 链接存活检查
- schema / 富媒体结果是否被搜索引擎采用
- 手动指定文档排名
- 联网抓站（唯一例外是连 localhost 的模型服务）

---

## 目录结构

```
src/
  main.rs            # CLI 入口（clap），薄壳
  lib.rs             # 核心：pub fn run_check(...) -> Result<Report>
  config.rs          # boost、tokenizer、k1/b、top_k 等可调
  index/
    schema.rs        # schema 定义 + 按语言的字段集
    builder.rs       # 全量建索引、按 lang 路由 tokenizer
    extract.rs       # HTML / Markdown / 纯文本 抽取
    tokenizers.rs    # tantivy + lindera 的 tokenizer 注册
  search/
    query.rs         # query 解析：OR / +AND / "phrase"
    ranker.rs        # BM25 搜索 + 结果组装
  contest/
    mod.rs           # 蚕食信号一：query 级争抢（谁咬得紧）
    overlap.rs       # 蚕食信号二：页面级重叠（标题词集 Jaccard）
  report/
    types.rs         # 报告结构（serde）
    json.rs
    markdown.rs
examples/
  docs/              # 示例文档
  queries.txt        # 纯文本 query
  queries.json       # JSON query（含中文）
tests/
  integration.rs     # 端到端测试
```

核心逻辑在 `lib.rs`，CLI 只是薄壳。

---

## 测试

```bash
cargo test
```

86 个测试：单元测试覆盖 query 解析、HTML/Markdown 抽取（含 alt 文本）、schema 构建、停用词、
MinHash 签名与 banding（相同正文即近重复、不同正文不是、短文档也有签名）、
蚕食判定的比值与 Jaccard 计算；
集成测试覆盖字段加权、短语相邻性、中文命中、状态判定、Top-K 不凑数、落盘、
可复现性、tokenizer 覆盖生效、alt 文本命中、强弱命中区分、索引字段声明、
蚕食检测（咬紧报争抢、差距大不报、标题重合报重叠、不重合不报、阈值可配）、
内容缺口（缺一个词是缺口、全覆盖不是缺口、停用词不算、问句词不算、
同缺一个词归成一个主题）、站内缺词（赢家缺竞争页有的词算补词不算写新页）、
以及目录里的二进制文件与隐藏文件不会被索引。

---

## 依赖版本（2026-12 查证）

| crate | 版本 | 备注 |
|---|---|---|
| tantivy | 0.27 | rust-version 1.88 |
| lindera | 7.4.2 | facade crate；`dictionary`/`segmenter`/`mode` 从 crate 根导出 |
| lindera-tantivy | 7.4.2 | tantivy 集成；依赖 `tantivy-tokenizer-api` 0.7，与 tantivy 0.27 对得上 |
| clap | 4.6 | derive |
| serde / serde_json | 1 / 1.0 | |
| anyhow / thiserror | 1 / 2.0 | |
| tracing | 0.1 | 配 tracing-subscriber 0.3 |
| scraper | 0.29 | HTML 解析；无「删除节点」API，剔除靠跳过子树 |
| ego-tree | 0.11 | scraper 的树遍历类型，必须与 scraper 同版本 |
