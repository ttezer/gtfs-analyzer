// One headless-Chrome validation of a feed through the built UI, for the gtfszip stage 8
// acceptance check. Serves <distDir> with COOP/COEP, loads the page with <query>, sets the
// file input over CDP and waits for the worker's result message.
//
// Usage: node browser_run.mjs <zip> <distDir> <query> <out.json>
//   query e.g. "wasm64=1" or "wasm64=1&gtfszip-blob=1"
// Env: CHROME (binary path), CHROME_NO_SANDBOX=1 (CI containers), RUN_TIMEOUT_MIN (default 45),
//      MAX_SWAP_GB (default 28, stops the run before the machine starts thrashing).
// Writes the result JSON to <out.json> and prints one `SUMMARY {...}` line: wall time from
// file selection to result, peak WASM linear memory (high-water mark), peak RSS of Chrome's
// process group, swap, and the `[time]` stage lines the engine logs.
import { spawn, execSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

const [file, distArg, query, out] = process.argv.slice(2);
const DIST = path.resolve(distArg);
const TIMEOUT_MS = Number(process.env.RUN_TIMEOUT_MIN || 45) * 60e3;
const MAX_SWAP_GB = Number(process.env.MAX_SWAP_GB || 28);
const DARWIN = process.platform === 'darwin';
const CHROME = process.env.CHROME
  || (DARWIN ? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome' : 'google-chrome');

const TY = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css',
  '.wasm': 'application/wasm', '.json': 'application/json', '.svg': 'image/svg+xml' };
const server = http.createServer((q, r) => {
  let p = decodeURIComponent(q.url.split('?')[0]).replace(/^\/gtfs-analyzer/, '');
  if (p.endsWith('/') || !p) p = '/index.html';
  const f = path.join(DIST, p);
  if (!f.startsWith(DIST) || !fs.existsSync(f)) { r.writeHead(404); return r.end(); }
  r.writeHead(200, { 'Content-Type': TY[path.extname(f)] || 'application/octet-stream',
    'Cross-Origin-Opener-Policy': 'same-origin', 'Cross-Origin-Embedder-Policy': 'require-corp' });
  fs.createReadStream(f).pipe(r);
}).listen(0, '127.0.0.1');
await new Promise((r) => server.on('listening', r));
const url = `http://127.0.0.1:${server.address().port}/gtfs-analyzer/?${query}`;

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'stage8-chrome-'));
const t0 = Date.now();
const log = (...a) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}s]`, ...a);
const flags = ['--headless=new', '--remote-debugging-port=0', '--no-first-run', `--user-data-dir=${dir}`,
  '--disable-background-timer-throttling', '--disable-renderer-backgrounding'];
if (process.env.CHROME_NO_SANDBOX === '1') flags.push('--no-sandbox');
const ch = spawn(CHROME, [...flags, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'], detached: true });

const swapGB = () => {
  if (DARWIN) return parseFloat(execSync('sysctl -n vm.swapusage').toString().match(/used = ([\d.]+)M/)[1]) / 1024;
  const mem = fs.readFileSync('/proc/meminfo', 'utf8');
  const kb = (k) => Number((mem.match(new RegExp(`${k}:\\s+(\\d+)`)) || [0, 0])[1]);
  return (kb('SwapTotal') - kb('SwapFree')) / 1048576;
};
// Sum RSS over Chrome's process group (`detached` made Chrome the group leader).
const groupRssKb = () => execSync('ps -eo pgid=,rss=').toString().trim().split('\n')
  .map((l) => l.trim().split(/\s+/).map(Number)).filter(([g]) => g === ch.pid).reduce((s, [, r]) => s + r, 0);

const swap0 = swapGB();
let peakSwap = swap0, peakRss = 0, peakWasm = 0, meta = null, tStart = 0, done = false;
const chunks = [], stages = [];
const finish = (code, why) => {
  if (done) return; done = true;
  try { process.kill(-ch.pid, 'SIGKILL'); } catch {}
  const body = chunks.join('');
  if (body) fs.writeFileSync(out, body);
  console.log('SUMMARY ' + JSON.stringify({ file: path.basename(file), query, ok: code === 0, why,
    wall_s: tStart ? +((Date.now() - tStart) / 1000).toFixed(1) : null,
    peak_wasm_gb: +(peakWasm / 1e9).toFixed(3), peak_chrome_group_rss_gb: +(peakRss / 1048576).toFixed(2),
    swap_start_gb: +swap0.toFixed(2), swap_peak_gb: +peakSwap.toFixed(2), meta, stages, result_bytes: body.length }));
  setTimeout(() => { fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5 }); process.exit(code); }, 1500);
};

const ws = await new Promise((r, j) => {
  let b = '';
  ch.stderr.on('data', (d) => { b += d; const m = b.match(/ws:\/\/\S+/); if (m) r(m[0]); });
  setTimeout(() => j(new Error('Chrome printed no DevTools URL: ' + b.slice(0, 500))), 30000);
});
const s = new WebSocket(ws);
await new Promise((r) => (s.onopen = r));
let id = 0; const P = new Map();
const send = (method, params = {}, sessionId) => new Promise((r) => {
  P.set(++id, r); s.send(JSON.stringify({ id, method, params, sessionId }));
});

// Injected into each worker: remember the WASM memory, report its size every 250 ms and at
// each `[time]` stage line, and forward the result message in 1 MB console chunks.
const PATCH = `(()=>{const g=globalThis;
for(const k of['instantiate','instantiateStreaming']){const o=WebAssembly[k];WebAssembly[k]=async(...a)=>{const r=await o.apply(WebAssembly,a);const i=r.instance||r;if(i.exports&&i.exports.memory)g.__m=i.exports.memory;return r}}
const l=console.log.bind(console);const mem=()=>g.__m?g.__m.buffer.byteLength:0;
setInterval(()=>l('WASMMEM',mem()),250);
console.log=(...a)=>{l(...a);if(typeof a[0]==='string'&&a[0].startsWith('[time]'))l('STAGE',a[0],mem())};
const p=g.postMessage.bind(g);g.postMessage=(x,...r)=>{if(x&&x.type==='result'){l('WASMMEM',mem());const j=JSON.stringify(x.ok?x.result:x.error);const n=Math.ceil(j.length/1e6);for(let i=0;i<n;i++)l('RJ',i,n,j.slice(i*1e6,(i+1)*1e6));l('RESULT',x.ok,j.length)}if(x&&x.type==='engine')l('ENGINE',x.mode);return p(x,...r)}})()`;

s.onmessage = async (e) => {
  const m = JSON.parse(e.data);
  if (m.id) { P.get(m.id)?.(m.result ?? m.error); P.delete(m.id); return; }
  if (m.method === 'Target.attachedToTarget') {
    const q = m.params.sessionId, t = m.params.targetInfo.type;
    await send('Runtime.enable', {}, q);
    if (t === 'worker') await send('Runtime.evaluate', { expression: PATCH }, q);
    send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, q);
    send('Runtime.runIfWaitingForDebugger', {}, q);
  }
  if (m.method === 'Runtime.consoleAPICalled') {
    const a = m.params.args.map((x) => x.value ?? x.description);
    if (a[0] === 'WASMMEM') { peakWasm = Math.max(peakWasm, a[1]); return; }
    if (a[0] === 'RJ') { chunks[a[1]] = a[3]; return; }
    if (a[0] === 'STAGE') {
      stages.push({ stage: a[1], wasm_gb: +(a[2] / 1e9).toFixed(3), t_s: +((Date.now() - tStart) / 1000).toFixed(1) });
      log(a[1], (a[2] / 1e9).toFixed(2), 'GB'); return;
    }
    if (a[0] === 'ENGINE') { log('ENGINE', a[1]); meta = { engine: a[1] }; return; }
    if (a[0] === 'RESULT') { log('RESULT', a[1], a[2]); setTimeout(() => finish(a[1] ? 0 : 1, a[1] ? 'ok' : 'fatal'), 2000); return; }
  }
  if (m.method === 'Runtime.exceptionThrown') log('EXC', JSON.stringify(m.params.exceptionDetails).slice(0, 1500));
  if (m.method === 'Inspector.targetCrashed' || m.method === 'Target.targetCrashed') { log('CRASHED'); finish(3, 'crashed'); }
};

const { targetInfos } = await send('Target.getTargets');
const pg = targetInfos.find((t) => t.type === 'page');
const { sessionId } = await send('Target.attachToTarget', { targetId: pg.targetId, flatten: true });
await send('Target.setDiscoverTargets', { discover: true });
for (const d of ['Runtime', 'DOM', 'Page', 'Inspector']) await send(`${d}.enable`, {}, sessionId);
await send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, sessionId);
await send('Page.navigate', { url }, sessionId);

// Wait for the file input (up to 60 s) instead of a fixed delay: a cold CI runner is slower.
let nodeId = 0;
for (let i = 0; i < 60 && !nodeId; i++) {
  await new Promise((r) => setTimeout(r, 1000));
  const { root } = await send('DOM.getDocument', {}, sessionId);
  nodeId = (await send('DOM.querySelector', { nodeId: root.nodeId, selector: '#file-input' }, sessionId)).nodeId;
}
if (!nodeId) { log('no input'); finish(4, 'no input'); }
else {
  // Let the engine finish loading before the clock starts, as the fixed delay used to.
  await new Promise((r) => setTimeout(r, 5000));
  tStart = Date.now(); log('start', url);
  await send('DOM.setFileInputFiles', { files: [path.resolve(file)], nodeId }, sessionId);
  setInterval(() => {
    try { peakRss = Math.max(peakRss, groupRssKb()); } catch {}
    const u = swapGB(); peakSwap = Math.max(peakSwap, u);
    if (u > MAX_SWAP_GB) { log('WATCHDOG swap', u.toFixed(1)); finish(5, 'swap watchdog'); }
    if (Date.now() - t0 > TIMEOUT_MS) { log('TIMEOUT'); finish(6, 'timeout'); }
  }, 1000);
}
