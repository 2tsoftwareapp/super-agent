#!/usr/bin/env node
// Builds `super-agentd` and the `super-agent` CLI and copies them to src-tauri/binaries/<name>-<target-triple>,
// the name Tauri's `bundle.externalBin` expects. Usage: prepare-sidecar.mjs [--release] [--target <triple>]
import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, chmodSync, existsSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..', 'src-tauri')
const args = process.argv.slice(2)
const release = args.includes('--release')
const ti = args.indexOf('--target')
const host = execFileSync('rustc', ['-vV'], { encoding: 'utf8' }).match(/^host: (.+)$/m)[1]
const triple = ti >= 0 ? args[ti + 1] : process.env.TAURI_ENV_TARGET_TRIPLE || host
const exe = triple.includes('windows') ? '.exe' : ''

const bins = ['super-agentd', 'super-agent']
const cargo = ['build', '--manifest-path', join(root, 'Cargo.toml'), '-p', 'super-agentd', ...bins.flatMap((b) => ['--bin', b])]
if (release) cargo.push('--release')
if (triple !== host) cargo.push('--target', triple)
execFileSync('cargo', cargo, { stdio: 'inherit' })

const profile = release ? 'release' : 'debug'
const outDir = join(root, 'binaries')
mkdirSync(outDir, { recursive: true })
for (const name of bins) {
  const built = join(root, 'target', triple !== host ? triple : '', profile, `${name}${exe}`)
  if (!existsSync(built)) throw new Error(`binary not found at ${built}`)
  const out = join(outDir, `${name}-${triple}${exe}`)
  copyFileSync(built, out)
  chmodSync(out, 0o755)
  console.log(`sidecar ready: ${out}`)
}
