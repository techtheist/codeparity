#!/usr/bin/env node
// The npm archive pins the digest of every native executable for this version.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { createHash } = require('node:crypto');
const { spawn } = require('node:child_process');
const { version, binaries } = require('./package.json');

const windows = process.platform === 'win32';
const asset = `codeparity-${process.platform}-${process.arch}${windows ? '.exe' : ''}`;
const directory = path.join(os.homedir(), '.cache', 'codeparity', 'bin', version);
const binary = path.join(directory, asset);
const digest = data => createHash('sha256').update(data).digest('hex');

async function prepare() {
  if (!binaries[asset]) throw new Error(`Unsupported platform: ${process.platform}/${process.arch}`);
  if (fs.existsSync(binary) && digest(fs.readFileSync(binary)) === binaries[asset]) return;

  const url = `https://github.com/techtheist/codeparity/releases/download/v${version}/${asset}`;
  const response = await fetch(url, { signal: AbortSignal.timeout(120000) });
  if (!response.ok) throw new Error(`Download failed (${response.status}): ${url}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  if (digest(bytes) !== binaries[asset]) throw new Error(`SHA-256 mismatch for ${asset}`);

  fs.mkdirSync(directory, { recursive: true, mode: 0o700 });
  const stage = fs.mkdtempSync(path.join(directory, '.install-'));
  try {
    const temp = path.join(stage, asset);
    fs.writeFileSync(temp, bytes, { mode: 0o755 });
    fs.renameSync(temp, binary);
  } finally {
    fs.rmSync(stage, { recursive: true, force: true });
  }
}

function fail(error) {
  console.error(`codeparity: ${error.message}`);
  process.exitCode = 1;
}

prepare().then(() => {
  const child = spawn(binary, process.argv.slice(2), { stdio: 'inherit' });
  child.on('error', fail);
  const forward = signal => child.kill(signal);
  for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, forward);
  child.on('exit', (code, signal) => {
    for (const name of ['SIGINT', 'SIGTERM']) process.off(name, forward);
    if (signal) process.kill(process.pid, signal);
    else process.exitCode = code;
  });
}).catch(fail);
