#!/usr/bin/env python3
"""trellis2_runner.py — lumen's TRELLIS.2 stage driver.

Lumen's own driver for the generation stage of the genstudio
pipeline (the estate rebuild of the 3DGenStudio generation
workflow; census of record: hatch
`~/workspace/3dgenstudio-census-20261226/CENSUS.md`). It composes
the upstream microsoft/TRELLIS.2 library (estate-held source,
pinned below) at stage level — matte, conditioning, sparse
structure, shape cascade, shape decode — and writes the raw
decoded mesh as a position-only GLB through its own writer.
Texture is lumen-factory's own stage downstream; this runner is
shape-only by design, the same split the estate's other engine
uses.

Everything the runner loads is estate-held and pinned by path:
the TRELLIS.2-4B snapshot, the DINOv3 conditioning checkpoint
(estate intake pin), and the BiRefNet matte weights + source.
The upstream pipeline configuration names hub identifiers for
the conditioning and matte models; this runner never resolves a
hub identifier — it wires the estate copies into those slots
when it assembles the pipeline object, and says so in the run
record. Startup refuses (exit 2, naming the refusal) when a
pinned input is missing or the CUDA device is not the A6000
(the estate's generation card) without `--allow-any-device`.

Record: `lumen-trellis2/1` JSON at `--record` — input hash,
seeds, per-stage counts, output hash, device, and the pinned
paths actually used.
"""

import argparse
import hashlib
import json
import struct
import sys
from pathlib import Path

MODELS_ROOT = Path.home() / ".local" / "share" / "models" / "trellis2-native"
RECORD_VERSION = "lumen-trellis2/1"


def refuse(message: str) -> "SystemExit":
    print(f"trellis2_runner: REFUSED: {message}", file=sys.stderr)
    return SystemExit(2)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def write_glb(path: Path, vertices, faces) -> None:
    """Minimal binary glTF: one mesh, one primitive, POSITION +
    indices, no material (the texture stage adds UVs/material)."""
    import numpy as np

    verts = np.ascontiguousarray(vertices, dtype=np.float32)
    idx = np.ascontiguousarray(faces, dtype=np.uint32)
    pos_bytes = verts.tobytes()
    idx_bytes = idx.tobytes()
    bin_chunk = pos_bytes + idx_bytes
    gltf = {
        "asset": {"version": "2.0", "generator": "lumen-factory trellis2_runner"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [
            {
                "name": "trellis2-shape",
                "primitives": [
                    {
                        "attributes": {"POSITION": 0},
                        "indices": 1,
                        "mode": 4,
                    }
                ],
            }
        ],
        "buffers": [{"byteLength": len(bin_chunk)}],
        "bufferViews": [
            {
                "buffer": 0,
                "byteOffset": 0,
                "byteLength": len(pos_bytes),
                "target": 34962,
            },
            {
                "buffer": 0,
                "byteOffset": len(pos_bytes),
                "byteLength": len(idx_bytes),
                "target": 34963,
            },
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": int(verts.shape[0]),
                "type": "VEC3",
                "min": verts.min(axis=0).tolist(),
                "max": verts.max(axis=0).tolist(),
            },
            {
                "bufferView": 1,
                "componentType": 5125,
                "count": int(idx.size),
                "type": "SCALAR",
            },
        ],
    }
    json_bytes = json.dumps(gltf, separators=(",", ":")).encode()
    json_bytes += b" " * (-len(json_bytes) % 4)
    bin_chunk += b"\x00" * (-len(bin_chunk) % 4)
    total = 12 + 8 + len(json_bytes) + 8 + len(bin_chunk)
    with open(path, "wb") as handle:
        handle.write(struct.pack("<III", 0x46546C67, 2, total))
        handle.write(struct.pack("<II", len(json_bytes), 0x4E4F534A))
        handle.write(json_bytes)
        handle.write(struct.pack("<II", len(bin_chunk), 0x004E4942))
        handle.write(bin_chunk)


def build_matte(birefnet_src: Path, weights: Path, device: str):
    """The estate BiRefNet build, loaded from its source checkout
    and the pinned estate weights. Returns a callable taking a PIL
    RGB image and returning a PIL RGBA image."""
    import torch
    from PIL import Image
    from torchvision import transforms

    sys.path.insert(0, str(birefnet_src))
    from models.birefnet import BiRefNet
    from safetensors.torch import load_file

    model = BiRefNet(bb_pretrained=False)
    model.load_state_dict(load_file(str(weights)), strict=True)
    model.eval().to(device)
    transform = transforms.Compose(
        [
            transforms.Resize((1024, 1024)),
            transforms.ToTensor(),
            transforms.Normalize([0.485, 0.456, 0.406], [0.229, 0.224, 0.225]),
        ]
    )

    def matte(image: "Image.Image") -> "Image.Image":
        import numpy as np

        tensor = transform(image).unsqueeze(0).to(device)
        with torch.no_grad():
            pred = model(tensor)[-1].sigmoid().to(torch.float32)
        mask = torch.nn.functional.interpolate(
            pred, size=(image.height, image.width), mode="bilinear", align_corners=True
        )[0, 0]
        mask_np = (mask.cpu().numpy() * 255).astype(np.uint8)
        rgba = image.convert("RGBA")
        rgba.putalpha(Image.fromarray(mask_np))
        return rgba

    return matte


def main() -> int:
    parser = argparse.ArgumentParser(description="lumen TRELLIS.2 stage driver")
    parser.add_argument("--input", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--record", required=True)
    parser.add_argument(
        "--weights",
        default=str(MODELS_ROOT / "weights" / "trellis2-4b"),
        help="TRELLIS.2-4B snapshot directory (pipeline.json + ckpts)",
    )
    parser.add_argument(
        "--trellis2-src",
        default=str(MODELS_ROOT / "src" / "trellis2"),
        help="upstream TRELLIS.2 source checkout (contains the trellis2 package)",
    )
    parser.add_argument(
        "--birefnet-src",
        default=str(MODELS_ROOT / "src" / "BiRefNet"),
        help="BiRefNet source checkout",
    )
    parser.add_argument(
        "--birefnet-weights",
        default=str(MODELS_ROOT / "birefnet" / "birefnet.safetensors"),
        help="BiRefNet weights (estate pin)",
    )
    parser.add_argument(
        "--dinov3-dir",
        default=str(MODELS_ROOT / "dinov3"),
        help="DINOv3 conditioning checkpoint directory (estate intake pin)",
    )
    parser.add_argument("--seed-structure", type=int, default=56)
    parser.add_argument("--seed-shape", type=int, default=42)
    parser.add_argument("--allow-any-device", action="store_true")
    args = parser.parse_args()

    weights = Path(args.weights)
    trellis2_src = Path(args.trellis2_src)
    birefnet_src = Path(args.birefnet_src)
    birefnet_weights = Path(args.birefnet_weights)
    dinov3_dir = Path(args.dinov3_dir)
    input_path = Path(args.input)
    for label, path in (
        ("weights pipeline.json", weights / "pipeline.json"),
        ("trellis2 source", trellis2_src / "trellis2"),
        ("birefnet source", birefnet_src / "models" / "birefnet.py"),
        ("birefnet weights", birefnet_weights),
        ("dinov3 config", dinov3_dir / "config.json"),
        ("dinov3 intake pin", dinov3_dir / "intake-pin.json"),
        ("input image", input_path),
    ):
        if not path.exists():
            raise refuse(f"{label} missing: {path}")

    # Hub identifiers resolve from the local cache only; a cache
    # miss fails closed instead of downloading.
    import os

    os.environ.setdefault("HF_HUB_OFFLINE", "1")
    os.environ.setdefault("TRANSFORMERS_OFFLINE", "1")

    import torch

    if not torch.cuda.is_available():
        raise refuse("CUDA is not available")
    device_name = torch.cuda.get_device_name(0)
    if not args.allow_any_device and "A6000" not in device_name:
        raise refuse(
            f"CUDA device is {device_name!r}, not the A6000 "
            "(pass --allow-any-device to override)"
        )
    device = "cuda"

    # nvdiffrast is deliberately absent from the environment,
    # but o_voxel (imported by the shape decoder) imports
    # nvdiffrast.torch unguarded at module import time. Refuse a
    # real nvdiffrast, then put the runner's own fail-closed stub
    # on sys.path and verify the stub marker after import.
    import importlib.util

    if importlib.util.find_spec("nvdiffrast") is not None:
        raise refuse(
            "a real nvdiffrast is importable; the trellis2-native "
            "environment must not have it"
        )
    stub_dir = Path(__file__).resolve().parent / "stubs"
    sys.path.insert(0, str(stub_dir))
    import nvdiffrast

    if getattr(nvdiffrast, "__lumen_stub__", False) is not True:
        raise refuse("imported nvdiffrast is not the lumen stub")

    sys.path.insert(0, str(trellis2_src))
    from PIL import Image
    from trellis2 import models as trellis_models
    from trellis2.modules import image_feature_extractor
    from trellis2.pipelines import samplers
    from trellis2.pipelines.trellis2_image_to_3d import Trellis2ImageTo3DPipeline

    # Assemble the pipeline object the way the class's own
    # from_pretrained does, with two named substitutions: the
    # conditioning slot takes the estate DINOv3 directory instead
    # of the hub identifier in pipeline.json, and the matte slot
    # takes the estate BiRefNet build instead of the hub matte
    # model. No hub identifier is ever resolved.
    config = json.loads((weights / "pipeline.json").read_text())
    pargs = config["args"]
    loaded = {}
    for name, rel in pargs["models"].items():
        # Shape-only scope: the tex_slat models are never loaded.
        # The pipeline's texture stage is the factory's own
        # projection bake, and carrying the tex models resident
        # on the GPU is what pushed the shape decode over the
        # card's memory in the first proof runs.
        if name.startswith("tex_"):
            continue
        # Mirror the base loader: a snapshot-relative path first.
        # One decoder names a hub repo (org/name/subpath); the
        # estate weights root holds that repo's mirror under its
        # bare name, so try that second. The raw hub value is the
        # last resort and, under offline mode, resolves from the
        # local cache only — it never downloads.
        candidates = [str(weights / rel)]
        parts = rel.split("/")
        if len(parts) >= 3:
            # The estate mirror holds the repo under its bare
            # name, lowercased (trellis-image-large for
            # microsoft/TRELLIS-image-large); try both spellings.
            for bare in (parts[1], parts[1].lower()):
                candidates.append(
                    str(weights.parent / bare / "/".join(parts[2:]))
                )
        candidates.append(rel)
        last_error = None
        for candidate in candidates:
            try:
                loaded[name] = trellis_models.from_pretrained(candidate)
                break
            except Exception as error:  # noqa: BLE001 - fall through
                last_error = error
        else:
            raise refuse(
                f"model {name} failed to load from every local "
                f"candidate; last error: {last_error}"
            )
    pipe = Trellis2ImageTo3DPipeline(loaded)
    pipe._pretrained_args = pargs
    for slot in ("sparse_structure", "shape_slat", "tex_slat"):
        sampler_args = pargs[f"{slot}_sampler"]
        setattr(pipe, f"{slot}_sampler", getattr(samplers, sampler_args["name"])(**sampler_args["args"]))
        setattr(pipe, f"{slot}_sampler_params", sampler_args["params"])
    pipe.shape_slat_normalization = pargs["shape_slat_normalization"]
    pipe.tex_slat_normalization = pargs["tex_slat_normalization"]
    pipe.image_cond_model = image_feature_extractor.DinoV3FeatureExtractor(
        model_name=str(dinov3_dir)
    )
    # The upstream extractor iterates ``model.layer``; the
    # transformers 5.x layout keeps the layer stack one level
    # down, at ``model.model.layer``. Alias it when the native
    # attribute is absent; refuse when neither exists (an era
    # mismatch the runner cannot paper over).
    cond_vit = pipe.image_cond_model.model
    if not hasattr(cond_vit, "layer"):
        inner = getattr(cond_vit, "model", None)
        if inner is None or not hasattr(inner, "layer"):
            raise refuse(
                "DINOv3 model exposes no layer stack at model.layer "
                "or model.model.layer"
            )
        cond_vit.layer = inner.layer
    pipe.low_vram = pargs.get("low_vram", True)
    pipe.default_pipeline_type = pargs.get("default_pipeline_type", "1024_cascade")
    pipe._device = "cpu"

    # Every pipeline stage runs under no_grad: the upstream
    # pipeline methods carry @torch.no_grad() in the class's own
    # run(), and driving the stages directly without it makes
    # the decoder's subdivision forward retain its full
    # autograd graph — measured at 44 GiB and an OOM on the
    # A6000, against ~1 GiB retained with gradients off.
    with torch.no_grad():
        stages = []

        # Stage 1 — matte (estate BiRefNet) unless the input already
        # carries a usable alpha channel.
        image = Image.open(input_path)
        has_alpha = image.mode == "RGBA" and any(
            a < 255 for a in image.getchannel("A").getdata()
        )
        if has_alpha:
            stages.append({"name": "matte", "detail": "input alpha used directly"})
        else:
            matte = build_matte(birefnet_src, birefnet_weights, device)
            image = matte(image.convert("RGB"))
            stages.append(
                {"name": "matte", "detail": "estate BiRefNet build, pinned weights"}
            )

        # Stage 2 — centre/crop, the pipeline's own preprocessing
        # (its rembg slot is never called: the image carries alpha).
        pipe.rembg_model = None
        image = pipe.preprocess_image(image)
        stages.append({"name": "preprocess", "detail": "pipeline centre/crop"})

        pipe.to(torch.device(device))

        # Stage 3 — conditioning + sparse structure.
        torch.manual_seed(args.seed_structure)
        cond_512 = pipe.get_cond([image], 512)
        coords = pipe.sample_sparse_structure(cond_512, 32, 1)
        stages.append(
            {"name": "sparse_structure", "voxels": int(coords.shape[0]), "resolution": 32}
        )

        # Stage 4 — shape cascade (LR 512 -> HR 1024).
        torch.manual_seed(args.seed_shape)
        cond_1024 = pipe.get_cond([image], 1024)
        slat, resolution = pipe.sample_shape_slat_cascade(
            cond_512,
            cond_1024,
            pipe.models["shape_slat_flow_model_512"],
            pipe.models["shape_slat_flow_model_1024"],
            512,
            1024,
            coords,
        )
        stages.append({"name": "shape_cascade", "resolution": int(resolution)})

        # Stage 5 — shape decode.
        meshes, _subs = pipe.decode_shape_slat(slat, resolution)
        mesh = meshes[0]
        vertices = mesh.vertices.cpu().numpy()
        faces = mesh.faces.cpu().numpy()
        stages.append(
            {
                "name": "decode",
                "vertices": int(vertices.shape[0]),
                "faces": int(faces.shape[0]),
            }
        )

        output_path = Path(args.output)
        write_glb(output_path, vertices, faces)

    record = {
        "version": RECORD_VERSION,
        "input": {
            "path": str(input_path),
            "sha256": sha256_file(input_path),
        },
        "seeds": {"structure": args.seed_structure, "shape": args.seed_shape},
        "device": device_name,
        "pins": {
            "weights": str(weights),
            "pipeline_json_sha256": sha256_file(weights / "pipeline.json"),
            "trellis2_src": str(trellis2_src),
            "birefnet_weights_sha256": sha256_file(birefnet_weights),
            "dinov3_dir": str(dinov3_dir),
        },
        "stages": stages,
        "output": {
            "path": str(output_path),
            "sha256": sha256_file(output_path),
            "vertices": int(vertices.shape[0]),
            "faces": int(faces.shape[0]),
        },
    }
    Path(args.record).write_text(json.dumps(record, indent=1) + "\n")
    print(json.dumps(record))
    return 0


if __name__ == "__main__":
    sys.exit(main())
