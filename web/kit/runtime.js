// runtime — the estate WebGPU scene runtime (Q2 build).
// Scene graph + GLB loader + skinned PBR-subset renderer on the
// kit's bootstrap. Scope is RUNTIME-DESIGN.md §2; the named-out
// list (§5) is refused by name at load, never half-supported.
// Zero dependencies; editor-agnostic by design (Q3 ruling).
import { initWebGPU, uniformBuffer, storageBuffer, computePipeline, readBuffer } from './webgpu.js';
import { SPRING, SPRING_WGSL } from './shaders.js';
import { parseGLB, accessorArray, imageBytes, GLBError } from './glb.js';
import * as m4 from './mat4.js';

export { GLBError };

// ------------------------------------------------------------------
// Shader. One module, two variants: skinned (joint attributes +
// joint-matrix storage buffer) and unskinned. Lighting is the
// design's two-term model: one directional + hemisphere ambient,
// Blinn-Phong specular shaped by the glTF metallic/roughness
// factors. shortcut: no Cook-Torrance/IBL — upgrade when an estate
// export ships the texture channels that need it (design §5).
function shaderSource(skinned, morph = false) {
  return /* wgsl */`
struct Uniforms {
  viewProj : mat4x4f,
  model : mat4x4f,
  normalMat : mat4x4f,
  baseColor : vec4f,
  camPos : vec4f,
  lightDir : vec4f,
  ambient : vec4f,
  misc : vec4f, // x: metallic, y: roughness
};
@group(0) @binding(0) var<uniform> u : Uniforms;
@group(0) @binding(1) var baseTex : texture_2d<f32>;
@group(0) @binding(2) var baseSamp : sampler;
${skinned ? '@group(0) @binding(3) var<storage, read> jointMats : array<mat4x4f>;' : ''}
${morph ? `
struct MorphUniforms { weights : array<vec4f, 8>, info : vec4u }; // 32 weights packed as vec4f (stride-16 by construction); info.x: target count, info.y: vertex count
@group(0) @binding(4) var<storage, read> morphPos : array<f32>;
@group(0) @binding(5) var<uniform> morph : MorphUniforms;` : ''}

struct VsIn {
  @location(0) pos : vec3f,
  @location(1) normal : vec3f,
  @location(2) uv : vec2f,
  ${skinned ? '@location(3) joints : vec4u,\n  @location(4) weights : vec4f,' : ''}
  @builtin(vertex_index) vindex : u32,
};
struct VsOut {
  @builtin(position) clip : vec4f,
  @location(0) normal : vec3f,
  @location(1) uv : vec2f,
  @location(2) worldPos : vec3f,
};

@vertex
fn vs(in : VsIn) -> VsOut {
  var pos = in.pos;
  ${morph ? `
  for (var t = 0u; t < morph.info.x; t++) {
    let w = morph.weights[t >> 2u][t & 3u];
    if (w != 0.0) {
      let base = (t * morph.info.y + in.vindex) * 3u;
      pos += w * vec3f(morphPos[base], morphPos[base + 1u], morphPos[base + 2u]);
    }
  }` : ''}
  var local = vec4f(pos, 1.0);
  var nrm = in.normal;
  ${skinned ? `
  let skinMat = in.weights.x * jointMats[in.joints.x]
              + in.weights.y * jointMats[in.joints.y]
              + in.weights.z * jointMats[in.joints.z]
              + in.weights.w * jointMats[in.joints.w];
  local = skinMat * local;
  nrm = mat3x3f(skinMat[0].xyz, skinMat[1].xyz, skinMat[2].xyz) * nrm;` : ''}
  let world = u.model * local;
  var out : VsOut;
  out.clip = u.viewProj * world;
  out.normal = mat3x3f(u.normalMat[0].xyz, u.normalMat[1].xyz, u.normalMat[2].xyz) * nrm;
  out.uv = in.uv;
  out.worldPos = world.xyz;
  return out;
}

@fragment
fn fs(in : VsOut) -> @location(0) vec4f {
  let base = textureSample(baseTex, baseSamp, in.uv) * u.baseColor;
  let N = normalize(in.normal);
  let L = normalize(-u.lightDir.xyz);
  let diff = max(dot(N, L), 0.0);
  let hemi = 0.5 + 0.5 * N.y;
  let amb = u.ambient.rgb * mix(0.55, 1.0, hemi);
  let V = normalize(u.camPos.xyz - in.worldPos);
  let H = normalize(L + V);
  let shininess = mix(128.0, 5.0, u.misc.y);
  let spec = pow(max(dot(N, H), 0.0), shininess) * (1.0 - 0.7 * u.misc.y) * (1.0 - 0.5 * u.misc.x);
  let lit = base.rgb * (amb + diff) + spec * diff;
  return vec4f(lit, base.a);
}
`;
}

/** Shader variants, exported for the static WGSL checks. */
export const RUNTIME_WGSL = {
  skinned: shaderSource(true), unskinned: shaderSource(false),
  skinnedMorph: shaderSource(true, true), morph: shaderSource(false, true),
};

// ------------------------------------------------------------------
export async function createRuntime(opts = {}) {
  const { device, census } = await initWebGPU(opts);
  const rt = {
    device, census,
    canvas: opts.canvas || null,
    ctx: null,
    pipelines: new Map(),
    whiteTex: null,
    depthCache: new Map(),
    light: { dir: [-0.45, -0.8, -0.6], ambient: [0.38, 0.4, 0.46] },
  };
  rt.whiteTex = device.createTexture({
    size: [1, 1], format: 'rgba8unorm',
    usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST,
  });
  device.queue.writeTexture({ texture: rt.whiteTex }, new Uint8Array([255, 255, 255, 255]), { bytesPerRow: 4 }, [1, 1]);
  rt.render = (scene, camera) => renderToCanvas(rt, scene, camera);
  rt.readback = (scene, camera, size) => readbackScene(rt, scene, camera, size);
  rt.frameCamera = (scene, fovY = 0.7) => frameCamera(scene, fovY);
  return rt;
}

// ------------------------------------------------------------------
// GLB loading. Builds the node graph and every GPU resource up
// front; scene.update() then only moves matrices.
export async function loadGLB(rt, source) {
  const buffer = source instanceof ArrayBuffer ? source : await (await fetch(source)).arrayBuffer();
  const glb = parseGLB(buffer);
  const { json } = glb;
  const device = rt.device;

  if ((json.extensionsRequired || []).length) {
    throw new GLBError('extension-required', `GLB requires extensions ${json.extensionsRequired.join(', ')}; none are in v1 scope (design §5)`);
  }
  for (const mat of json.materials || []) {
    if (mat.alphaMode && mat.alphaMode !== 'OPAQUE') {
      throw new GLBError('alpha-mode', `material "${mat.name || ''}" uses alphaMode ${mat.alphaMode}; v1 renders OPAQUE only`);
    }
    const pbr = mat.pbrMetallicRoughness || {};
    for (const key of ['metallicRoughnessTexture', 'normalTexture', 'occlusionTexture', 'emissiveTexture']) {
      const present = key === 'normalTexture' || key === 'occlusionTexture' || key === 'emissiveTexture'
        ? mat[key] : pbr[key];
      if (present) throw new GLBError('texture-channel', `material "${mat.name || ''}" uses ${key}; v1 supports baseColor textures only (design §5)`);
    }
  }
  for (const mesh of json.meshes || []) {
    for (const prim of mesh.primitives) {
      if (prim.attributes.TANGENT) throw new GLBError('tangents', 'TANGENT attributes need normal maps; out of v1 scope (design §5)');
      for (const target of prim.targets || []) {
        const keys = Object.keys(target);
        if (keys.length !== 1 || keys[0] !== 'POSITION') {
          throw new GLBError('morph-target-attrs', `morph targets with ${keys.join('+') || 'no'} attributes are out of v1 scope; POSITION-only deltas are supported (design §2)`);
        }
      }
      if ((prim.targets || []).length > 32) {
        throw new GLBError('morph-target-count', `${prim.targets.length} morph targets exceeds the v1 cap of 32`);
      }
    }
  }

  // Textures (embedded images via ImageBitmap).
  const textures = [];
  for (const tex of json.textures || []) {
    const { bytes, mimeType } = imageBytes(glb, tex.source);
    const bitmap = await createImageBitmap(new Blob([bytes], { type: mimeType }));
    const gpuTex = device.createTexture({
      size: [bitmap.width, bitmap.height],
      format: 'rgba8unorm',
      usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST | GPUTextureUsage.RENDER_ATTACHMENT,
    });
    device.queue.copyExternalImageToTexture({ source: bitmap }, { texture: gpuTex }, [bitmap.width, bitmap.height]);
    const samplerDef = (json.samplers || [])[tex.sampler || 0] || {};
    const wrap = (v) => v === 33071 ? 'clamp-to-edge' : v === 33648 ? 'mirror-repeat' : 'repeat';
    const filt = (v) => v === 9728 ? 'nearest' : 'linear';
    const sampler = device.createSampler({
      magFilter: filt(samplerDef.magFilter),
      minFilter: filt(samplerDef.minFilter),
      addressModeU: wrap(samplerDef.wrapS), addressModeV: wrap(samplerDef.wrapT),
    });
    textures.push({ view: gpuTex.createView(), sampler });
  }

  // Skins: inverse bind matrices now; joint matrices per frame.
  const skins = (json.skins || []).map((skin) => {
    const ibmAcc = accessorArray(glb, skin.inverseBindMatrices);
    const ibms = [];
    for (let i = 0; i < skin.joints.length; i++) ibms.push(ibmAcc.array.slice(i * 16, i * 16 + 16));
    const jointMats = new Float32Array(skin.joints.length * 16);
    const buffer = device.createBuffer({
      size: jointMats.byteLength,
      usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST,
    });
    return { joints: skin.joints, ibms, jointMats, buffer };
  });

  // Nodes.
  const nodes = (json.nodes || []).map((def, i) => ({
    index: i,
    name: def.name || `node${i}`,
    base: def.matrix ? new Float32Array(def.matrix) : m4.fromTRS(
      def.translation || [0, 0, 0], def.rotation || [0, 0, 0, 1], def.scale || [1, 1, 1]),
    offset: [0, 0, 0],
    local: m4.identity(),
    world: m4.identity(),
    children: def.children || [],
    parent: -1,
    mesh: def.mesh !== undefined ? def.mesh : -1,
    skin: def.skin !== undefined ? skins[def.skin] : null,
    prims: [],
  }));
  for (const n of nodes) for (const c of n.children) nodes[c].parent = n.index;

  const vbuf = (typed, usage) => {
    const buf = device.createBuffer({ size: typed.byteLength, usage: usage | GPUBufferUsage.COPY_DST });
    device.queue.writeBuffer(buf, 0, typed);
    return buf;
  };
  const asFloatWeights = (acc) => {
    if (acc.array instanceof Float32Array) return acc.array;
    const max = acc.array instanceof Uint8Array ? 255 : 65535;
    const out = new Float32Array(acc.array.length);
    for (let i = 0; i < acc.array.length; i++) out[i] = acc.array[i] / max;
    return out;
  };

  // Mesh primitives -> GPU records.
  for (const node of nodes) {
    if (node.mesh < 0) continue;
    for (const prim of json.meshes[node.mesh].primitives) {
      const attrs = prim.attributes;
      const pos = accessorArray(glb, attrs.POSITION);
      (node.boundsList = node.boundsList || []).push({ min: pos.min, max: pos.max });
      const record = {
        node, material: json.materials[prim.material],
        count: 0, indexBuffer: null, indexFormat: 'uint32',
        buffers: [], skin: node.skin, jointsFormat: null, morph: null,
      };
      const slots = [[0, pos.array, 'float32x3']];
      slots.push([1, accessorArray(glb, attrs.NORMAL).array, 'float32x3']);
      slots.push([2, attrs.TEXCOORD_0 !== undefined ? accessorArray(glb, attrs.TEXCOORD_0).array : new Float32Array(pos.count * 2), 'float32x2']);
      if (attrs.JOINTS_0 !== undefined) {
        const j = accessorArray(glb, attrs.JOINTS_0);
        record.jointsFormat = j.array instanceof Uint8Array ? 'uint8x4' : 'uint16x4';
        slots.push([3, j.array, record.jointsFormat]);
        slots.push([4, asFloatWeights(accessorArray(glb, attrs.WEIGHTS_0)), 'float32x4']);
      }
      record.buffers = slots.map(([loc, arr, format]) => ({
        location: loc, buffer: vbuf(arr, GPUBufferUsage.VERTEX), format,
        arrayStride: arr.BYTES_PER_ELEMENT * (format === 'float32x3' ? 3 : format === 'float32x2' ? 2 : 4),
      }));
      if (prim.indices !== undefined) {
        const idx = accessorArray(glb, prim.indices);
        record.indexBuffer = vbuf(idx.array, GPUBufferUsage.INDEX);
        record.indexFormat = idx.array instanceof Uint16Array ? 'uint16' : 'uint32';
        record.count = idx.count;
      } else {
        record.count = pos.count;
      }
      if (prim.targets && prim.targets.length) {
        const deltas = new Float32Array(prim.targets.length * pos.count * 3);
        prim.targets.forEach((t, ti) => {
          deltas.set(accessorArray(glb, t.POSITION).array, ti * pos.count * 3);
        });
        const meshWeights = json.meshes[node.mesh].weights || [];
        record.morph = {
          count: prim.targets.length,
          vertCount: pos.count,
          weights: Float32Array.from({ length: prim.targets.length }, (_, i) => meshWeights[i] || 0),
          posBuffer: vbuf(deltas, GPUBufferUsage.STORAGE),
          uniform: device.createBuffer({ size: 144, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST }),
        };
      }
      record.uniform = device.createBuffer({
        size: 288, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
      });
      const texRef = record.material && record.material.pbrMetallicRoughness
        && record.material.pbrMetallicRoughness.baseColorTexture;
      const tex = texRef ? textures[texRef.index] : null;
      record.texView = tex ? tex.view : rt.whiteTex.createView();
      record.sampler = tex ? tex.sampler : device.createSampler({});
      node.prims.push(record);
    }
  }

  const sceneDef = json.scenes[json.scene || 0];
  const scene = {
    rt, nodes,
    roots: sceneDef.nodes.slice(),
    skins,
    stats: {
      nodes: nodes.length,
      primitives: nodes.reduce((n, x) => n + x.prims.length, 0),
      joints: skins.reduce((n, s) => n + s.joints.length, 0),
      textures: textures.length,
    },
  };
  scene.update = () => updateScene(scene);
  scene.attachSpring = (nodeName, steps) => attachSpring(scene, nodeName, steps);
  scene.setMorphWeights = (weights) => {
    let set = 0;
    for (const node of nodes) for (const prim of node.prims) {
      if (prim.morph) { prim.morph.weights.set(weights.subarray(0, prim.morph.count)); set++; }
    }
    return set;
  };
  updateScene(scene);
  return scene;
}

function updateScene(scene) {
  const walk = (idx, parentWorld) => {
    const node = scene.nodes[idx];
    const off = m4.identity();
    off[12] = node.offset[0]; off[13] = node.offset[1]; off[14] = node.offset[2];
    node.local = m4.multiply(off, node.base);
    node.world = parentWorld ? m4.multiply(parentWorld, node.local) : node.local;
    for (const c of node.children) walk(c, node.world);
  };
  for (const r of scene.roots) walk(r, null);
  for (const skin of scene.skins) {
    skin.joints.forEach((jointNode, i) => {
      const jm = m4.multiply(scene.nodes[jointNode].world, skin.ibms[i]);
      skin.jointMats.set(jm, i * 16);
    });
    scene.rt.device.queue.writeBuffer(skin.buffer, 0, skin.jointMats);
  }
}

/** Scene bounds from bind-pose accessor min/max, world-transformed. */
export function sceneBounds(scene) {
  const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity];
  for (const node of scene.nodes) {
    if (!node.boundsList) continue;
    for (const b of node.boundsList) {
      for (const x of [0, 1]) for (const y of [0, 1]) for (const z of [0, 1]) {
        const p = m4.transformPoint(node.world, [x ? b.max[0] : b.min[0], y ? b.max[1] : b.min[1], z ? b.max[2] : b.min[2]]);
        for (let i = 0; i < 3; i++) { min[i] = Math.min(min[i], p[i]); max[i] = Math.max(max[i], p[i]); }
      }
    }
  }
  return { min, max };
}

export function frameCamera(scene, fovY = 0.7) {
  const { min, max } = sceneBounds(scene);
  const center = [0, 1, 2].map((i) => (min[i] + max[i]) / 2);
  const radius = Math.hypot(max[0] - min[0], max[1] - min[1], max[2] - min[2]) / 2 || 1;
  const dist = radius / Math.tan(fovY / 2) * 1.15;
  const dir = [0.55, 0.32, 1];
  const dl = Math.hypot(...dir);
  const eye = center.map((c, i) => c + (dir[i] / dl) * dist);
  const view = m4.lookAt(eye, center, [0, 1, 0]);
  return { eye, center, fovY, near: dist / 100, far: dist * 30, view };
}

// ------------------------------------------------------------------
// Pipelines, cached per (skinned, morph, joints format, cull, format).
function pipelineFor(rt, skinned, morph, jointsFormat, doubleSided, format) {
  const key = `${skinned}|${morph}|${jointsFormat}|${doubleSided}|${format}`;
  if (rt.pipelines.has(key)) return rt.pipelines.get(key);
  const device = rt.device;
  const module = device.createShaderModule({ code: shaderSource(skinned, morph) });
  const buffers = [
    { arrayStride: 12, attributes: [{ shaderLocation: 0, format: 'float32x3', offset: 0 }] },
    { arrayStride: 12, attributes: [{ shaderLocation: 1, format: 'float32x3', offset: 0 }] },
    { arrayStride: 8, attributes: [{ shaderLocation: 2, format: 'float32x2', offset: 0 }] },
  ];
  if (skinned) {
    buffers.push({
      arrayStride: jointsFormat === 'uint8x4' ? 4 : 8,
      attributes: [{ shaderLocation: 3, format: jointsFormat, offset: 0 }],
    });
    buffers.push({ arrayStride: 16, attributes: [{ shaderLocation: 4, format: 'float32x4', offset: 0 }] });
  }
  const pipe = device.createRenderPipeline({
    layout: 'auto',
    vertex: { module, entryPoint: 'vs', buffers },
    fragment: { module, entryPoint: 'fs', targets: [{ format }] },
    primitive: { topology: 'triangle-list', cullMode: doubleSided ? 'none' : 'back' },
    depthStencil: { format: 'depth24plus', depthWriteEnabled: true, depthCompare: 'less' },
  });
  rt.pipelines.set(key, pipe);
  return pipe;
}

function depthFor(rt, width, height) {
  const key = `${width}x${height}`;
  if (!rt.depthCache.has(key)) {
    rt.depthCache.set(key, rt.device.createTexture({
      size: [width, height], format: 'depth24plus',
      usage: GPUTextureUsage.RENDER_ATTACHMENT,
    }));
  }
  return rt.depthCache.get(key);
}

const CLEAR = { r: 0.05, g: 0.05, b: 0.08, a: 1 };

function drawScene(rt, scene, camera, view, width, height) {
  const device = rt.device;
  const format = view.format;
  const aspect = width / height;
  const proj = m4.perspective(camera.fovY, aspect, camera.near, camera.far);
  const viewProj = m4.multiply(proj, camera.view);
  const enc = device.createCommandEncoder();
  const pass = enc.beginRenderPass({
    colorAttachments: [{ view: view.view, clearValue: CLEAR, loadOp: 'clear', storeOp: 'store' }],
    depthStencilAttachment: {
      view: depthFor(rt, width, height).createView(),
      depthClearValue: 1, depthLoadOp: 'clear', depthStoreOp: 'store',
    },
  });
  const scratch = new ArrayBuffer(288);
  const f32 = new Float32Array(scratch);
  for (const node of scene.nodes) {
    for (const prim of node.prims) {
      const skinned = !!prim.skin;
      const mat = prim.material || {};
      const pbr = mat.pbrMetallicRoughness || {};
      const pipe = pipelineFor(rt, skinned, !!prim.morph, prim.jointsFormat, !!mat.doubleSided, format);
      f32.set(viewProj, 0);
      f32.set(node.world, 16);
      f32.set(m4.transpose(m4.invert(node.world)), 32);
      const bc = pbr.baseColorFactor || [1, 1, 1, 1];
      f32.set(bc, 48);
      f32.set([...camera.eye, 1], 52);
      f32.set([...rt.light.dir, 0], 56);
      f32.set([...rt.light.ambient, 1], 60);
      f32.set([pbr.metallicFactor ?? 0, pbr.roughnessFactor ?? 1, 0, 0], 64);
      device.queue.writeBuffer(prim.uniform, 0, scratch);
      const entries = [
        { binding: 0, resource: { buffer: prim.uniform } },
        { binding: 1, resource: prim.texView },
        { binding: 2, resource: prim.sampler },
      ];
      if (skinned) entries.push({ binding: 3, resource: { buffer: prim.skin.buffer } });
      if (prim.morph) {
        const mscratch = new ArrayBuffer(144);
        const mf = new Float32Array(mscratch);
        prim.morph.weights.forEach((w, i) => { mf[i] = w; }); // weights packed as array<vec4f, 8>
        new Uint32Array(mscratch).set([prim.morph.count, prim.morph.vertCount, 0, 0], 32);
        device.queue.writeBuffer(prim.morph.uniform, 0, mscratch);
        entries.push({ binding: 4, resource: { buffer: prim.morph.posBuffer } });
        entries.push({ binding: 5, resource: { buffer: prim.morph.uniform } });
      }
      const bg = device.createBindGroup({ layout: pipe.getBindGroupLayout(0), entries });
      pass.setPipeline(pipe);
      pass.setBindGroup(0, bg);
      prim.buffers.forEach((b, i) => pass.setVertexBuffer(i, b.buffer));
      if (prim.indexBuffer) {
        pass.setIndexBuffer(prim.indexBuffer, prim.indexFormat);
        pass.drawIndexed(prim.count);
      } else {
        pass.draw(prim.count);
      }
    }
  }
  pass.end();
  return enc.finish();
}

function renderToCanvas(rt, scene, camera) {
  if (!rt.canvas) throw new Error('createRuntime: no canvas was given');
  if (!rt.ctx) {
    rt.ctx = rt.canvas.getContext('webgpu');
    rt.ctx.configure({ device: rt.device, format: navigator.gpu.getPreferredCanvasFormat() });
  }
  const tex = rt.ctx.getCurrentTexture();
  const cmd = drawScene(rt, scene, camera,
    { view: tex.createView(), format: tex.format }, rt.canvas.width, rt.canvas.height);
  rt.device.queue.submit([cmd]);
}

async function readbackScene(rt, scene, camera, { width = 480, height = 320 } = {}) {
  const device = rt.device;
  const tex = device.createTexture({
    size: [width, height], format: 'rgba8unorm',
    usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC,
  });
  const cmd = drawScene(rt, scene, camera, { view: tex.createView(), format: 'rgba8unorm' }, width, height);
  const bytesPerRow = Math.ceil((width * 4) / 256) * 256;
  const buf = device.createBuffer({ size: bytesPerRow * height, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST });
  const enc = device.createCommandEncoder();
  enc.copyTextureToBuffer({ texture: tex }, { buffer: buf, bytesPerRow }, [width, height]);
  device.queue.submit([cmd, enc.finish()]);
  await buf.mapAsync(GPUMapMode.READ);
  const px = new Uint8Array(buf.getMappedRange());
  let lit = 0, hash = 0x811c9dc5;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = y * bytesPerRow + x * 4;
      if (Math.abs(px[i] - 13) > 10 || Math.abs(px[i + 1] - 13) > 10 || Math.abs(px[i + 2] - 20) > 10) lit++;
      for (let b = 0; b < 4; b++) { hash ^= px[i + b]; hash = Math.imul(hash, 0x01000193) >>> 0; }
    }
  }
  const pixels = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y++) {
    pixels.set(px.subarray(y * bytesPerRow, y * bytesPerRow + width * 4), y * width * 4);
  }
  buf.unmap(); buf.destroy(); tex.destroy();
  return { litPixels: lit, hash: hash.toString(16).padStart(8, '0'), width, height, pixels };
}

// ------------------------------------------------------------------
// SpringDriver: the kit's SPRING compute kernel driving a node's
// local offset. Fixed timestep, fixed step count — deterministic,
// like every kit proof. Particle 0's displacement from rest is
// the offset (the kit kernel's own initial condition gives it a
// non-trivial swing).
async function attachSpring(scene, nodeName, steps = 30) {
  const rt = scene.rt;
  const device = rt.device;
  const node = scene.nodes.find((n) => n.name === nodeName);
  if (!node) throw new Error(`attachSpring: no node named "${nodeName}"`);
  const init = new Float32Array(SPRING.count * 4);
  for (let i = 0; i < SPRING.count; i++) {
    const cx = (i % SPRING.cols) - (SPRING.cols - 1) * 0.5;
    const cy = Math.floor(i / SPRING.cols) - (SPRING.count / SPRING.cols - 1) * 0.5;
    init[i * 4] = cx * SPRING.spacing + 0.25 * Math.sin(i);
    init[i * 4 + 1] = cy * SPRING.spacing + 0.15 * Math.cos(i * 1.7);
  }
  const bytes = SPRING.count * 16;
  const bufA = storageBuffer(device, init);
  const bufB = device.createBuffer({ size: bytes, usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC | GPUBufferUsage.COPY_DST });
  const paramsBuf = new ArrayBuffer(16);
  new Float32Array(paramsBuf).set([SPRING.dt, SPRING.stiffness, SPRING.damping]);
  new Uint32Array(paramsBuf).set([SPRING.count], 3);
  const params = uniformBuffer(device, new Uint8Array(paramsBuf));
  const pipe = await computePipeline(device, SPRING_WGSL, 'main', true);
  const layout = pipe.getBindGroupLayout(0);
  const mk = (inp, out) => device.createBindGroup({
    layout, entries: [
      { binding: 0, resource: { buffer: params } },
      { binding: 1, resource: { buffer: inp } },
      { binding: 2, resource: { buffer: out } },
    ],
  });
  const enc = device.createCommandEncoder();
  for (let s = 0; s < steps; s++) {
    const pass = enc.beginComputePass();
    pass.setPipeline(pipe);
    pass.setBindGroup(0, s % 2 === 0 ? mk(bufA, bufB) : mk(bufB, bufA));
    pass.dispatchWorkgroups(1);
    pass.end();
  }
  device.queue.submit([enc.finish()]);
  const finalBuf = steps % 2 === 0 ? bufA : bufB;
  const state = new Float32Array(await readBuffer(device, finalBuf, bytes));
  const rest = [-(SPRING.cols - 1) * 0.5 * SPRING.spacing, -(SPRING.count / SPRING.cols - 1) * 0.5 * SPRING.spacing];
  node.offset = [state[0] - rest[0], state[1] - rest[1], 0];
  scene.update();
  bufA.destroy(); bufB.destroy(); params.destroy();
  return { node: nodeName, steps, offset: node.offset.slice() };
}
