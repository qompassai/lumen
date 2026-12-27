// package-game — the estate WebGPU game packager. Built once in
// the kit; both engine trees drive it through their own
// `web build` hooks (G-T10 design §2: the binding is the GLB
// export form, which is tree-agnostic — measured, not assumed).
//
//   node package-game.mjs --glb <hero.glb> --game <game.js>
//        --level <level.json> --out <dir> [--title <t>] [--force]
//
// What it does: censuses the GLB against the runtime's v1 form
// (refusing by name, with the runtime's own codes), composes the
// level into it (ground + orbs appended — existing buffer
// offsets untouched), copies the runtime's module closure + the
// game module + the resolved level spec, writes the HTML shell,
// and emits an estate-web-bundle/1 manifest (sha256 per file,
// no timestamps — the manifest is a function of the inputs).
// The bundle is self-contained: plain ES modules + game.glb,
// servable by any static host. Node stdlib only, like the rest
// of the kit.
import { readFileSync, writeFileSync, mkdirSync, existsSync, readdirSync, rmSync } from 'node:fs';
import { join, dirname, basename } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import { parseGLB, accessorArray, census, GLBError } from './glb.js';

const kitDir = dirname(fileURLToPath(import.meta.url));
const RUNTIME_FILES = ['runtime.js', 'glb.js', 'mat4.js', 'webgpu.js', 'shaders.js'];

class PackError extends Error {
  constructor(code, message) { super(message); this.name = 'PackError'; this.code = code; }
}
const refuse = (code, message) => { throw new PackError(code, message); };

// ----------------------------------------------------------------
// Args. Bounded: unknown flags and missing values are usage
// errors, never guesses.
function parseArgs(argv) {
  const opts = { force: false };
  const need = { '--glb': 'glb', '--game': 'game', '--level': 'level', '--out': 'out', '--title': 'title' };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--force') { opts.force = true; continue; }
    if (need[a]) {
      if (i + 1 >= argv.length) refuse('usage', `${a} needs a value`);
      opts[need[a]] = argv[++i];
      continue;
    }
    refuse('usage', `unknown argument ${a}`);
  }
  for (const k of ['glb', 'game', 'level', 'out']) {
    if (!opts[k]) refuse('usage', `--${k} is required`);
  }
  return opts;
}

// ----------------------------------------------------------------
// The runtime form census. The checks mirror runtime.js's load
// path and reuse its refusal codes, so a GLB refused here would
// be refused identically at load — the packager fails at build
// time instead of the player's browser doing it.
function checkRuntimeForm(json) {
  if ((json.extensionsRequired || []).length) {
    refuse('extension-required', `GLB requires extensions ${json.extensionsRequired.join(', ')}; none are in the runtime v1 form`);
  }
  for (const mat of json.materials || []) {
    if (mat.alphaMode && mat.alphaMode !== 'OPAQUE') {
      refuse('alpha-mode', `material "${mat.name || ''}" uses alphaMode ${mat.alphaMode}; the runtime form is OPAQUE only`);
    }
    const pbr = mat.pbrMetallicRoughness || {};
    for (const key of ['metallicRoughnessTexture', 'normalTexture', 'occlusionTexture', 'emissiveTexture']) {
      const present = key === 'normalTexture' || key === 'occlusionTexture' || key === 'emissiveTexture' ? mat[key] : pbr[key];
      if (present) refuse('texture-channel', `material "${mat.name || ''}" uses ${key}; the runtime form supports baseColor textures only`);
    }
  }
  for (const mesh of json.meshes || []) {
    for (const prim of mesh.primitives) {
      if (prim.attributes.TANGENT) refuse('tangents', 'TANGENT attributes are out of the runtime v1 form');
      for (const target of prim.targets || []) {
        const keys = Object.keys(target);
        if (keys.length !== 1 || keys[0] !== 'POSITION') {
          refuse('morph-target-attrs', `morph targets with ${keys.join('+') || 'no'} attributes are out of the runtime v1 form; POSITION-only deltas are supported`);
        }
      }
      if ((prim.targets || []).length > 32) {
        refuse('morph-target-count', `${prim.targets.length} morph targets exceeds the runtime v1 cap of 32`);
      }
    }
  }
}

// ----------------------------------------------------------------
// Level spec validation. Bounded and explicit: every field the
// composer consumes is checked here, so composition never
// discovers a bad spec halfway through a write.
function checkLevel(level, json) {
  const names = new Set((json.nodes || []).map((n) => n.name));
  if (!level || typeof level !== 'object') refuse('bad-level', 'level spec is not an object');
  if (!names.has(level.heroNode)) refuse('hero-not-found', `hero node "${level.heroNode}" is not in the GLB`);
  const size = level.ground && level.ground.size;
  if (!(typeof size === 'number' && size > 0 && size <= 512)) refuse('bad-level', 'ground.size must be a number in (0, 512]');
  if (!Array.isArray(level.orbs) || level.orbs.length === 0) refuse('bad-level', 'orbs must be a non-empty array');
  if (level.orbs.length > 64) refuse('bad-level', 'orbs is capped at 64');
  if (!(Number.isInteger(level.stepLimit) && level.stepLimit > 0)) refuse('bad-level', 'stepLimit must be a positive integer');
  if (!(typeof level.orbRadius === 'number' && level.orbRadius > 0 && level.orbRadius <= 4)) {
    refuse('bad-level', 'orbRadius must be a number in (0, 4]');
  }
  const color = (c, what) => {
    if (!Array.isArray(c) || c.length !== 4 || c.some((v) => typeof v !== 'number' || v < 0 || v > 1)) {
      refuse('bad-level', `${what} must be [r, g, b, a] with channels in [0, 1]`);
    }
  };
  color(level.ground.color, 'ground.color');
  level.orbs.forEach((orb, i) => {
    if (!Array.isArray(orb.at) || orb.at.length !== 2 || orb.at.some((v) => typeof v !== 'number')) {
      refuse('bad-level', `orbs[${i}].at must be [x, z]`);
    }
    if (Math.abs(orb.at[0]) > size / 2 || Math.abs(orb.at[1]) > size / 2) {
      refuse('orb-outside-ground', `orbs[${i}] at [${orb.at}] is outside the ${size}-unit ground`);
    }
    color(orb.color, `orbs[${i}].color`);
  });
}

// ----------------------------------------------------------------
// Composition. New geometry is appended to the BIN chunk; the
// hero's bufferViews keep their offsets, so the hero's bytes are
// a strict prefix of the composed BIN.
// shortcut: bounds are accessor-local min/max, not world-space —
// exact for the engines' export form (character geometry authored
// in character space, feet at min.y), wrong for an export that
// nests geometry under translated mesh nodes. Upgrade when such
// an export becomes a packaging subject.
function heroBounds(glb) {
  const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity];
  for (const mesh of glb.json.meshes || []) for (const prim of mesh.primitives) {
    const a = accessorArray(glb, prim.attributes.POSITION);
    for (let i = 0; i < 3; i++) { min[i] = Math.min(min[i], a.min[i]); max[i] = Math.max(max[i], a.max[i]); }
  }
  return { min, max };
}

function compose(glb, level) {
  const json = JSON.parse(JSON.stringify(glb.json));
  const groundY = heroBounds(glb).min[1];
  const size = level.ground.size, h = size / 2, r = level.orbRadius;

  // Geometry payloads (tightly packed, little-endian).
  const chunks = [];
  let binLen = glb.bin.byteLength;
  const pad4 = () => { const p = (4 - (binLen % 4)) % 4; if (p) { chunks.push(new Uint8Array(p)); binLen += p; } };
  const addAccessor = (bytes, componentType, count, type, min, max) => {
    pad4();
    const byteOffset = binLen;
    chunks.push(bytes); binLen += bytes.byteLength;
    json.bufferViews.push({ buffer: 0, byteOffset, byteLength: bytes.byteLength });
    const acc = { bufferView: json.bufferViews.length - 1, componentType, count, type };
    if (min) { acc.min = min; acc.max = max; }
    json.accessors.push(acc);
    return json.accessors.length - 1;
  };
  const f32 = (arr) => new Uint8Array(new Float32Array(arr).buffer);
  const u32 = (arr) => new Uint8Array(new Uint32Array(arr).buffer);

  // Ground: one quad in the XZ plane at groundY, +Y normals.
  const gPos = addAccessor(
    f32([-h, groundY, -h, h, groundY, -h, h, groundY, h, -h, groundY, h]),
    5126, 4, 'VEC3', [-h, groundY, -h], [h, groundY, h]);
  const gNrm = addAccessor(f32([0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0]), 5126, 4, 'VEC3');
  const gIdx = addAccessor(u32([0, 2, 1, 0, 3, 2]), 5125, 6, 'SCALAR');
  // Orb: one octahedron, shared by every orb mesh (colour is the
  // material's, so geometry is written once).
  const oPos = addAccessor(
    f32([0, r, 0, 0, -r, 0, r, 0, 0, -r, 0, 0, 0, 0, r, 0, 0, -r]),
    5126, 6, 'VEC3', [-r, -r, -r], [r, r, r]);
  const oNrm = addAccessor(
    f32([0, 1, 0, 0, -1, 0, 1, 0, 0, -1, 0, 0, 0, 0, 1, 0, 0, -1]),
    5126, 6, 'VEC3');
  const oIdx = addAccessor(
    u32([0, 2, 4, 0, 4, 3, 0, 3, 5, 0, 5, 2, 1, 4, 2, 1, 3, 4, 1, 5, 3, 1, 2, 5]),
    5125, 24, 'SCALAR');

  const material = (name, color) => {
    json.materials.push({
      name, doubleSided: true,
      pbrMetallicRoughness: { baseColorFactor: color, metallicFactor: 0, roughnessFactor: 0.9 },
    });
    return json.materials.length - 1;
  };
  json.meshes.push({
    name: '__ground',
    primitives: [{ attributes: { POSITION: gPos, NORMAL: gNrm }, indices: gIdx, material: material('__ground', level.ground.color) }],
  });
  const groundMesh = json.meshes.length - 1;
  json.nodes.push({ name: '__ground', mesh: groundMesh });
  const newRoots = [json.nodes.length - 1];

  const resolvedOrbs = level.orbs.map((orb, i) => {
    json.meshes.push({
      name: `__orb_${i}`,
      primitives: [{ attributes: { POSITION: oPos, NORMAL: oNrm }, indices: oIdx, material: material(`__orb_${i}`, orb.color) }],
    });
    const y = groundY + r + 0.15;
    json.nodes.push({ name: `orb_${i}`, mesh: json.meshes.length - 1, translation: [orb.at[0], y, orb.at[1]] });
    newRoots.push(json.nodes.length - 1);
    return { ...orb, node: `orb_${i}`, y };
  });

  const scene = json.scenes[json.scene || 0];
  scene.nodes = [...scene.nodes, ...newRoots];
  json.buffers[0].byteLength = binLen;

  const bin = new Uint8Array(binLen);
  bin.set(glb.bin, 0);
  let off = glb.bin.byteLength;
  for (const c of chunks) { bin.set(c, off); off += c.byteLength; }
  return { json, bin, groundY, resolvedOrbs };
}

function writeGLB(json, bin) {
  const jsonBytes = new TextEncoder().encode(JSON.stringify(json));
  const jsonPad = (4 - (jsonBytes.byteLength % 4)) % 4;
  const binPad = (4 - (bin.byteLength % 4)) % 4;
  const total = 12 + 8 + jsonBytes.byteLength + jsonPad + 8 + bin.byteLength + binPad;
  const out = new Uint8Array(total);
  const view = new DataView(out.buffer);
  view.setUint32(0, 0x46546c67, true); view.setUint32(4, 2, true); view.setUint32(8, total, true);
  view.setUint32(12, jsonBytes.byteLength + jsonPad, true); view.setUint32(16, 0x4e4f534a, true);
  out.set(jsonBytes, 20);
  for (let i = 0; i < jsonPad; i++) out[20 + jsonBytes.byteLength + i] = 0x20;
  const binOff = 20 + jsonBytes.byteLength + jsonPad;
  view.setUint32(binOff, bin.byteLength + binPad, true); view.setUint32(binOff + 4, 0x004e4942, true);
  out.set(bin, binOff + 8);
  return out;
}

// ----------------------------------------------------------------
const SHELL = (title) => `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>${title}</title>
<style>
  body { margin: 0; background: #0d0d12; color: #d8d8e0; font: 14px/1.45 ui-monospace, monospace; }
  #wrap { width: 960px; margin: 24px auto; }
  canvas { display: block; background: #08080d; }
  #hud { padding: 8px 2px; min-height: 1.45em; white-space: pre-wrap; }
</style>
</head>
<body>
<div id="wrap">
  <canvas id="game" width="960" height="640"></canvas>
  <div id="hud">loading…</div>
</div>
<script type="module" src="./game.js"></script>
</body>
</html>
`;
const escapeHtml = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

function main() {
  const opts = parseArgs(process.argv.slice(2));
  for (const p of [opts.glb, opts.game, opts.level]) {
    if (!existsSync(p)) refuse('missing-input', `no such file: ${p}`);
  }
  for (const f of RUNTIME_FILES) {
    if (!existsSync(join(kitDir, f))) refuse('kit-incomplete', `kit module ${f} missing beside package-game.mjs`);
  }
  let glb;
  try {
    const bytes = readFileSync(opts.glb);
    glb = parseGLB(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength));
  } catch (e) {
    if (e instanceof GLBError) refuse(e.code, e.message);
    throw e;
  }
  checkRuntimeForm(glb.json);
  let level;
  try { level = JSON.parse(readFileSync(opts.level, 'utf8')); } catch (e) { refuse('bad-level', `level spec unparseable: ${e.message}`); }
  checkLevel(level, glb.json);

  if (existsSync(opts.out)) {
    const entries = readdirSync(opts.out);
    if (entries.length && !opts.force) refuse('out-not-empty', `${opts.out} exists and is not empty (pass --force to replace a bundle)`);
    if (entries.length && opts.force) {
      const prior = join(opts.out, 'manifest.json');
      let ours = false;
      try { ours = JSON.parse(readFileSync(prior, 'utf8')).format === 'estate-web-bundle/1'; } catch { ours = false; }
      if (!ours) refuse('out-foreign', `${opts.out} is not an estate-web-bundle/1 directory; refusing to replace it`);
      rmSync(opts.out, { recursive: true, force: true });
    }
  }
  mkdirSync(opts.out, { recursive: true });

  const { json, bin, groundY, resolvedOrbs } = compose(glb, level);
  const gameGlb = writeGLB(json, bin);
  const title = opts.title || basename(opts.game).replace(/\.js$/, '');
  const resolvedLevel = { ...level, groundY, orbs: resolvedOrbs };

  const files = {};
  const put = (name, bytes) => { writeFileSync(join(opts.out, name), bytes); files[name] = sha256(bytes); };
  for (const f of RUNTIME_FILES) put(f, readFileSync(join(kitDir, f)));
  put('game.js', readFileSync(opts.game));
  put('level.json', Buffer.from(JSON.stringify(resolvedLevel, null, 2) + '\n'));
  put('game.glb', gameGlb);
  put('index.html', Buffer.from(SHELL(escapeHtml(title))));

  const manifest = {
    format: 'estate-web-bundle/1',
    title,
    glb: census(parseGLB(gameGlb.buffer.slice(gameGlb.byteOffset, gameGlb.byteOffset + gameGlb.byteLength))),
    hero: { source: basename(opts.glb), nodes: glb.json.nodes.length },
    level: { orbs: level.orbs.length, stepLimit: level.stepLimit, groundY },
    files,
  };
  writeFileSync(join(opts.out, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n');
  console.log(JSON.stringify(manifest));
}

try {
  main();
} catch (e) {
  if (e instanceof PackError) {
    console.error(`package-game: ${e.code}: ${e.message}`);
    process.exit(2);
  }
  throw e;
}
