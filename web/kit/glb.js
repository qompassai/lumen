// glb — GLB (binary glTF 2.0) parsing only: bytes in, plain data
// out. No GPU, no DOM, so Node can census a GLB with it (the
// runtime's loader test does exactly that). Embedded buffers and
// images only; anything else is refused by name (see
// RUNTIME-DESIGN.md §5 for the named-out list).

const COMP = {
  5120: { Array: Int8Array, size: 1 }, 5121: { Array: Uint8Array, size: 1 },
  5122: { Array: Int16Array, size: 2 }, 5123: { Array: Uint16Array, size: 2 },
  5125: { Array: Uint32Array, size: 4 }, 5126: { Array: Float32Array, size: 4 },
};
const TYPE_N = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT2: 4, MAT3: 9, MAT4: 16 };

export class GLBError extends Error {
  constructor(code, message) { super(message); this.name = 'GLBError'; this.code = code; }
}

/** Parse a GLB ArrayBuffer into { json, bin } (bin = Uint8Array of the BIN chunk). */
export function parseGLB(buffer) {
  const bytes = new Uint8Array(buffer);
  const view = new DataView(buffer);
  if (bytes.length < 12 || view.getUint32(0, true) !== 0x46546c67) {
    throw new GLBError('bad-magic', 'not a GLB file (magic mismatch)');
  }
  let offset = 12, json = null, bin = null;
  while (offset < bytes.length) {
    const len = view.getUint32(offset, true);
    const type = view.getUint32(offset + 4, true);
    const data = bytes.subarray(offset + 8, offset + 8 + len);
    if (type === 0x4e4f534a) json = JSON.parse(new TextDecoder().decode(data));
    else if (type === 0x004e4942) bin = data;
    offset += 8 + len;
  }
  if (!json) throw new GLBError('no-json', 'GLB has no JSON chunk');
  if (!bin) throw new GLBError('no-bin', 'GLB has no BIN chunk (embedded buffers only in v1)');
  if ((json.buffers || []).length !== 1 || json.buffers[0].uri) {
    throw new GLBError('external-buffer', 'v1 loads single-buffer GLBs with an embedded BIN chunk only');
  }
  return { json, bin };
}

/**
 * Read an accessor as a fresh typed array, deinterleaved.
 * Returns { array, itemSize, componentType, count, min, max }.
 * Normalised integer accessors are returned raw — callers that
 * need floats convert (the runtime converts joints/weights).
 */
export function accessorArray(glb, index) {
  const { json, bin } = glb;
  const acc = json.accessors[index];
  const bv = json.bufferViews[acc.bufferView];
  if (bv.buffer !== 0) throw new GLBError('external-buffer', `bufferView ${acc.bufferView} is not the embedded buffer`);
  const comp = COMP[acc.componentType];
  if (!comp) throw new GLBError('bad-accessor', `unknown componentType ${acc.componentType}`);
  const itemSize = TYPE_N[acc.type];
  const elemBytes = comp.size * itemSize;
  const stride = bv.byteStride || elemBytes;
  const start = (bv.byteOffset || 0) + (acc.byteOffset || 0);
  const array = new comp.Array(acc.count * itemSize);
  const absStart = bin.byteOffset + start;
  if (stride === elemBytes && absStart % comp.size === 0) {
    array.set(new comp.Array(bin.buffer, absStart, acc.count * itemSize));
  } else {
    const raw = new Uint8Array(bin.buffer, absStart, acc.count * stride);
    const dst = new Uint8Array(array.buffer);
    for (let i = 0; i < acc.count; i++) {
      dst.set(raw.subarray(i * stride, i * stride + elemBytes), i * elemBytes);
    }
  }
  return { array, itemSize, componentType: acc.componentType, count: acc.count, min: acc.min, max: acc.max };
}

/** Embedded image bytes for images[i] as { bytes, mimeType }. */
export function imageBytes(glb, index) {
  const { json, bin } = glb;
  const img = json.images[index];
  if (img.uri) throw new GLBError('external-image', `image ${index} is external (uri); v1 loads embedded images only`);
  const bv = json.bufferViews[img.bufferView];
  const start = bv.byteOffset || 0;
  return { bytes: bin.subarray(start, start + bv.byteLength), mimeType: img.mimeType || 'image/png' };
}

/** Structure census of a parsed GLB — the loader test's subject. */
export function census(glb) {
  const { json } = glb;
  const prims = [];
  for (const mesh of json.meshes || []) for (const p of mesh.primitives) prims.push(p);
  return {
    nodes: (json.nodes || []).length,
    meshes: (json.meshes || []).length,
    primitives: prims.length,
    skins: (json.skins || []).length,
    joints: json.skins && json.skins[0] ? json.skins[0].joints.length : 0,
    materials: (json.materials || []).length,
    images: (json.images || []).length,
    animations: (json.animations || []).length,
    skinnedPrimitives: prims.filter((p) => p.attributes.JOINTS_0 !== undefined).length,
  };
}
