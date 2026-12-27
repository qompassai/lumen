#!/usr/bin/env python3
"""layersplit/1 splitter — flat character image -> rig-ready layer set.

Implements the local route of the sumus C1 design (no hosted generation,
no spend):

1. Silhouette: the input's alpha channel when usable, else ISNet anime
   segmentation (`isnet-anime.onnx`, SkyTNT anime-segmentation) under
   onnxruntime. The ONNX artefact is an intake: it must pass model gate
   v1.7 (`/opt/model-gate/bin/model_gate.py`) BEFORE first load; the
   verdict + sha256 are recorded in the manifest, and a FAIL/SUSPICIOUS
   verdict quarantines the file by move and stops this route.
2. Face box: OpenCV `lbpcascade_animeface` cascade (nagadomi). On a miss
   the layout prior supplies the box and the manifest records
   `face_source: prior`.
3. Part assignment: deterministic colour + zone model (design SS3). Every
   threshold is a named constant below and is echoed into the manifest.
4. Occlusion completion: per layer L, the completion zone is
   (silhouette n zone(L)) owned visibly by parts above L; L's completed
   mask is visible(L) u zone. Fill is the boundary-median flat colour
   plus OpenCV Telea inpainting at the seam.
5. Output: the 13 taxonomy layers as full-canvas RGBA PNGs (alpha =
   completed mask), a visible-mask PNG per layer under `masks/`, the
   input copied as `input.png` (its alpha is the silhouette of record),
   and `layersplit.json`. The Rust crate `lumen-layersplit` validates
   the partition and runs the exposure audit on the result.

Usage:
    python3 split.py INPUT.png OUT_DIR
Environment:
    LAYERSPLIT_ASSETS   dir holding isnet-anime.onnx + lbpcascade_animeface.xml
                        (default ~/.local/share/layersplit)
    LAYERSPLIT_ISNET    explicit path to isnet-anime.onnx
    LAYERSPLIT_CASCADE  explicit path to lbpcascade_animeface.xml
"""

import hashlib
import json
import os
import shutil
import subprocess
import sys

import cv2
import numpy as np
from PIL import Image

# ---------------------------------------------------------------- constants
# Every threshold of the colour+zone model is named here and echoed into
# the manifest's `constants` block.

ALPHA_THRESHOLD = 128          # alpha >= this is silhouette
ISNET_INPUT_SIZE = 1024        # isnet-anime.onnx fixed input edge
ISNET_THRESHOLD = 0.5          # segmentation probability cut
MODEL_GATE = "/opt/model-gate/bin/model_gate.py"

FACE_PRIOR_HEAD_FRAC = 0.30    # prior: head zone = top 30% of silhouette bbox
FACE_PRIOR_WIDTH_FRAC = 0.55   # prior: box width, fraction of head-band width
FEATURE_SKIN_OVERLAP = 0.20    # feature blob: min skin share of its dilated ring
FEATURE_MAX_BOX_FRAC = 0.06    # feature blob: max area, fraction of face box
SECOND_TONE_MIN_FRAC = 0.15    # second colour cluster: min share to be adopted
SKIN_LAB_DIST = 26.0           # Lab distance from the skin sample = skin
HAIR_LAB_DIST = 30.0           # Lab distance from the hair sample = hair
FEATURE_DARK_LUMA = 90         # luma below this inside the face box = feature ink
FEATURE_MIN_AREA = 6           # px; smaller dark blobs are shading, not features
EYE_BAND = (0.28, 0.62)        # face-box-relative y band for eyes
BROW_BAND = (0.10, 0.30)        # face-box-relative y band for brows
MOUTH_BAND = (0.66, 0.95)      # face-box-relative y band for the mouth
TORSO_HALF_FRAC = 0.21         # torso column half-width, fraction of bbox width
HEM_WIDTH_FRAC = 0.55          # row narrower than this * torso max width = legs
COMPLETION_MARGIN = 32         # px; zone overlap band around the hem line
FACE_ZONE_EXPAND = 32          # px; face completion zone expansion
FEATURE_ZONE_EXPAND = 8        # px; feature completion zone expansion
INPAINT_RADIUS = 3             # cv2 Telea radius for the seam blend
ACCESSORY_MIN_AREA = 40        # px; smaller head-zone strays stay hair

TAXONOMY = [
    "hair_back", "legs", "arm_l", "arm_r", "clothes", "face", "eye_l",
    "eye_r", "brow_l", "brow_r", "mouth", "hair_front", "accessory",
]
Z = {name: i for i, name in enumerate(TAXONOMY)}

CASCADE_SOURCE = "https://github.com/nagadomi/lbpcascade_animeface"
ISNET_SOURCE = "https://github.com/SkyTNT/anime-segmentation (isnet-anime.onnx)"


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def assets_dir():
    return os.environ.get(
        "LAYERSPLIT_ASSETS",
        os.path.expanduser("~/.local/share/layersplit"),
    )


# ------------------------------------------------------------- model gating
def model_gate_verdict(path):
    """Run model gate v1.7 on `path`; return (verdict, report dict).

    The gate is the sole admission route for model artefacts: this is
    called before any load, and a non-PASS verdict quarantines the file
    by move and raises.
    """
    out = subprocess.run(
        [sys.executable, MODEL_GATE, "--json", path],
        capture_output=True, text=True, timeout=600,
    )
    try:
        start = out.stdout.index("{")
        report = json.loads(out.stdout[start:])
    except Exception:
        report = {"raw_stdout": out.stdout[-2000:], "raw_stderr": out.stderr[-2000:]}
    verdict = str(report.get("verdict", "UNKNOWN")).upper()
    if verdict not in ("PASS", "PASSED", "OK", "ALLOW"):
        qdir = os.path.join(assets_dir(), "quarantine")
        os.makedirs(qdir, exist_ok=True)
        dest = os.path.join(qdir, os.path.basename(path))
        shutil.move(path, dest)
        raise SystemExit(
            f"model gate verdict {verdict} for {path}; quarantined to {dest}; "
            "ISNet route stopped, artefact NOT loaded"
        )
    return verdict, report


_gate_cache = {}


def gated_artefact(path):
    """Return {path, sha256, gate_verdict} for an artefact, gating once."""
    if path not in _gate_cache:
        digest = sha256_file(path)
        verdict, _ = model_gate_verdict(path)
        _gate_cache[path] = {
            "path": path, "sha256": digest, "model_gate": verdict,
        }
    return _gate_cache[path]


# -------------------------------------------------------------- silhouette
def isnet_silhouette(rgb):
    """Segment `rgb` (HxWx3 uint8) with ISNet anime; return bool mask."""
    model = os.environ.get(
        "LAYERSPLIT_ISNET", os.path.join(assets_dir(), "isnet-anime.onnx"))
    if not os.path.exists(model):
        raise SystemExit(f"ISNet model not found at {model}; alpha route only")
    gated_artefact(model)  # gate BEFORE first load, always
    import onnxruntime as ort

    h, w = rgb.shape[:2]
    img = cv2.resize(rgb, (ISNET_INPUT_SIZE, ISNET_INPUT_SIZE),
                     interpolation=cv2.INTER_LINEAR).astype(np.float32) / 255.0
    img = (img - np.array([0.485, 0.456, 0.406], np.float32)) / \
        np.array([0.229, 0.224, 0.225], np.float32)
    tensor = np.transpose(img, (2, 0, 1))[None, :, :, :]
    sess = ort.InferenceSession(model, providers=["CPUExecutionProvider"])
    inp = sess.get_inputs()[0].name
    out = sess.run(None, {inp: tensor})[0]
    mask = np.asarray(out)[0, 0]
    mask = cv2.resize(mask, (w, h), interpolation=cv2.INTER_LINEAR)
    return mask >= ISNET_THRESHOLD


def get_silhouette(rgba):
    """Return (silhouette bool mask, source label)."""
    alpha = rgba[:, :, 3]
    frac = float((alpha >= ALPHA_THRESHOLD).mean())
    if alpha.min() < ALPHA_THRESHOLD and 0.01 < frac < 0.99:
        return alpha >= ALPHA_THRESHOLD, "input_alpha"
    return isnet_silhouette(rgba[:, :, :3].copy()), "isnet"


# ---------------------------------------------------------------- face box
def face_box(rgb, silhouette):
    """Return (x, y, w, h, source). Cascade first, layout prior on a miss."""
    cascade_path = os.environ.get(
        "LAYERSPLIT_CASCADE",
        os.path.join(assets_dir(), "lbpcascade_animeface.xml"))
    if os.path.exists(cascade_path):
        clf = cv2.CascadeClassifier(cascade_path)
        if not clf.empty():
            gray = cv2.cvtColor(rgb, cv2.COLOR_RGB2GRAY)
            faces = clf.detectMultiScale(
                gray, scaleFactor=1.1, minNeighbors=5, minSize=(24, 24))
            if len(faces):
                x, y, w, h = max(faces, key=lambda f: f[2] * f[3])
                return int(x), int(y), int(w), int(h), "cascade"
    ys, xs = np.where(silhouette)
    top, bot = ys.min(), ys.max()
    head_bot = top + int((bot - top + 1) * FACE_PRIOR_HEAD_FRAC)
    band = silhouette[top:head_bot + 1]
    cols = np.where(band.any(axis=0))[0]
    band_w = int(cols.max() - cols.min() + 1)
    band_cx = float(xs[(ys >= top) & (ys <= head_bot)].mean())
    fw = max(int(band_w * FACE_PRIOR_WIDTH_FRAC), 16)
    fx = int(round(band_cx - fw / 2.0))
    return fx, int(top), fw, int(head_bot - top + 1), "prior"


# ---------------------------------------------------------------- helpers
def lab_distances(lab_img, sample_lab):
    d = lab_img.astype(np.float32) - np.array(sample_lab, np.float32)
    return np.sqrt((d * d).sum(axis=2))


def median_colour(rgb, mask):
    px = rgb[mask]
    if len(px) == 0:
        return np.array([0, 0, 0], np.uint8)
    return np.median(px, axis=0).astype(np.uint8)


def components(mask):
    n, labels, stats, cents = cv2.connectedComponentsWithStats(
        mask.astype(np.uint8), connectivity=8)
    out = []
    for i in range(1, n):
        out.append({
            "label": i, "area": int(stats[i, cv2.CC_STAT_AREA]),
            "bbox": (int(stats[i, cv2.CC_STAT_LEFT]), int(stats[i, cv2.CC_STAT_TOP]),
                     int(stats[i, cv2.CC_STAT_WIDTH]), int(stats[i, cv2.CC_STAT_HEIGHT])),
            "centroid": (float(cents[i][0]), float(cents[i][1])),
            "mask": labels == i,
        })
    return out


def dilate(mask, k):
    return cv2.dilate(mask.astype(np.uint8),
                      np.ones((k, k), np.uint8)).astype(bool)


def erode(mask, k):
    return cv2.erode(mask.astype(np.uint8),
                     np.ones((k, k), np.uint8)).astype(bool)


# ---------------------------------------------------------- part assignment
def assign_parts(rgb, silhouette, fbox):
    """Colour+zone assignment. Returns dict name -> visible bool mask.

    The masks are a partition of the silhouette by construction: every
    step claims only unclaimed pixels, and a final sweep gives any
    unclaimed silhouette pixel to the zone default (hair_back above the
    hem, legs below it).
    """
    h_img, w_img = silhouette.shape
    fx, fy, fw, fh = fbox
    lab = cv2.cvtColor(rgb, cv2.COLOR_RGB2Lab)

    ys, xs = np.where(silhouette)
    bx0, bx1, by0, by1 = xs.min(), xs.max(), ys.min(), ys.max()
    bw = bx1 - bx0 + 1
    cx = (bx0 + bx1) / 2.0

    # Shoulder line = bottom of the head zone; hem line = first row below
    # the torso whose silhouette width stays under HEM_WIDTH_FRAC of the
    # torso's maximum width.
    shoulder = by0 + int((by1 - by0 + 1) * FACE_PRIOR_HEAD_FRAC)
    row_w = silhouette.sum(axis=1)
    torso_max = row_w[shoulder:].max() if by1 > shoulder else row_w.max()
    hem = by1
    run = 0
    for y in range(shoulder, by1 + 1):
        if row_w[y] < HEM_WIDTH_FRAC * torso_max:
            run += 1
            if run >= 8:
                hem = y - 7
                break
        else:
            run = 0

    # --- skin sample: median of the face box's central quarter (interior
    # eroded away from feature blobs at the box edges).
    cx0, cx1 = fx + fw // 4, fx + 3 * fw // 4
    cy0, cy1 = fy + fh // 4, fy + 3 * fh // 4
    centre = np.zeros_like(silhouette)
    centre[cy0:cy1, cx0:cx1] = True
    centre &= silhouette
    skin_rgb = median_colour(rgb, centre)
    skin_lab = cv2.cvtColor(
        skin_rgb.reshape(1, 1, 3), cv2.COLOR_RGB2Lab)[0, 0]
    skin = silhouette & (lab_distances(lab, skin_lab) <= SKIN_LAB_DIST)
    skin = two_tone(rgb, lab, silhouette, skin, centre, SKIN_LAB_DIST)
    # Flood-fill coherence: keep skin components touching the face box.
    skin = keep_components_touching(skin, box_mask(fbox, silhouette.shape))

    # --- hair sample: dominant non-skin colour cluster of the head zone.
    head_zone = np.zeros_like(silhouette)
    head_zone[by0:shoulder + 1, :] = True
    hair_seed = head_zone & silhouette & ~skin
    rim = hair_seed & erode_box(fbox, silhouette.shape)
    hair_rgb = median_colour(rgb, rim if rim.any() else hair_seed)
    if not hair_seed.any():
        hair_rgb = np.array([0, 0, 0], np.uint8)
    hair_lab = cv2.cvtColor(
        hair_rgb.reshape(1, 1, 3), cv2.COLOR_RGB2Lab)[0, 0]
    hair = silhouette & (lab_distances(lab, hair_lab) <= HAIR_LAB_DIST)
    hair = two_tone(rgb, lab, silhouette, hair, hair_seed, HAIR_LAB_DIST)

    owner = np.full(silhouette.shape, "", dtype=object)
    claimed = np.zeros_like(silhouette)

    def claim(name, mask):
        nonlocal claimed
        m = mask & silhouette & ~claimed
        owner[m] = name
        claimed |= m
        return m

    parts = {name: np.zeros_like(silhouette) for name in TAXONOMY}

    # --- features: dark components inside the face box, by band.
    luma = cv2.cvtColor(rgb, cv2.COLOR_RGB2Luminance) \
        if hasattr(cv2, "COLOR_RGB2Luminance") else \
        (0.299 * rgb[:, :, 0] + 0.587 * rgb[:, :, 1] + 0.114 * rgb[:, :, 2])
    in_box = box_mask(fbox, silhouette.shape) & silhouette
    dark = in_box & (luma < FEATURE_DARK_LUMA)
    dark &= ~skin
    max_feat = FEATURE_MAX_BOX_FRAC * fw * fh
    feats = []
    for c in components(dark):
        if not (FEATURE_MIN_AREA <= c["area"] <= max_feat):
            continue
        # A feature sits in skin: its dilated ring must overlap skin.
        ring = dilate(c["mask"], 11) & ~c["mask"]
        if ring.any() and (ring & skin).sum() < FEATURE_SKIN_OVERLAP * c["area"]:
            continue
        feats.append(c)

    def in_band(c, band):
        rel = (c["centroid"][1] - fy) / max(fh, 1)
        return band[0] <= rel <= band[1]

    eyes = sorted([c for c in feats if in_band(c, EYE_BAND)],
                  key=lambda c: -c["area"])[:2]
    eyes.sort(key=lambda c: c["centroid"][0])
    if len(eyes) == 2:
        parts["eye_l"] = claim("eye_l", eyes[0]["mask"])
        parts["eye_r"] = claim("eye_r", eyes[1]["mask"])
    elif len(eyes) == 1:
        side = "eye_l" if eyes[0]["centroid"][0] < fx + fw / 2 else "eye_r"
        parts[side] = claim(side, eyes[0]["mask"])
    brows = sorted([c for c in feats if in_band(c, BROW_BAND)],
                   key=lambda c: -c["area"])[:2]
    brows.sort(key=lambda c: c["centroid"][0])
    if len(brows) == 2:
        parts["brow_l"] = claim("brow_l", brows[0]["mask"])
        parts["brow_r"] = claim("brow_r", brows[1]["mask"])
    elif len(brows) == 1:
        side = "brow_l" if brows[0]["centroid"][0] < fx + fw / 2 else "brow_r"
        parts[side] = claim(side, brows[0]["mask"])
    mouths = [c for c in feats if in_band(c, MOUTH_BAND)]
    if mouths:
        m = max(mouths, key=lambda c: c["area"])
        parts["mouth"] = claim("mouth", m["mask"])

    # --- accessory: head-zone components that are neither hair, skin nor
    # feature ink (headphones, hats, ornaments).
    head_rest = head_zone & silhouette & ~skin & ~hair & ~claimed
    for c in components(head_rest):
        if c["area"] >= ACCESSORY_MIN_AREA:
            parts["accessory"] |= claim("accessory", c["mask"])

    # --- face: skin inside the head zone (features already removed), plus
    # the neck stub: skin in the torso column down to the shoulder line.
    neck = np.zeros_like(silhouette)
    tx0, tx1 = int(cx - TORSO_HALF_FRAC * bw), int(cx + TORSO_HALF_FRAC * bw)
    neck[max(fy, 0):shoulder + 1, tx0:tx1 + 1] = True
    parts["face"] = claim("face", skin & (head_zone | neck))

    # --- hair: over the face box = front; the rest of the hair colour =
    # back, except the torso column (a hair-coloured dress is clothes) and
    # the leg column below the hem (hair-coloured legs are legs).
    parts["hair_front"] = claim("hair_front", hair & box_mask(fbox, silhouette.shape))
    torso_col = np.zeros_like(silhouette)
    torso_col[shoulder:hem + 1, tx0:tx1 + 1] = True
    leg_col = np.zeros_like(silhouette)
    lx0, lx1 = int(cx - 0.30 * bw), int(cx + 0.30 * bw)
    leg_col[hem + 1:, lx0:lx1 + 1] = True
    parts["hair_back"] = claim("hair_back", hair & ~torso_col & ~leg_col)

    # --- arms: side bands of the torso rows; skin or sleeve, kept whole,
    # but hair-coloured strands in the side bands stay hair_back.
    side = np.zeros_like(silhouette)
    side[shoulder:hem + 1, :] = True
    left_band = side.copy()
    left_band[:, tx0:] = False
    right_band = side.copy()
    right_band[:, :tx1 + 1] = False
    side_hair = hair  # unclaimed hair colour in the bands is hair, not arm
    parts["arm_l"] = claim("arm_l", left_band & ~side_hair)
    parts["arm_r"] = claim("arm_r", right_band & ~side_hair)
    # Long hair below the hem in the outer bands is hair_back too.
    below = np.zeros_like(silhouette)
    below[hem + 1:, :] = True
    outer = np.zeros_like(silhouette)
    outer[:, :tx0] = True
    outer[:, tx1 + 1:] = True
    parts["hair_back"] |= claim("hair_back", hair & below & outer)

    # --- clothes: the torso column between shoulder and hem, plus any
    # unclaimed torso-row mass; legs: everything below the hem.
    torso = np.zeros_like(silhouette)
    torso[shoulder:hem + 1, :] = True
    parts["clothes"] = claim("clothes", torso)
    parts["legs"] = claim("legs", below)

    # --- final sweep: unclaimed silhouette pixels take the zone default.
    rest = silhouette & ~claimed
    if rest.any():
        upper = rest.copy()
        upper[hem + 1:, :] = False
        lower = rest.copy()
        lower[:hem + 1, :] = False
        parts["hair_back"] |= claim("hair_back", upper)
        parts["legs"] |= claim("legs", lower)

    lines = {"shoulder": int(shoulder), "hem": int(hem),
             "torso_col": [int(tx0), int(tx1)], "bbox": [int(bx0), int(by0),
             int(bw), int(by1 - by0 + 1)],
             "skin_rgb": [int(v) for v in skin_rgb],
             "hair_rgb": [int(v) for v in hair_rgb]}
    return parts, lines


def box_mask(fbox, shape):
    fx, fy, fw, fh = fbox
    m = np.zeros(shape, bool)
    m[max(fy, 0):fy + fh, max(fx, 0):fx + fw] = True
    return m


def erode_box(fbox, shape):
    """The face box shrunk by a quarter on each side (hair seed region:
    the box's rim, where hair over the forehead lives)."""
    fx, fy, fw, fh = fbox
    rim = box_mask(fbox, shape) & ~box_mask(
        (fx + fw // 4, fy, fw // 2, fh), shape)
    return rim


def two_tone(rgb, lab, silhouette, mask, seed_region, dist):
    """Adopt a second colour cluster (lit/shadow tone of the same part):
    the median colour of the seed region's pixels outside `mask`, when
    they are at least SECOND_TONE_MIN_FRAC of the seed region."""
    rest = seed_region & silhouette & ~mask
    if rest.sum() < SECOND_TONE_MIN_FRAC * max(seed_region.sum(), 1):
        return mask
    rgb2 = median_colour(rgb, rest)
    lab2 = cv2.cvtColor(rgb2.reshape(1, 1, 3), cv2.COLOR_RGB2Lab)[0, 0]
    return mask | (silhouette & (lab_distances(lab, lab2) <= dist))


def keep_components_touching(mask, region):
    keep = np.zeros_like(mask)
    for c in components(mask):
        if (c["mask"] & region).any():
            keep |= c["mask"]
    if keep.any():
        return keep
    return mask


# --------------------------------------------------------------- completion
def zone_regions(shape, lines, fbox):
    """Per-layer completion-zone regions (before the ownership filter)."""
    h_img, w_img = shape
    hem = lines["hem"]
    shoulder = lines["shoulder"]
    fx, fy, fw, fh = fbox
    regions = {}
    r = np.zeros(shape, bool)
    r[:hem + COMPLETION_MARGIN + 1, :] = True
    regions["hair_back"] = r
    r = np.zeros(shape, bool)
    r[max(hem - COMPLETION_MARGIN, 0):, :] = True
    regions["legs"] = r
    r = np.zeros(shape, bool)
    r[max(shoulder - COMPLETION_MARGIN, 0):hem + COMPLETION_MARGIN + 1, :] = True
    regions["clothes"] = r
    regions["face"] = dilate(box_mask(fbox, shape), 2 * FACE_ZONE_EXPAND + 1)
    regions["hair_front"] = dilate(box_mask(fbox, shape), 2 * FACE_ZONE_EXPAND + 1)
    r = np.zeros(shape, bool)
    r[:shoulder + COMPLETION_MARGIN + 1, :] = True
    regions["accessory"] = r
    for name in TAXONOMY:
        regions.setdefault(name, np.zeros(shape, bool))
    return regions


def complete_layers(rgb, silhouette, parts, lines, fbox):
    """Occlusion completion per the design formula; returns
    name -> (completed RGBA image, completed mask)."""
    regions = zone_regions(silhouette.shape, lines, fbox)
    # Feature layers complete inside the face box expansion of their own
    # footprint; arms inside their expanded footprint.
    for name in ["eye_l", "eye_r", "brow_l", "brow_r", "mouth",
                 "arm_l", "arm_r"]:
        if parts[name].any():
            regions[name] = dilate(parts[name],
                                   2 * FEATURE_ZONE_EXPAND + 1) \
                if name.startswith(("eye", "brow")) or name == "mouth" \
                else dilate(parts[name], 2 * COMPLETION_MARGIN + 1)

    owner_z = np.full(silhouette.shape, -1, np.int32)
    for name in TAXONOMY:
        owner_z[parts[name]] = Z[name]

    completed_rgb = {}
    for name in TAXONOMY:
        z = Z[name]
        above = owner_z > z
        zone = silhouette & regions[name] & above
        cmask = parts[name] | zone
        img = np.zeros((*silhouette.shape, 4), np.uint8)
        fill = median_colour(rgb, parts[name]) if parts[name].any() \
            else np.array([0, 0, 0], np.uint8)
        img[:, :, :3] = fill
        img[parts[name]] = np.concatenate(
            [rgb[parts[name]], np.full((int(parts[name].sum()), 1), 255,
                                       np.uint8)], axis=1)
        only = cmask & ~parts[name]
        if only.any():
            bgr = cv2.cvtColor(img[:, :, :3], cv2.COLOR_RGB2BGR)
            painted = cv2.inpaint(
                bgr, only.astype(np.uint8) * 255, INPAINT_RADIUS,
                cv2.INPAINT_TELEA)
            img[:, :, :3] = cv2.cvtColor(painted, cv2.COLOR_BGR2RGB)
            # Inpaint must not bleed into the visible art: restore it.
            rgb_part = img[:, :, :3]
            rgb_part[parts[name]] = rgb[parts[name]]
            img[:, :, :3] = rgb_part
        img[:, :, 3] = np.where(cmask, 255, 0).astype(np.uint8)
        completed_rgb[name] = (img, cmask)
    return completed_rgb


# -------------------------------------------------------------------- main
def bbox_of(mask):
    ys, xs = np.where(mask)
    if len(xs) == 0:
        return None
    return [int(xs.min()), int(ys.min()),
            int(xs.max() - xs.min() + 1), int(ys.max() - ys.min() + 1)]


def main(argv):
    if len(argv) != 3:
        print(__doc__)
        return 2
    src, out_dir = argv[1], argv[2]
    os.makedirs(os.path.join(out_dir, "masks"), exist_ok=True)

    im = Image.open(src).convert("RGBA")
    rgba = np.array(im)
    rgb = rgba[:, :, :3].copy()
    h_img, w_img = rgba.shape[:2]

    silhouette, sil_source = get_silhouette(rgba)
    fx, fy, fw, fh, face_source = (*face_box(rgb, silhouette),)
    fbox = (fx, fy, fw, fh)

    parts, lines = assign_parts(rgb, silhouette, fbox)
    completed = complete_layers(rgb, silhouette, parts, lines, fbox)

    # The stored input's alpha is the silhouette of record: for the ISNet
    # route, bake the segmented mask into the alpha channel.
    stored = rgba.copy()
    stored[:, :, 3] = np.where(silhouette, 255, 0).astype(np.uint8)
    Image.fromarray(stored, "RGBA").save(os.path.join(out_dir, "input.png"))

    artefacts = {"silhouette_source": sil_source}
    if sil_source == "isnet":
        model = os.environ.get(
            "LAYERSPLIT_ISNET", os.path.join(assets_dir(), "isnet-anime.onnx"))
        artefacts["isnet"] = {**gated_artefact(model), "source": ISNET_SOURCE}
    cascade_path = os.environ.get(
        "LAYERSPLIT_CASCADE",
        os.path.join(assets_dir(), "lbpcascade_animeface.xml"))
    if os.path.exists(cascade_path):
        artefacts["lbpcascade_animeface"] = {
            "path": cascade_path, "sha256": sha256_file(cascade_path),
            "source": CASCADE_SOURCE,
        }

    layers = []
    for name in TAXONOMY:
        img, cmask = completed[name]
        path = os.path.join(out_dir, f"{name}.png")
        Image.fromarray(img, "RGBA").save(path)
        mask_path = os.path.join(out_dir, "masks", f"{name}.png")
        Image.fromarray(
            np.where(parts[name], 255, 0).astype(np.uint8), "L").save(mask_path)
        layers.append({
            "name": name, "z": Z[name], "file": f"{name}.png",
            "sha256": sha256_file(path),
            "mask_file": f"masks/{name}.png",
            "mask_sha256": sha256_file(mask_path),
            "visible_px": int(parts[name].sum()),
            "completed_px": int(cmask.sum()),
            "bbox": bbox_of(cmask),
        })

    constants = {
        "ALPHA_THRESHOLD": ALPHA_THRESHOLD,
        "ISNET_INPUT_SIZE": ISNET_INPUT_SIZE,
        "ISNET_THRESHOLD": ISNET_THRESHOLD,
        "FACE_PRIOR_HEAD_FRAC": FACE_PRIOR_HEAD_FRAC,
        "FACE_PRIOR_WIDTH_FRAC": FACE_PRIOR_WIDTH_FRAC,
        "FEATURE_SKIN_OVERLAP": FEATURE_SKIN_OVERLAP,
        "FEATURE_MAX_BOX_FRAC": FEATURE_MAX_BOX_FRAC,
        "SECOND_TONE_MIN_FRAC": SECOND_TONE_MIN_FRAC,
        "SKIN_LAB_DIST": SKIN_LAB_DIST,
        "HAIR_LAB_DIST": HAIR_LAB_DIST,
        "FEATURE_DARK_LUMA": FEATURE_DARK_LUMA,
        "FEATURE_MIN_AREA": FEATURE_MIN_AREA,
        "EYE_BAND": list(EYE_BAND), "BROW_BAND": list(BROW_BAND),
        "MOUTH_BAND": list(MOUTH_BAND),
        "TORSO_HALF_FRAC": TORSO_HALF_FRAC,
        "HEM_WIDTH_FRAC": HEM_WIDTH_FRAC,
        "COMPLETION_MARGIN": COMPLETION_MARGIN,
        "FACE_ZONE_EXPAND": FACE_ZONE_EXPAND,
        "FEATURE_ZONE_EXPAND": FEATURE_ZONE_EXPAND,
        "INPAINT_RADIUS": INPAINT_RADIUS,
        "ACCESSORY_MIN_AREA": ACCESSORY_MIN_AREA,
    }
    manifest = {
        "format": "layersplit/1",
        "input": {
            "file": "input.png", "sha256": sha256_file(
                os.path.join(out_dir, "input.png")),
            "width": w_img, "height": h_img,
            "source_file": os.path.basename(src),
            "source_sha256": sha256_file(src),
        },
        "canvas": {"width": w_img, "height": h_img},
        "silhouette_source": sil_source,
        "silhouette_px": int(silhouette.sum()),
        "face_source": face_source,
        "face_box": [fx, fy, fw, fh],
        "constants": constants,
        "layout": lines,
        "artefacts": artefacts,
        "layers": layers,
    }
    with open(os.path.join(out_dir, "layersplit.json"), "w") as f:
        json.dump(manifest, f, indent=2)
        f.write("\n")
    print(f"split {src} -> {out_dir}: silhouette_px={int(silhouette.sum())} "
          f"face_source={face_source} silhouette_source={sil_source}")
    for layer in layers:
        print(f"  {layer['name']:10} visible={layer['visible_px']:7} "
              f"completed={layer['completed_px']:7}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
