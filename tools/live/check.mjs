#!/usr/bin/env node
// Weekly check on live sites: open each site in Bare and in headless Chrome, and compare the words that the page shows.
//
//   tools/live/check.mjs [--only REGEX] [--out DIR] [--jobs N] [--sites FILE]
//
// Bare is `$BARE_DRIVE`, else `bare-drive` of `PATH`. Neither browser has a login or keeps a profile.
// For each site: the share of the different words of Chrome that Bare shows too, and one screenshot of each browser at 1280x800.
//   ok      Bare shows at least 80% of the words
//   less    Bare shows fewer
//   fail    Bare gives an error or no text
//   skip    Chrome shows under 50 words (a bot wall or a network error), so there is nothing to compare
// The result goes to DIR/DATE/ (default ~/.local/share/bare-live): `report.md`, `result.json` and the PNG files. The report starts with the
// sites that were ok in the last full run and are not now. The newest 8 full runs stay. A site can differ between two loads (news, adverts, tests
// of the site): open the two pictures before you call a change a bug.
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { open, sleep } from '../ui/chrome_cdp.mjs';

const { values: opt } = parseArgs({ options: { only: { type: 'string' }, sites: { type: 'string', default: fileURLToPath(new URL('sites.txt', import.meta.url)) }, out: { type: 'string' }, jobs: { type: 'string', default: '3' } } });
const sites = readFileSync(opt.sites, 'utf8').split('\n').filter((l) => l && !l.startsWith('#')).map((l) => l.split(/\s+/))
  .filter(([name]) => !opt.only || new RegExp(opt.only).test(name));
const root = opt.out ?? join(homedir(), '.local/share/bare-live');
const RUN = /^\d{4}-\d{2}-\d{2}T\d{4}$/;
const old = existsSync(root) ? readdirSync(root).filter((d) => RUN.test(d) && existsSync(join(root, d, 'result.json'))).sort() : [];
const last = old.length ? JSON.parse(readFileSync(join(root, old.at(-1), 'result.json'), 'utf8')) : [];
const now = new Date();
const dir = join(root, new Date(now - now.getTimezoneOffset() * 60000).toISOString().slice(0, 16).replace(':', '') + (opt.only ? '-only' : ''));
mkdirSync(dir, { recursive: true });
// The Chrome helper makes its profiles in this folder.
const profiles = (process.env.BARE_TMP = mkdtempSync(join(tmpdir(), 'bare-live-chrome-')));

const SETTLE = 6000;
const WORDS = `[...new Set((document.body?.innerText ?? '').toLowerCase().match(/[\\p{L}\\p{N}]{2,}/gu) ?? [])].slice(0, 5000).join(' ')`;

async function chrome(name, url) {
  const c = await open('/dev/null', 1280, 800, { args: ['--disable-blink-features=AutomationControlled'] });
  try {
    const ua = await c.eval('navigator.userAgent');
    await c.send('Network.setUserAgentOverride', { userAgent: ua.replace('Headless', '') });
    await c.send('Page.navigate', { url });
    for (let i = 0; i < 40 && (await c.eval('document.readyState')) !== 'complete'; i++) await sleep(500);
    await sleep(SETTLE);
    await c.shot(join(dir, `${name}.chrome.png`));
    return (await c.eval(WORDS)) ?? '';
  } finally {
    c.close();
  }
}

// Runs the driver. The words come back through the console in parts, because it cuts a long message.
async function bare(name, url) {
  const tmp = mkdtempSync(join(tmpdir(), 'bare-live-'));
  const steps = join(tmp, 'site.steps');
  // A timer, and not the clock: the driver ends a wait when the page has nothing more to do.
  const js = `(globalThis.__live ??= [setTimeout(() => (__live.done = true), ${SETTLE})], __live.done && document.readyState == 'complete' && (${WORDS}.match(/.{1,400}/gsu)?.forEach((p, i) => console.log('LIVE' + i + ':' + p)), true))`;
  writeFileSync(steps, `timeout 45000\nopen ${url}\nwait js ${JSON.stringify(js)}\nshot page\n`);
  try {
    const t0 = Date.now();
    const p = spawn(process.env.BARE_DRIVE ?? 'bare-drive', ['--profile-mode', 'memory', '--size', '1280x800', '--out', tmp, steps], { env: { ...process.env, BARE_DATA_DIR: '' } });
    let text = '';
    p.stdout.on('data', (d) => (text += d));
    p.stderr.on('data', (d) => (text += d));
    const timer = setTimeout(() => p.kill('SIGKILL'), 120000);
    const code = await new Promise((r) => p.on('close', (c, s) => r(s ?? c)).on('error', (e) => { text += e.message; r('error'); }));
    clearTimeout(timer);
    const file = join(tmp, 'result.json');
    const raw = existsSync(file) ? readFileSync(file, 'utf8') : '';
    const errors = raw ? [...new Set(JSON.parse(raw).console.filter((c) => c.level === 'error').map((c) => c.text.split('\n')[0].slice(0, 160)))].slice(0, 3) : [];
    const parts = new Map([...raw.matchAll(/LIVE(\d+):([^"\\]*)/g)].map((m) => [m[1], m[2]]));
    const png = readdirSync(tmp).find((f) => f.endsWith('.png'));
    if (png) writeFileSync(join(dir, `${name}.bare.png`), readFileSync(join(tmp, png)));
    return { errors, words: [...parts.values()].join(''), ms: Date.now() - t0, error: code === 0 ? '' : `exit ${code}: ${(text.match(/the page stopped: (.*?)\) \(/)?.[1] ?? text.match(/panicked at ([^]*?)\nnote:/)?.[1].replace('\n', ' ') ?? text.match(/ FAIL (.*)/)?.[1] ?? text.trim().split('\n').at(-1)).slice(0, 200)}` };
  } finally {
    rmSync(tmp, { recursive: true });
  }
}

const set = (s) => new Set(s.split(' ').filter(Boolean));
async function check([name, url]) {
  const [c, b] = await Promise.all([chrome(name, url).catch((e) => { console.error(`${name}: Chrome: ${e.message}`); return ''; }), bare(name, url)]);
  const want = set(c), have = set(b.words);
  const share = want.size ? [...want].filter((w) => have.has(w)).length / want.size : 0;
  const status = want.size < 50 ? 'skip' : b.error || !have.size ? 'fail' : share >= 0.8 ? 'ok' : 'less';
  const r = { name, url, status, share: Math.round(share * 100), chrome: want.size, bare: have.size, ms: b.ms, error: b.error, errors: b.errors, missing: [...want].filter((w) => !have.has(w)).slice(0, 12) };
  console.log(`${status.padEnd(4)} ${String(r.share).padStart(3)}% ${name} ${r.error}`);
  return r;
}

const result = [];
const queue = [...sites];
await Promise.all(Array.from({ length: Number(opt.jobs) }, async () => { while (queue.length) result.push(await check(queue.shift())); }));
const rank = ['fail', 'less', 'skip', 'ok'];
result.sort((a, b) => rank.indexOf(a.status) - rank.indexOf(b.status) || a.share - b.share);
const lost = result.filter((r) => ['fail', 'less'].includes(r.status) && last.some((l) => l.name === r.name && l.status === 'ok'));
const n = (s) => result.filter((r) => r.status === s).length;
const head = `${n('ok')} ok, ${n('less')} less, ${n('fail')} fail, ${n('skip')} skip. Worse than the last run: ${lost.map((r) => r.name).join(', ') || 'none'}.`;
const cell = (s) => s.replaceAll('|', '\\|');
writeFileSync(join(dir, 'result.json'), JSON.stringify(result, null, 1));
writeFileSync(join(dir, 'report.md'), `# Bare on live sites\n\n${head}\n\n| Site | Status | Words | Bare / Chrome | Errors and missing words |\n| --- | --- | --- | --- | --- |\n${result.map((r) => `| [${r.name}](${r.url}) | ${r.status} | ${r.share}% | ${r.bare} / ${r.chrome} | ${cell(r.error || (r.status === 'ok' ? '' : [...r.errors, r.missing.join(' ')].join('; ')))} |`).join('\n')}\n`);
// Only runs of this script have a name of this form.
if (!opt.only) for (const d of old.slice(0, -7)) rmSync(join(root, d), { recursive: true });
rmSync(profiles, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
console.log(`${head}\n${join(dir, 'report.md')}`);
