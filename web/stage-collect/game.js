// Stage Collect — the G-T10 proof game for the estate WebGPU
// web route. A corpus-class slice in miniature: a character in
// a stage, collect every orb before the step limit; win and
// lose states. Written against the kit runtime's API only
// (createRuntime / loadGLB / scene graph / readback) — this
// module is what a title's web build ships, packaged by
// package-game.mjs with the level composed into game.glb.
//
// Determinism contract: the simulation is a fixed-step machine
// (dt = 1/60). Live key events, proof scripts, and the autoplay
// bot all enter through the same per-step axis input, so a run
// is a function of its input sequence alone. The state hash
// covers sim state only (step, hero position, collected set,
// status) — never renderer-side approximations.
import { createRuntime, loadGLB } from './runtime.js';
import * as m4 from './mat4.js';

const DT = 1 / 60;
const SPEED = 2.4;          // units per second
const HERO_REACH = 0.45;    // hero collection reach beyond the orb radius

const hud = document.getElementById('hud');
const canvas = document.getElementById('game');
window.__game = { ready: false };

// Presentation switch: ?present=off runs the full game — sim,
// input, readback — without ever presenting to the canvas.
// Headless SwiftShader surfaces poison the GPU instance on
// present (measured: any mapAsync after a canvas submit aborts
// with "external Instance reference no longer exists"), so
// headless proof contexts drive the game this way; a real
// browser presents normally. Found by the G-T10 proof, first
// run.
const PRESENT = new URLSearchParams(location.search).get('present') !== 'off';

try {
  const level = await (await fetch('./level.json')).json();
  const rt = await createRuntime({ canvas });
  const scene = await loadGLB(rt, './game.glb');

  const heroNode = scene.nodes.find((n) => n.name === level.heroNode);
  if (!heroNode) throw new Error(`hero node "${level.heroNode}" not in scene`);
  const heroBase0 = heroNode.base;
  const orbNodes = level.orbs.map((orb) => {
    const node = scene.nodes.find((n) => n.name === orb.node);
    if (!node) throw new Error(`orb node "${orb.node}" not in scene`);
    return node;
  });

  const size = level.ground.size;
  const clampAt = size / 2 - 0.4;
  const reach = level.orbRadius + HERO_REACH;

  const state = {
    step: 0, x: 0, z: 0, heading: 0,
    collected: new Set(), status: 'playing', winStep: -1,
    log: [],
  };

  const yawQuat = (a) => [0, Math.sin(a / 2), 0, Math.cos(a / 2)];

  function applyVisuals() {
    const move = m4.fromTRS([state.x, 0, state.z], yawQuat(state.heading), [1, 1, 1]);
    heroNode.base = m4.multiply(move, heroBase0);
    level.orbs.forEach((orb, i) => {
      // Collected orbs drop below the stage. (Scale 0 would be
      // the obvious hide, but a zero-scale world matrix is
      // singular and the renderer's normal-matrix invert
      // refuses it — found by the first proof run.)
      const gone = state.collected.has(i);
      const bob = 0.08 * Math.sin(state.step * 0.06 + i * 1.7);
      orbNodes[i].base = m4.fromTRS(
        [orb.at[0], gone ? level.groundY - 5 : orb.y + bob, orb.at[1]],
        yawQuat(state.step * 0.03 + i), [1, 1, 1]);
    });
    scene.update();
  }

  function step(ax, az) {
    if (state.status !== 'playing') return;
    state.x = Math.max(-clampAt, Math.min(clampAt, state.x + ax * SPEED * DT));
    state.z = Math.max(-clampAt, Math.min(clampAt, state.z + az * SPEED * DT));
    if (ax !== 0 || az !== 0) state.heading = Math.atan2(ax, az);
    level.orbs.forEach((orb, i) => {
      if (state.collected.has(i)) return;
      const dx = orb.at[0] - state.x, dz = orb.at[1] - state.z;
      if (dx * dx + dz * dz < reach * reach) state.collected.add(i);
    });
    state.step++;
    if (state.collected.size === level.orbs.length) {
      state.status = 'won'; state.winStep = state.step;
    } else if (state.step >= level.stepLimit) {
      state.status = 'lost';
    }
    applyVisuals();
  }

  // The autoplay bot: steer at the nearest uncollected orb,
  // proportional slowdown inside two reach radii. A pure
  // function of state — the game's demo mode and the proof's
  // win driver.
  function botAxes() {
    let best = -1, bestD2 = Infinity;
    level.orbs.forEach((orb, i) => {
      if (state.collected.has(i)) return;
      const dx = orb.at[0] - state.x, dz = orb.at[1] - state.z;
      const d2 = dx * dx + dz * dz;
      if (d2 < bestD2) { bestD2 = d2; best = i; }
    });
    if (best < 0) return [0, 0];
    const dx = level.orbs[best].at[0] - state.x, dz = level.orbs[best].at[1] - state.z;
    const d = Math.sqrt(bestD2);
    if (d === 0) return [0, 0];
    const s = Math.min(1, d / (2 * reach));
    return [(dx / d) * s, (dz / d) * s];
  }

  // Live input. Key events are logged against the step they
  // arrived at — the log is the run's determinism record.
  const keys = new Set();
  const AXES = {
    KeyW: [0, -1], ArrowUp: [0, -1], KeyS: [0, 1], ArrowDown: [0, 1],
    KeyA: [-1, 0], ArrowLeft: [-1, 0], KeyD: [1, 0], ArrowRight: [1, 0],
  };
  const liveAxes = () => {
    let ax = 0, az = 0;
    for (const code of keys) { const a = AXES[code]; if (a) { ax += a[0]; az += a[1]; } }
    return [Math.max(-1, Math.min(1, ax)), Math.max(-1, Math.min(1, az))];
  };
  window.addEventListener('keydown', (e) => {
    if (AXES[e.code]) { keys.add(e.code); state.log.push({ step: state.step, code: e.code, down: true }); e.preventDefault(); }
  });
  window.addEventListener('keyup', (e) => {
    if (AXES[e.code]) { keys.delete(e.code); state.log.push({ step: state.step, code: e.code, down: false }); e.preventDefault(); }
  });

  const stateHash = () => {
    const text = `${state.step}|${state.x.toFixed(4)}|${state.z.toFixed(4)}|` +
      `${[...state.collected].sort((a, b) => a - b).join(',')}|${state.status}`;
    let hash = 0x811c9dc5;
    for (let i = 0; i < text.length; i++) { hash ^= text.charCodeAt(i); hash = Math.imul(hash, 0x01000193) >>> 0; }
    return hash.toString(16).padStart(8, '0');
  };
  const snapshot = () => ({
    status: state.status, step: state.step, winStep: state.winStep,
    collected: state.collected.size, orbs: level.orbs.length,
    hero: [Number(state.x.toFixed(4)), Number(state.z.toFixed(4))],
    hash: stateHash(),
  });

  // Camera: one fixed stage framing (the proof's determinism
  // needs a fixed camera; a shipped title would track the hero).
  const center = [0, level.groundY + 0.5, 0];
  const eye = [0, level.groundY + size * 0.55, size * 0.66];
  const camera = {
    eye, center, fovY: 0.75, near: 0.1, far: 100,
    view: m4.lookAt(eye, center, [0, 1, 0]),
  };

  const hudText = () => {
    const left = Math.max(0, (level.stepLimit - state.step) / 60).toFixed(1);
    const label = state.status === 'won' ? `WON in ${(state.winStep / 60).toFixed(1)}s`
      : state.status === 'lost' ? 'TIME UP — LOST' : 'COLLECT THE ORBS';
    return `Stage Collect — orbs ${state.collected.size}/${level.orbs.length} · time ${left}s · ${label}` +
      (state.status === 'playing' ? '  (WASD / arrows)' : '');
  };

  applyVisuals();
  if (PRESENT) rt.render(scene, camera);
  hud.textContent = hudText();

  // Live loop: real time accumulated into fixed steps. Humans
  // play here; proofs use run() below and never touch this.
  let last = performance.now(), acc = 0;
  const frame = (now) => {
    acc += Math.min(0.1, (now - last) / 1000); last = now;
    while (acc >= DT) { const [ax, az] = liveAxes(); step(ax, az); acc -= DT; }
    if (PRESENT) rt.render(scene, camera);
    hud.textContent = hudText();
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);

  window.__game = {
    ready: true,
    adapter: rt.census,
    snapshot,
    // Back to the spawn state. Proofs call reset() and run() in
    // one evaluate, so no live-loop step can interleave.
    reset() {
      state.step = 0; state.x = 0; state.z = 0; state.heading = 0;
      state.collected = new Set(); state.status = 'playing'; state.winStep = -1;
      state.log.length = 0; keys.clear();
      applyVisuals();
      hud.textContent = hudText();
      return snapshot();
    },
    inputLog: () => state.log.slice(),
    // Run the sim synchronously: mode 'auto' (bot), 'idle'
    // (no input), or 'live' (whatever keys are currently held).
    run(steps, mode) {
      for (let i = 0; i < steps && state.status === 'playing'; i++) {
        const [ax, az] = mode === 'auto' ? botAxes() : mode === 'live' ? liveAxes() : [0, 0];
        step(ax, az);
      }
      hud.textContent = hudText();
      return snapshot();
    },
    async readback() {
      scene.update();
      const r = await rt.readback(scene, camera, { width: 480, height: 320 });
      const cnv = new OffscreenCanvas(r.width, r.height);
      cnv.getContext('2d').putImageData(
        new ImageData(new Uint8ClampedArray(r.pixels), r.width, r.height), 0, 0);
      const blob = await cnv.convertToBlob({ type: 'image/png' });
      const bytes = new Uint8Array(await blob.arrayBuffer());
      let bin = '';
      for (let i = 0; i < bytes.length; i += 32768) bin += String.fromCharCode(...bytes.subarray(i, i + 32768));
      return { litPixels: r.litPixels, hash: r.hash, framePng: btoa(bin) };
    },
  };
} catch (e) {
  window.__game = { ready: false, error: `${e && e.code ? e.code + ': ' : ''}${e && e.message ? e.message : String(e)}` };
  hud.textContent = 'ERROR ' + window.__game.error;
}
