/**
 * 发布到 npm —— 包名可以临时换。
 *
 * 我们要占两个名字：
 *   - `hitcheck`（unscoped）：立刻能发，占住这个名字
 *   - `@aeolint/hitcheck`（scoped）：正式名，需要 npm 上有 aeolint 这个 org
 *
 * npm 的包名要么 scoped 要么 unscoped，不能一个包两个名字。所以发布前把
 * package.json 的 name 换掉，发完换回来。
 *
 * 用法：node scripts/publish.mjs <包名>
 */
import { readFile, writeFile } from 'node:fs/promises';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const pkgPath = path.join(ROOT, 'package.json');
const name = process.argv[2];

if (!name) {
  console.error('用法：node scripts/publish.mjs <包名>');
  process.exit(2);
}

const original = await readFile(pkgPath, 'utf8');
const pkg = JSON.parse(original);
pkg.name = name;
await writeFile(pkgPath, JSON.stringify(pkg, null, 2) + '\n');

const res = spawnSync('npm', ['publish'], { cwd: ROOT, stdio: 'inherit' });

await writeFile(pkgPath, original);

process.exit(res.status === null ? 1 : res.status);
