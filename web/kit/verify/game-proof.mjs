// Game proof harness for estate-web-bundle/1 bundles (G-T10).
// Serves a packaged bundle, opens its index.html in Chromium
// over CDP, and plays the game three ways — each leg on a fresh
// page, each scripted leg run twice for twin-identity:
//
//   auto  the game's deterministic bot plays: must WIN, and the
//         state hash + readback frame hash must be identical
//         across the twin runs;
//   idle  no input: must LOSE exactly at the level's step limit,
//         twin-identical;
//   keys  a real CDP key event (KeyD held) drives the live input
//         path; a fixed run of 'live' steps must displace the
//         hero in +x. (Direction only — the live loop is real
//         time, so this leg is not hash-compared.)
//
// Writes the win frame as a PNG (the N4 pattern) — default
// ./game-proof.png, override with --png. Exit 0 only when every
// leg passes.
//
// --present on|off (default off): off loads the game with
// ?present=off — headless SwiftShader surfaces poison the GPU
// instance on canvas present (measured in the G-T10 proof), so
// headless contexts verify through readback; a desktop-session
// run passes --present on and presents for real.
// --smoke <seconds>: an extra leg that always presents — it
// loads the game with presentation on, lets the live loop run
// for the given seconds, then records whether the device
// survived and captures a compositor screenshot. Sustained
// presentation is a separate surface from the scripted legs,
// so it is measured and reported, never folded into the
// scripted verdict.
//
// --route wayland-hw: the primo Wayland hardware route
// (desktop-session Chromium; see HARDWARE-PROOF.md). The flag
// set below carries the presentation cure of record
// (GT10-PRESENT-ACCOUNT.md): the compositor must run on
// ANGLE-Vulkan. Under Chromium's default GL compositor, the
// canvas image Dawn allocates in its Vulkan device is
// rejected by primo's NVIDIA driver at presentation —
// vkAllocateMemory VK_ERROR_OUT_OF_DEVICE_MEMORY, device lost
// in <0.5 s, with VRAM ~97% free. With
// DefaultANGLEVulkan the image stays in one Vulkan domain
// end to end and presentation sustains (proof: 180 s,
// 25,663 presented frames, no device loss). Explicit
// --flags-json / --env-json override the route's sets.
//
// Usage:
//   node verify/game-proof.mjs --bundle <dir>
//     [--png <path>] [--chrome <path>] [--timeout <ms>]
//     [--present on|off] [--route wayland-hw]
//     [--flags-json '[...]'] [--env-json '{...}']
// With no route or flags given, the hatch headless
// SwiftShader flags are used.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { existsSync, readdirSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join, extname, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';

const args = process.argv.slice(2);
const opt = (name, dflt) => {
  const i = args.indexOf('--' + name);
  return i >= 0 ? args[i + 1] : dflt;
};
const bundleDir = opt('bundle', '');
if (!bundleDir) { console.error('usage: game-proof.mjs --bundle <dir>'); process.exit(2); }
const level = JSON.parse(await readFile(join(resolve(bundleDir), 'level.json'), 'utf8'));
const manifest = JSON.parse(await readFile(join(resolve(bundleDir), 'manifest.json'), 'utf8'));
if (manifest.format !== 'estate-web-bundle/1') {
  console.error(`game-proof: ${bundleDir} is not an estate-web-bundle/1 bundle`);
  process.exit(2);
}

function findChrome() {
  const explicit = opt('chrome', process.env.CHROME_BIN || '');
  if (explicit) return explicit;
  const cache = join(homedir(), '.cache', 'ms-playwright');
  if (existsSync(cache)) {
    for (const entry of readdirSync(cache).sort().reverse()) {
      const p = join(cache, entry, 'chrome-linux64', 'chrome');
      if (entry.startsWith('chromium-') && existsSync(p)) return p;
    }
  }
  return '/usr/bin/chromium';
}

const MIME = {
  '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript',
  '.json': 'application/json', '.glb': 'model/gltf-binary',
};
const server = createServer(async (req, res) => {
  const path = req.url.split('?')[0];
  try {
    const body = await readFile(join(resolve(bundleDir), path === '/' ? '/index.html' : path));
    res.writeHead(200, { 'content-type': MIME[extname(path)] || 'application/octet-stream' });
    res.end(body);
  } catch { res.writeHead(404); res.end('not found'); }
});
await new Promise((res) => server.listen(0, '127.0.0.1', res));
const pagePort = server.address().port;

const defaultFlags = ['--headless=new', '--no-sandbox', '--disable-dev-shm-usage',
  '--enable-unsafe-webgpu', '--enable-unsafe-swiftshader'];
// The wayland-hw route sets (see the header): ozone Wayland in
// the desktop session, compositor on ANGLE-Vulkan.
const waylandHwFlags = ['--ozone-platform=wayland', '--no-sandbox',
  '--disable-dev-shm-usage', '--enable-unsafe-webgpu', '--no-first-run',
  '--window-size=1200,900',
  '--enable-features=Vulkan,VulkanFromANGLE,DefaultANGLEVulkan'];
const waylandHwEnv = {
  XDG_RUNTIME_DIR: '/run/user/1000',
  WAYLAND_DISPLAY: 'wayland-1',
  DBUS_SESSION_BUS_ADDRESS: 'unix:path=/run/user/1000/bus',
};
const route = opt('route', '');
const flags = opt('flags-json', '')
  ? JSON.parse(opt('flags-json'))
  : route === 'wayland-hw' ? waylandHwFlags : defaultFlags;
const extraEnv = {
  ...(route === 'wayland-hw' ? waylandHwEnv : {}),
  ...(opt('env-json', '') ? JSON.parse(opt('env-json')) : {}),
};
const debugPort = 9600 + Math.floor(Math.random() * 300);
const userDataDir = join(tmpdir(), `webgpu-game-${process.pid}`);
const proc = spawn(findChrome(), [
  ...flags,
  `--remote-debugging-port=${debugPort}`, '--remote-debugging-address=127.0.0.1',
  `--user-data-dir=${userDataDir}`,
  'about:blank',
], { stdio: ['ignore', 'ignore', 'pipe'], env: { ...process.env, ...extraEnv } });
let chromeErr = '';
proc.stderr.on('data', (d) => { chromeErr += d; });

const timeoutMs = Number(opt('timeout', '120000'));
const present = opt('present', 'off');
if (present !== 'on' && present !== 'off') {
  console.error(`game-proof: --present must be on or off, got "${present}"`);
  process.exit(2);
}
const verdict = {
  bundle: resolve(bundleDir), title: manifest.title, present,
  level: { orbs: level.orbs.length, stepLimit: level.stepLimit },
  legs: {}, consoleErrors: [],
};
try {
  let page = null;
  for (let i = 0; i < 60 && !page; i++) {
    try {
      const r = await fetch(`http://127.0.0.1:${debugPort}/json/list`);
      const list = await r.json();
      page = list.find((t) => t.type === 'page');
    } catch { await sleep(250); }
  }
  if (!page) throw new Error('no CDP page target; chrome stderr tail: ' + chromeErr.slice(-400));

  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
  let id = 0;
  const pending = new Map();
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
    if (msg.method === 'Runtime.consoleAPICalled' && msg.params.type === 'error') {
      verdict.consoleErrors.push(msg.params.args.map((a) => a.value || a.description || '').join(' '));
    }
    if (msg.method === 'Runtime.exceptionThrown') {
      verdict.consoleErrors.push('exception: ' + (msg.params.exceptionDetails.exception?.description || msg.params.exceptionDetails.text));
    }
  };
  const send = (method, params = {}) => new Promise((res) => {
    const myId = ++id; pending.set(myId, res);
    ws.send(JSON.stringify({ id: myId, method, params }));
  });
  const evaluate = async (expression, awaitPromise = false) => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise });
    if (r.result && r.result.exceptionDetails) {
      throw new Error('evaluate failed: ' + (r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text));
    }
    return r.result && r.result.result ? r.result.result.value : undefined;
  };
  await send('Page.enable');
  await send('Runtime.enable');

  const loadGame = async (presentMode = present) => {
    await send('Page.navigate', { url: `http://127.0.0.1:${pagePort}/index.html${presentMode === 'off' ? '?present=off' : ''}` });
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const g = await evaluate('window.__game ? {ready: !!window.__game.ready, error: window.__game.error || null, adapter: window.__game.adapter || null} : null');
      if (g && g.error) throw new Error('game failed to load: ' + g.error);
      if (g && g.ready) { verdict.adapter = g.adapter; return; }
      await sleep(400);
    }
    throw new Error(`game did not become ready within ${timeoutMs}ms`);
  };

  const scriptedLeg = async (mode) => {
    await loadGame();
    const snap = await evaluate(`(() => { window.__game.reset(); return window.__game.run(100000, '${mode}'); })()`);
    const rb = await evaluate('window.__game.readback()', true);
    return { snapshot: snap, litPixels: rb.litPixels, frameHash: rb.hash, framePng: rb.framePng };
  };

  // Leg 1 — autoplay must win, twin-identical.
  const autoRuns = [await scriptedLeg('auto'), await scriptedLeg('auto')];
  const autoTwin = autoRuns[0].snapshot.hash === autoRuns[1].snapshot.hash
    && autoRuns[0].frameHash === autoRuns[1].frameHash;
  verdict.legs.auto = {
    runs: autoRuns.map(({ framePng, ...rest }) => rest),
    won: autoRuns.every((r) => r.snapshot.status === 'won' && r.snapshot.collected === level.orbs.length),
    lit: autoRuns.every((r) => r.litPixels > 2000),
    twinIdentical: autoTwin,
  };
  if (autoRuns[0].framePng) {
    const pngBuf = Buffer.from(autoRuns[0].framePng, 'base64');
    const pngPath = resolve(opt('png', join(process.cwd(), 'game-proof.png')));
    await writeFile(pngPath, pngBuf);
    verdict.legs.auto.pngPath = pngPath;
    verdict.legs.auto.pngBytes = pngBuf.length;
  }

  // Leg 2 — idle must lose exactly at the step limit, twin-identical.
  const idleRuns = [await scriptedLeg('idle'), await scriptedLeg('idle')];
  verdict.legs.idle = {
    runs: idleRuns.map(({ framePng, ...rest }) => rest),
    lostAtLimit: idleRuns.every((r) => r.snapshot.status === 'lost' && r.snapshot.step === level.stepLimit),
    twinIdentical: idleRuns[0].snapshot.hash === idleRuns[1].snapshot.hash
      && idleRuns[0].frameHash === idleRuns[1].frameHash,
  };

  // Leg 3 — a real key event through the live input path.
  await loadGame();
  await evaluate('window.__game.reset()');
  const before = await evaluate('window.__game.snapshot()');
  await send('Input.dispatchKeyEvent', { type: 'keyDown', code: 'KeyD', key: 'd', windowsVirtualKeyCode: 68, nativeVirtualKeyCode: 68 });
  const after = await evaluate("window.__game.run(30, 'live')");
  await send('Input.dispatchKeyEvent', { type: 'keyUp', code: 'KeyD', key: 'd', windowsVirtualKeyCode: 68, nativeVirtualKeyCode: 68 });
  verdict.legs.keys = {
    heroBefore: before.hero, heroAfter: after.hero,
    movedPlusX: after.hero[0] > before.hero[0] + 0.5,
  };

  // Optional leg — presentation smoke (see header). Always
  // presents, whatever --present says; reported, not gated on.
  const smokeSeconds = Number(opt('smoke', '0'));
  if (smokeSeconds > 0) {
    const errorsBefore = verdict.consoleErrors.length;
    await loadGame('on');
    const t0 = Date.now();
    let lastSnap = await evaluate('window.__game.snapshot()');
    let lostAt = null;
    while (Date.now() - t0 < smokeSeconds * 1000) {
      await sleep(500);
      if (verdict.consoleErrors.slice(errorsBefore).some((e) => e.includes('device lost'))) {
        lostAt = (Date.now() - t0) / 1000;
        break;
      }
      try { lastSnap = await evaluate('window.__game.snapshot()'); } catch { lostAt = (Date.now() - t0) / 1000; break; }
    }
    const shot = await send('Page.captureScreenshot', { format: 'png' });
    const shotBuf = shot.result && shot.result.data ? Buffer.from(shot.result.data, 'base64') : Buffer.alloc(0);
    const shotBytes = shotBuf.length;
    if (shotBytes) {
      const shotPath = resolve(opt('png', join(process.cwd(), 'game-proof.png'))).replace(/\.png$/, '-smoke.png');
      await writeFile(shotPath, shotBuf);
      verdict.legs.smokePngPath = shotPath;
    }
    verdict.legs.smoke = {
      seconds: smokeSeconds, deviceLostAt: lostAt,
      stepsAdvanced: lastSnap ? lastSnap.step : null,
      screenshotBytes: shotBytes,
    };
  }

  verdict.ok = verdict.legs.auto.won && verdict.legs.auto.lit && verdict.legs.auto.twinIdentical
    && typeof verdict.legs.auto.pngBytes === 'number'
    && verdict.legs.idle.lostAtLimit && verdict.legs.idle.twinIdentical
    && verdict.legs.keys.movedPlusX;
  console.log(JSON.stringify(verdict, null, 2));
  process.exitCode = verdict.ok ? 0 : 1;
  ws.close();
} catch (e) {
  verdict.ok = false;
  verdict.error = e.message;
  console.log(JSON.stringify(verdict, null, 2));
  console.error('GAME-PROOF ERROR', e.message);
  process.exitCode = 2;
} finally {
  proc.kill();
  server.close();
}
