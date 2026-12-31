import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { renderManifests } from './render-manifests.mjs';

const version = '1.2.3';
const names = ['windows-x86_64.zip', 'macos-arm64.tar.gz', 'linux-x86_64.tar.gz'];
const hashes = ['a', 'b', 'c'].map(char => char.repeat(64));
const sums = names.map((name, i) => `${hashes[i]}  gigkrew-v${version}-${name}`).join('\n');
const script = fileURLToPath(new URL('./render-manifests.mjs', import.meta.url));

test('CLI renders Scoop and Homebrew manifests with exact URLs and hashes', async t => {
  const dir = await mkdtemp(join(tmpdir(), 'gigkrew-manifest-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const checksums = join(dir, 'SHA256SUMS.txt');
  await writeFile(checksums, sums);
  execFileSync(process.execPath, [script, '--version', `v${version}`, '--repo', 'example/project', '--checksums', checksums, '--out-dir', dir]);
  const scoop = JSON.parse(await readFile(join(dir, 'gigkrew.json'), 'utf8'));
  const formula = await readFile(join(dir, 'gigkrew.rb'), 'utf8');
  const base = `https://github.com/example/project/releases/download/v${version}/gigkrew-v${version}-`;
  assert.equal(scoop.version, version);
  assert.equal(scoop.architecture['64bit'].url, base + names[0]);
  assert.equal(scoop.architecture['64bit'].hash, hashes[0]);
  assert.equal(scoop.autoupdate.hash.url, '$baseurl/SHA256SUMS.txt');
  assert.equal(scoop.autoupdate.architecture['64bit'].url, 'https://github.com/example/project/releases/download/v$version/gigkrew-v$version-windows-x86_64.zip');
  for (const i of [1, 2]) {
    assert.ok(formula.includes(`url "${base}${names[i]}"`));
    assert.ok(formula.includes(`sha256 "${hashes[i]}"`));
  }
  assert.match(formula, /class Gigkrew < Formula/);
});

test('rejects missing, malformed and duplicate checksums', async t => {
  const dir = await mkdtemp(join(tmpdir(), 'gigkrew-manifest-'));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const checksums = join(dir, 'SHA256SUMS.txt');
  for (const content of [sums.split('\n').slice(1).join('\n'), sums.replace(hashes[0], 'z'.repeat(64)), `${sums}\n${sums.split('\n')[0]}`]) {
    await writeFile(checksums, content);
    await assert.rejects(renderManifests({ version, checksums, outDir: dir }), /Missing or malformed SHA-256/);
  }
  await assert.rejects(renderManifests({ version: '1.2', checksums, outDir: dir }), /Version must be/);
});
