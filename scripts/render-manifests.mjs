import { readFile, mkdir, writeFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
import { resolve, join } from 'node:path';

export async function renderManifests({ version, repo = 'sakku116/gigkrew', checksums, outDir }) {
  version = version?.replace(/^v/, '');
  if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) throw new Error('Version must be X.Y.Z or vX.Y.Z');
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) throw new Error('Repository must be owner/name');
  if (!checksums || !outDir) throw new Error('--checksums and --out-dir are required');

  const sums = await readFile(checksums, 'utf8');
  const tag = `v${version}`;
  const names = {
    windows: `gigkrew-${tag}-windows-x86_64.zip`,
    macos: `gigkrew-${tag}-macos-arm64.tar.gz`,
    linux: `gigkrew-${tag}-linux-x86_64.tar.gz`,
  };
  const hashes = {};
  for (const [platform, name] of Object.entries(names)) {
    const lines = sums.split(/\r?\n/).filter(line => line.endsWith(`  ${name}`) || line.endsWith(` *${name}`));
    if (lines.length !== 1 || !/^[a-fA-F0-9]{64} [ *]/.test(lines[0])) {
      throw new Error(`Missing or malformed SHA-256 checksum for ${name}`);
    }
    hashes[platform] = lines[0].slice(0, 64);
  }
  const homepage = `https://github.com/${repo}`;
  const base = `${homepage}/releases/download/${tag}`;
  const description = 'Mobile REAPER remote and live mixing companion for bands.';
  const scoop = {
    version, description, homepage,
    architecture: { '64bit': { url: `${base}/${names.windows}`, hash: hashes.windows } },
    bin: ['gigkrew.exe'],
    shortcuts: [['gigkrew.exe', 'GigKrew']],
    checkver: { github: homepage },
    autoupdate: {
      architecture: { '64bit': { url: `${homepage}/releases/download/v$version/gigkrew-v$version-windows-x86_64.zip` } },
      hash: { url: '$baseurl/SHA256SUMS.txt' },
    },
  };
  const formula = `class Gigkrew < Formula
  desc "${description}"
  homepage "${homepage}"
  version "${version}"

  on_macos do
    on_arm do
      url "${base}/${names.macos}"
      sha256 "${hashes.macos}"
    end
  end

  on_linux do
    on_intel do
      url "${base}/${names.linux}"
      sha256 "${hashes.linux}"
    end
  end

  def install
    bin.install "gigkrew"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/gigkrew --version")
  end
end
`;
  await mkdir(outDir, { recursive: true });
  await Promise.all([
    writeFile(join(outDir, 'gigkrew.json'), `${JSON.stringify(scoop, null, 2)}\n`),
    writeFile(join(outDir, 'gigkrew.rb'), formula),
  ]);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const args = process.argv.slice(2);
    const options = {};
    const flags = { '--version': 'version', '--repo': 'repo', '--checksums': 'checksums', '--out-dir': 'outDir' };
    for (let i = 0; i < args.length; i += 2) {
      if (!flags[args[i]] || !args[i + 1] || args[i + 1].startsWith('--')) throw new Error(`Invalid argument: ${args[i]}`);
      options[flags[args[i]]] = args[i + 1];
    }
    await renderManifests(options);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
