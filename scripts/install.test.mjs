import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawn, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdtemp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptsDir = dirname(fileURLToPath(import.meta.url));
const rootDir = dirname(scriptsDir);
const installSh = join(scriptsDir, 'install.sh');
const installPs1 = join(scriptsDir, 'install.ps1');
const bucketManifest = join(rootDir, 'bucket', 'gigkrew.json');

function commandAvailable(cmd, args = ['--version']) {
  const res = spawnSync(cmd, args, { stdio: 'ignore' });
  return !res.error && res.status === 0;
}

function findPowerShell() {
  for (const cmd of ['pwsh', 'powershell']) {
    if (commandAvailable(cmd, ['-NoProfile', '-Command', '$PSVersionTable.PSVersion.Major'])) {
      return cmd;
    }
  }
  return null;
}

function spawnAsync(cmd, args, options = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { ...options, stdio: ['ignore', 'pipe', 'pipe'] });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', chunk => { stdout += chunk; });
    child.stderr.on('data', chunk => { stderr += chunk; });
    child.on('error', reject);
    child.on('close', status => resolve({ status, stdout, stderr }));
  });
}

async function startMockReleaseServer(files) {
  const server = createServer((req, res) => {
    const key = (req.url || '/').split('?')[0];
    if (!Object.prototype.hasOwnProperty.call(files, key)) {
      res.writeHead(404);
      res.end('Not found');
      return;
    }
    const body = files[key];
    res.writeHead(200, { 'Content-Type': key.endsWith('.json') ? 'application/json' : 'application/octet-stream' });
    res.end(body);
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  return {
    baseUrl: `http://127.0.0.1:${port}`,
    close: () => new Promise(resolve => server.close(resolve)),
  };
}

test('bucket/gigkrew.json parses and matches Scoop schema', async () => {
  const manifest = JSON.parse(await readFile(bucketManifest, 'utf8'));
  assert.equal(manifest.version, '0.1.0');
  assert.equal(typeof manifest.description, 'string');
  assert.equal(manifest.homepage, 'https://github.com/sakku116/gigkrew');
  assert.equal(
    manifest.architecture['64bit'].url,
    'https://github.com/sakku116/gigkrew/releases/download/v0.1.0/gigkrew-v0.1.0-windows-x86_64.zip',
  );
  assert.match(manifest.architecture['64bit'].hash, /^[0-9a-f]{64}$/);
  assert.deepEqual(manifest.bin, ['gigkrew.exe']);
  assert.equal(manifest.checkver.github, 'https://github.com/sakku116/gigkrew');
  assert.equal(
    manifest.autoupdate.architecture['64bit'].url,
    'https://github.com/sakku116/gigkrew/releases/download/v$version/gigkrew-v$version-windows-x86_64.zip',
  );
  assert.equal(manifest.autoupdate.hash.url, '$baseurl/SHA256SUMS.txt');
});

test('install.sh passes POSIX sh -n syntax check, installs verified archive, and rejects corrupted checksum', async t => {
  if (!commandAvailable('sh', ['-c', 'exit 0'])) {
    t.skip('sh not available');
    return;
  }

  const syntax = await spawnAsync('sh', ['-n', installSh]);
  assert.equal(syntax.status, 0, syntax.stderr);

  if (!commandAvailable('curl', ['--version']) || !commandAvailable('tar', ['--version'])) {
    return;
  }

  const dir = await mkdtemp(join(tmpdir(), 'gigkrew-sh-test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));

  const binShimDir = join(dir, 'shim');
  const stageDir = join(dir, 'stage');
  const installDir = join(dir, 'install');
  await mkdir(binShimDir, { recursive: true });
  await mkdir(stageDir, { recursive: true });

  await writeFile(
    join(binShimDir, 'uname'),
    '#!/bin/sh\nif [ "${1:-}" = "-s" ]; then echo Linux; else echo x86_64; fi\n',
    { mode: 0o755 },
  );
  await writeFile(join(stageDir, 'gigkrew'), '#!/bin/sh\necho gigkrew 0.1.0\n', { mode: 0o755 });

  const archiveName = 'gigkrew-v0.1.0-linux-x86_64.tar.gz';
  const archivePath = join(dir, archiveName);
  const tarRes = await spawnAsync('tar', ['-czf', archiveName, '-C', 'stage', 'gigkrew'], { cwd: dir });
  assert.equal(tarRes.status, 0, tarRes.stderr);

  const archiveBytes = await readFile(archivePath);
  const sha256 = createHash('sha256').update(archiveBytes).digest('hex');

  const server = await startMockReleaseServer({
    '/latest.json': JSON.stringify({ tag_name: 'v0.1.0' }),
    [`/v0.1.0/${archiveName}`]: archiveBytes,
    '/v0.1.0/SHA256SUMS.txt': `${sha256}  ${archiveName}\n`,
    '/v0.1.1/gigkrew-v0.1.1-linux-x86_64.tar.gz': archiveBytes,
    '/v0.1.1/SHA256SUMS.txt': `${'0'.repeat(64)}  gigkrew-v0.1.1-linux-x86_64.tar.gz\n`,
  });
  t.after(() => server.close());

  const env = {
    ...process.env,
    PATH: `${binShimDir}${process.platform === 'win32' ? ';' : ':'}${process.env.PATH}`,
    GIGKREW_RELEASE_BASE: server.baseUrl,
    GIGKREW_INSTALL_DIR: installDir,
  };

  const okRun = await spawnAsync('sh', [installSh], { env });
  assert.equal(okRun.status, 0, okRun.stderr || okRun.stdout);
  assert.equal(existsSync(join(installDir, 'gigkrew')), true);

  const badInstallDir = join(dir, 'install-bad');
  const badRun = await spawnAsync('sh', [installSh], {
    env: { ...env, GIGKREW_VERSION: '0.1.1', GIGKREW_INSTALL_DIR: badInstallDir },
  });
  assert.notEqual(badRun.status, 0);
  assert.equal(existsSync(badInstallDir), false);
});

test('install.ps1 passes AST check, installs verified zip, and aborts on checksum mismatch', async t => {
  const ps = findPowerShell();
  if (!ps) {
    t.skip('PowerShell not available');
    return;
  }

  const astCheck = await spawnAsync(ps, [
    '-NoProfile',
    '-Command',
    `$errors = $null; $tokens = $null; [void][System.Management.Automation.Language.Parser]::ParseFile('${installPs1.replace(/'/g, "''")}', [ref]$tokens, [ref]$errors); if ($errors.Count -gt 0) { $errors | ForEach-Object { Write-Error $_.Message }; exit 1 }`,
  ]);
  assert.equal(astCheck.status, 0, astCheck.stderr);

  const dir = await mkdtemp(join(tmpdir(), 'gigkrew-ps1-test-'));
  t.after(() => rm(dir, { recursive: true, force: true }));

  const stageDir = join(dir, 'stage');
  await mkdir(stageDir, { recursive: true });
  await writeFile(join(stageDir, 'gigkrew.exe'), 'dummy-gigkrew-exe');
  await writeFile(join(stageDir, 'setup-reaper.ps1'), '# dummy reaper helper\n');

  const archiveName = 'gigkrew-v0.1.0-windows-x86_64.zip';
  const archivePath = join(dir, archiveName);
  const zipRes = await spawnAsync(ps, [
    '-NoProfile',
    '-Command',
    `Compress-Archive -Path '${join(stageDir, '*').replace(/'/g, "''")}' -DestinationPath '${archivePath.replace(/'/g, "''")}' -Force`,
  ]);
  assert.equal(zipRes.status, 0, zipRes.stderr);

  const archiveBytes = await readFile(archivePath);
  const sha256 = createHash('sha256').update(archiveBytes).digest('hex').toUpperCase();

  const server = await startMockReleaseServer({
    '/latest.json': JSON.stringify({ tag_name: 'v0.1.0' }),
    [`/v0.1.0/${archiveName}`]: archiveBytes,
    '/v0.1.0/SHA256SUMS.txt': `${sha256}  ${archiveName}\n`,
    '/v0.1.1/gigkrew-v0.1.1-windows-x86_64.zip': archiveBytes,
    '/v0.1.1/SHA256SUMS.txt': `${'f'.repeat(64)}  gigkrew-v0.1.1-windows-x86_64.zip\n`,
  });
  t.after(() => server.close());

  const installDir = join(dir, 'install');
  const okRun = await spawnAsync(ps, [
    '-NoProfile',
    '-ExecutionPolicy',
    'Bypass',
    '-File',
    installPs1,
    '-NoPath',
    '-ReleaseBase',
    server.baseUrl,
    '-InstallDir',
    installDir,
  ]);
  assert.equal(okRun.status, 0, okRun.stderr || okRun.stdout);
  assert.equal(await readFile(join(installDir, 'gigkrew.exe'), 'utf8'), 'dummy-gigkrew-exe');
  assert.equal(await readFile(join(installDir, 'setup-reaper.ps1'), 'utf8'), '# dummy reaper helper\n');

  const badInstallDir = join(dir, 'install-bad');
  const badRun = await spawnAsync(ps, [
    '-NoProfile',
    '-ExecutionPolicy',
    'Bypass',
    '-File',
    installPs1,
    '-NoPath',
    '-Version',
    '0.1.1',
    '-ReleaseBase',
    server.baseUrl,
    '-InstallDir',
    badInstallDir,
  ]);
  assert.notEqual(badRun.status, 0);
  assert.equal(existsSync(badInstallDir), false);
});
