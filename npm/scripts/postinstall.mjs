/**
 * postinstall —— 把平台对应的二进制从 GitHub Release 下下来。
 *
 * 为什么不在 npm 包里直接带二进制：带 CJK 词典的 hitcheck 有 207 MB，
 * npm 包塞不下（而且装一次 200 MB 谁都不干）。Release 里的资产做了 xz 压缩
 * （35 MB），这里下、解压、校验。
 *
 * **解压用系统工具**（xz / tar），不引 JS 库：
 *   - macOS、绝大多数 Linux：xz 在
 *   - Windows：tar.exe 是 bsdtar，支持 .xz
 * 两个都没有就跳过下载（装包不失败），并说清楚怎么办。
 */

import { createHash } from 'node:crypto';
import { chmodSync, createWriteStream, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PKG_ROOT = path.resolve(HERE, '..');
const VENDOR = path.join(PKG_ROOT, 'vendor');
const REPO = 'aeolint/hitcheck';
const BASE = `https://github.com/${REPO}/releases/latest/download`;

/** 平台 → release 里的资产名。 */
function assetFor(platform, arch) {
  if (platform === 'darwin') {
    if (arch === 'arm64') return 'hitcheck-aarch64-apple-darwin';
    if (arch === 'x64') return 'hitcheck-x86_64-apple-darwin';
  }
  if (platform === 'linux') {
    // 静态版：glibc 依赖的机器上也能跑
    if (arch === 'x64') return 'hitcheck-x86_64-unknown-linux-musl';
    if (arch === 'arm64') return 'hitcheck-aarch64-unknown-linux-gnu';
  }
  if (platform === 'win32' && arch === 'x64') return 'hitcheck-x86_64-pc-windows-gnu.exe';
  return null;
}

function fail(message) {
  console.warn(`[hitcheck] ${message}`);
}

async function main() {
  const asset = assetFor(process.platform, process.arch);
  if (!asset) {
    fail(`这个平台还没有二进制（${process.platform}/${process.arch}）—— 用 cargo install hitcheck。`);
    return;
  }

  mkdirSync(VENDOR, { recursive: true });
  const xzPath = path.join(VENDOR, `${asset}.xz`);
  const binPath = path.join(VENDOR, process.platform === 'win32' ? 'hitcheck.exe' : 'hitcheck');

  if (existsSync(binPath)) return; // 装过了

  try {
    const res = await fetch(`${BASE}/${asset}.xz`);
    if (!res.ok) throw new Error(`下载 ${asset}.xz 失败：HTTP ${res.status}`);
    const packed = Buffer.from(await res.arrayBuffer());

    // 校验和必须对上 —— 资产是从 release 现下的，校验一下更稳
    try {
      const sums = await (await fetch(`${BASE}/SHA256SUMS`)).text();
      const line = sums.split('\n').find((l) => l.trim().endsWith(`${asset}.xz`));
      if (line) {
        const expected = line.trim().split(/\s+/)[0];
        const actual = createHash('sha256').update(packed).digest('hex');
        if (expected !== actual) throw new Error('sha256 对不上');
      }
    } catch (e) {
      if (String(e.message).includes('对不上')) throw e; // 校验失败要停
      // 校验和拿不到就放行 —— 别因为一个可选步骤让人装不上
    }

    writeFileSync(xzPath, packed);

    // 解压：xz 优先，其次 tar（Windows 的 bsdtar 认 .xz）
    const viaXz = spawnSync('xz', ['-dc', xzPath], { maxBuffer: 1024 * 1024 * 1024 });
    if (viaXz.status === 0 && viaXz.stdout?.length) {
      writeFileSync(binPath, viaXz.stdout);
    } else {
      const viaTar = spawnSync('tar', ['-xJf', xzPath, '-C', VENDOR], { stdio: 'ignore' });
      if (viaTar.status !== 0) {
        fail('这个机器上没有 xz 也没有能解 .xz 的 tar —— 二进制没装上。');
        fail('可以手动装：cargo install hitcheck');
        return;
      }
    }

    if (!existsSync(binPath)) {
      fail('解压后没找到二进制 —— 手动装吧：cargo install hitcheck');
      return;
    }

    try {
      chmodSync(binPath, 0o755);
    } catch {
      /* Windows 上没这回事 */
    }
    console.log(`[hitcheck] 二进制就位：${binPath}`);
  } catch (e) {
    fail(`二进制没装上：${e.message}`);
    fail('可以手动装：cargo install hitcheck');
  }
}

await main();
