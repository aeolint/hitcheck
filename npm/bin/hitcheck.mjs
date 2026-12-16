#!/usr/bin/env node
// hitcheck 的命令行入口（npx hitcheck ...）。
//
// 底下是同一个 Rust 二进制 —— postinstall 装的时候从 GitHub Release 下的。

import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const bin = path.join(HERE, '..', 'vendor', process.platform === 'win32' ? 'hitcheck.exe' : 'hitcheck');

if (!existsSync(bin)) {
  console.error(
    [
      'hitcheck 的二进制没装上。',
      '',
      '装法：',
      '  npm install hitcheck          # 装的时候会自动从 GitHub Release 下',
      '  cargo install hitcheck        # 或者从 crates.io 装',
    ].join('\n'),
  );
  process.exit(1);
}

const res = spawnSync(bin, process.argv.slice(2), { stdio: 'inherit' });
process.exit(res.status ?? 0);
