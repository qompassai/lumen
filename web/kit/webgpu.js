// estate-webgpu-kit — bootstrap, adapter census, and the small
// compute/readback helpers every estate WebGPU surface builds on.
// Zero dependencies. No GPU global is touched at module top level,
// so this file is importable anywhere (including Node, for checks).

/** Named bootstrap failure. `code` is one of:
 *  'no-webgpu' | 'no-adapter' | 'device-lost' | 'feature-missing' |
 *  'wgsl-error'. */
export class WebGPUError extends Error {
  constructor(code, message) {
    super(message);
    this.name = 'WebGPUError';
    this.code = code;
  }
}

/** Capture the adapter census as data. Carried with every proof run:
 *  a run that cannot name its adapter is not a proof run. */
export function adapterCensus(adapter) {
  const info = adapter.info || {};
  const limits = {};
  for (const key of [
    'maxComputeWorkgroupSizeX', 'maxComputeWorkgroupSizeY',
    'maxComputeWorkgroupInvocations', 'maxStorageBufferBindingSize',
    'maxBufferSize', 'maxComputeWorkgroupsPerDimension',
  ]) {
    if (adapter.limits && key in adapter.limits) limits[key] = adapter.limits[key];
  }
  return {
    vendor: info.vendor || '',
    architecture: info.architecture || '',
    device: info.device || '',
    description: info.description || '',
    features: Array.from(adapter.features || []).sort(),
    limits,
  };
}

/**
 * Acquire adapter + device in exactly one place.
 * @param {object} [opts]
 * @param {string[]} [opts.requiredFeatures] - refused by name when absent.
 * @param {GPUDeviceDescriptor} [opts.deviceDescriptor]
 * @returns {Promise<{adapter: GPUAdapter, device: GPUDevice, census: object}>}
 */
export async function initWebGPU(opts = {}) {
  if (typeof navigator === 'undefined' || !navigator.gpu) {
    throw new WebGPUError('no-webgpu', 'navigator.gpu is absent: this browser/context has no WebGPU API.');
  }
  const adapter = await navigator.gpu.requestAdapter();
  if (!adapter) {
    throw new WebGPUError('no-adapter', 'navigator.gpu.requestAdapter() returned null: no WebGPU adapter is available in this context.');
  }
  const required = opts.requiredFeatures || [];
  for (const f of required) {
    if (!adapter.features.has(f)) {
      throw new WebGPUError('feature-missing', `adapter lacks required feature "${f}".`);
    }
  }
  const device = await adapter.requestDevice({
    ...(opts.deviceDescriptor || {}),
    requiredFeatures: required,
  });
  device.lost.then((lost) => {
    // Surface, never swallow: surfaces register their own handler by
    // replacing this promise's consumer; the default is a console error.
    console.error(`[webgpu-kit] device lost: ${lost.reason} — ${lost.message}`);
  });
  return { adapter, device, census: adapterCensus(adapter) };
}

/** Create a storage buffer pre-filled with Float32 data. */
export function storageBuffer(device, float32Array, extraUsage = 0) {
  const buf = device.createBuffer({
    size: float32Array.byteLength,
    usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST | GPUBufferUsage.COPY_SRC | extraUsage,
  });
  device.queue.writeBuffer(buf, 0, float32Array);
  return buf;
}

/** Create a uniform buffer from a typed array (already padded by caller). */
export function uniformBuffer(device, typedArray) {
  const buf = device.createBuffer({
    size: typedArray.byteLength,
    usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
  });
  device.queue.writeBuffer(buf, 0, typedArray);
  return buf;
}

/**
 * Compile a compute pipeline. During development the caller may pass
 * `validate: true` to collect shader compilation messages.
 */
export async function computePipeline(device, code, entryPoint = 'main', validate = false) {
  const module = device.createShaderModule({ code });
  if (validate) {
    const info = await module.getCompilationInfo();
    const errors = info.messages.filter((m) => m.type === 'error');
    if (errors.length) {
      throw new WebGPUError('wgsl-error',
        'WGSL compilation failed: ' + errors.map((e) => `${e.lineNum}:${e.linePos} ${e.message}`).join('; '));
    }
  }
  return device.createComputePipeline({
    layout: 'auto',
    compute: { module, entryPoint },
  });
}

/** Read a buffer back as a fresh ArrayBuffer (staging buffer handled here). */
export async function readBuffer(device, buffer, size) {
  const staging = device.createBuffer({
    size,
    usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST,
  });
  const enc = device.createCommandEncoder();
  enc.copyBufferToBuffer(buffer, 0, staging, 0, size);
  device.queue.submit([enc.finish()]);
  await staging.mapAsync(GPUMapMode.READ);
  const copy = staging.getMappedRange().slice(0);
  staging.unmap();
  staging.destroy();
  return copy;
}
