// Run from the checkout root. Each native runner stages one asset. The final
// job builds a single npm launcher with hashes for the complete release.
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { createHash } = require('node:crypto');
const { execFileSync } = require('node:child_process');
const assert = require('node:assert/strict');

const version = fs.readFileSync('Cargo.toml', 'utf8').match(/^version = "([^"]+)"$/m)[1];
const tag = 'v' + version;
const out = path.resolve('target/distribution', tag);
const platforms = ['darwin', 'linux', 'win32'];
const assets = platforms.flatMap(platform => ['x64', 'arm64'].map(arch =>
  `codeparity-${platform}-${arch}${platform === 'win32' ? '.exe' : ''}`));
const hash = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const [mode, expectedTag, target] = process.argv.slice(2);
assert.equal(expectedTag, tag, 'Tag must match Cargo.toml');
fs.mkdirSync(out, { recursive: true });

if (mode === 'native') {
  const exe = process.platform === 'win32' ? '.exe' : '';
  const asset = `codeparity-${process.platform}-${process.arch}${exe}`;
  assert.equal(asset, target, 'Unexpected runner architecture');
  const file = path.join(out, asset);
  fs.copyFileSync('target/release/codeparity' + exe, file);
  const smoke = fs.mkdtempSync(path.join(os.tmpdir(), 'codeparity-smoke-'));
  try {
    const opts = { encoding: 'utf8', env: { ...process.env, CODEPARITY_HOME: path.join(smoke, 'cache') } };
    assert.equal(execFileSync(file, ['--version'], opts).trim(), 'codeparity ' + version);
    fs.writeFileSync(path.join(smoke, 'README.md'), '# Sample\n');
    JSON.parse(execFileSync(file, ['scan', smoke, '--format', 'json'], opts));
  } finally {
    fs.rmSync(smoke, { recursive: true, force: true });
  }
  fs.writeFileSync(file + '.sha256', `${hash(file)}  ${asset}\n`);
} else if (mode === 'npm') {
  const binaries = {};
  for (const asset of assets) {
    const file = path.join(out, asset);
    binaries[asset] = hash(file);
    assert.equal(fs.readFileSync(file + '.sha256', 'utf8'), `${binaries[asset]}  ${asset}\n`);
  }
  for (const script of ['install.sh', 'install.ps1']) {
    fs.copyFileSync(script, path.join(out, script));
  }
  const stage = fs.mkdtempSync(path.join(os.tmpdir(), 'codeparity-npm-'));
  try {
    fs.copyFileSync('scripts/release/codeparity.cjs', path.join(stage, 'codeparity.cjs'));
    fs.copyFileSync('LICENSE', path.join(stage, 'LICENSE'));
    const manifest = {
      name: 'codeparity', version, description: 'Repository consistency analyzer',
      repository: { type: 'git', url: 'git+https://github.com/techtheist/codeparity.git' },
      license: 'MIT', engines: { node: '>=20' },
      bin: { codeparity: 'codeparity.cjs' }, files: ['codeparity.cjs'], binaries,
    };
    fs.writeFileSync(path.join(stage, 'package.json'), JSON.stringify(manifest, null, 2));
    execFileSync('npm', ['pack', '--offline', '--ignore-scripts', '--pack-destination', out],
      { cwd: stage, stdio: 'inherit' });
  } finally {
    fs.rmSync(stage, { recursive: true, force: true });
  }
} else {
  throw new Error('Expected native or npm');
}
