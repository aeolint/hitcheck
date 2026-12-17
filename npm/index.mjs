/**
 * hitcheck 的 npm 包 —— node 直接调用，不用自己去命令行里敲。
 *
 * 两个入口：
 *   - `import { check } from 'hitcheck'` —— 程序里调用，返回报告对象
 *   - `npx hitcheck --docs ... --queries ...` —— 命令行
 *
 * 底下是同一个 Rust 二进制（从 GitHub Release 下，xz 压缩的，校验 sha256）。
 * 为什么不让 node 直接跑 Rust 逻辑：Tantivy 依赖线程与 mmap，wasm 上不合适；
 * 所以 node 这边是"包一层、解析 JSON"，逻辑仍在 Rust 那侧 —— 一份实现。
 */

import { spawn } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));

/** 二进制在哪：装的时候下载到 vendor/，开发时从本地 target/ 找。 */
export function binaryPath() {
  const vendored = path.join(HERE, 'vendor', 'hitcheck');
  if (existsSync(vendored)) return vendored;
  return null;
}

/**
 * 跑一次检查，返回报告对象。
 *
 * @param {object} opts
 * @param {string} opts.docs        文档目录
 * @param {string} opts.queries     query 文件（.txt 或 .json）
 * @param {number} [opts.topK]      取前几条，默认 10
 * @param {string} [opts.indexDir]  索引落盘目录
 * @param {string} [opts.format]    json（默认）或 markdown
 * @param {number} [opts.contestRatio] 争抢阈值（第二名 ≥ 第一名 × 它才算咬得紧），默认 0.7
 * @param {number} [opts.overlap]   标题重叠阈值（Jaccard），默认 0.6
 * @param {number} [opts.nearDup]   正文近重复阈值，默认 0.8
 * @returns {Promise<object>}       报告（format=json 时是对象）
 */
export function check(opts) {
  const {
    docs,
    queries,
    topK,
    indexDir,
    format = 'json',
    contestRatio,
    overlap,
    nearDup,
  } = opts || {};
  if (!docs) throw new Error('要检查的文档目录没给（docs）');
  if (!queries) throw new Error('query 文件没给（queries）');

  const bin = binaryPath();
  if (!bin) {
    throw new Error(
      [
        'hitcheck 的二进制没装上。',
        '',
        '重新装一次（postinstall 会去 GitHub Release 下）：',
        '  npm install hitcheck',
        '',
        '或者用 crates.io 的版本：',
        '  cargo install hitcheck',
      ].join('\n'),
    );
  }

  const args = ['--docs', docs, '--queries', queries, '--format', format];
  if (topK !== undefined && topK !== null) args.push('--top-k', String(topK));
  if (indexDir) args.push('--index-dir', indexDir);
  if (contestRatio !== undefined && contestRatio !== null) {
    args.push('--contest-ratio', String(contestRatio));
  }
  if (overlap !== undefined && overlap !== null) args.push('--overlap', String(overlap));
  if (nearDup !== undefined && nearDup !== null) args.push('--near-dup', String(nearDup));

  return new Promise((resolve, reject) => {
    const child = spawn(bin, args, { stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '';
    let err = '';
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.on('error', reject);
    child.on('close', (code) => {
      if (code !== 0 && !out) {
        reject(new Error(err.trim() || `hitcheck 退出码 ${code}`));
        return;
      }
      if (format === 'markdown') {
        resolve(out);
        return;
      }
      try {
        resolve(JSON.parse(out));
      } catch (e) {
        reject(new Error(`报告不是合法 JSON：${e.message}\n${out.slice(0, 400)}`));
      }
    });
  });
}

/**
 * 跑一次检查，返回 Markdown 简报。
 *
 * @param {object} opts 同 {@link check}
 * @returns {Promise<string>}
 */
export async function checkMarkdown(opts) {
  return check({ ...(opts || {}), format: 'markdown' });
}

export default { check, checkMarkdown };
