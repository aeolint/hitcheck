#!/usr/bin/env node
// hitcheck 的 npm 入口。
//
// 为什么是个壳：hitcheck 是 Rust 写的，二进制带 CJK 词典有 200 MB 出头，
// 一个 npm 包塞不下。等有了按平台分发的 release，这里改成下载对应的二进制。
//
// 现在能用的装法：
//   cargo install hitcheck        # 跨平台，二进制从 crates.io 装
//   cargo run -- --docs ./docs --queries ./queries.txt --format json

import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const bundled = path.join(here, '..', 'vendor', 'hitcheck');

if (existsSync(bundled)) {
  const res = spawnSync(bundled, process.argv.slice(2), { stdio: 'inherit' });
  process.exit(res.status ?? 0);
}

console.error(
  [
    'hitcheck 的 npm 包目前只占位 —— 二进制没进包（带 CJK 词典有 200 MB 出头）。',
    '',
    '先用 crates.io 的版本（跨平台都一样）：',
    '  cargo install hitcheck',
    '  hitcheck --docs ./docs --queries ./queries.txt --format json',
    '',
    '源码与说明：https://github.com/aeolint/hitcheck',
  ].join('\n'),
);
process.exit(1);
