#!/usr/bin/env python3
"""G-CURE harness (BUILD-PLAN tranche 3): the three executor-gap cure
tests from EXECUTOR.md section 6, run against the host bridge.

  (a) G1 — no Landlock, no run: the probe's doctor and run verbs are
      executed under a seccomp filter that returns EPERM for the three
      Landlock syscalls (444/445/446 on x86-64). Doctor must refuse;
      a run must come back INFRA with a sandbox-unavailable record —
      never a degraded, unconfined execution.
  (b) G3 — a hostile upload is parsed under a cap: a binary STL with
      1,000,001 degenerate triangles (over the face ceiling, under the
      size cap) must be refused OVER-CAP by prepare, and the record
      must carry the memory rlimit read back from the envelope's own
      probe process. Controls: a one-triangle STL prepares OK; a .txt
      upload is refused on its extension.
  (c) G4 — an over-cap output is capped before any parse: a programme
      whose fused output exceeds 1M faces must come back OVER-CAP with
      the GLB quarantined by move and no GLB handed downstream.

Usage: run_gcure.py <probe> <work-dir> --bridge-flags "<flags>"
"""

import ctypes
import json
import os
import struct
import subprocess
import sys
from pathlib import Path

# ---------------------------------------------------------------- (a)
# A seccomp launcher: PR_SET_NO_NEW_PRIVS, then a BPF filter that
# returns EPERM for the Landlock syscalls and allows everything else.

SECCOMP_RET_ERRNO = 0x00050000
SECCOMP_RET_ALLOW = 0x7FFF0000
EPERM = 1
LANDLOCK_SYSCALLS = (444, 445, 446)  # create_ruleset, add_rule, restrict_self (x86-64)


def _bpf_stmt(code, k):
    return struct.pack("HBBI", code, 0, 0, k)  # one sock_filter: code, jt, jf, k


def _bpf_jump(code, k, jt, jf):
    return struct.pack("HBBI", code, jt, jf, k)


def install_landlock_block():
    # BPF: ld nr (seccomp_data offset 0); for each landlock nr:
    # jeq nr -> ret ERRNO|EPERM; fallthrough -> ret ALLOW.
    prog = [_bpf_stmt(0x20, 0)]  # BPF_LD|BPF_W|BPF_ABS, offset 0 (nr)
    for nr in LANDLOCK_SYSCALLS:
        prog.append(_bpf_jump(0x15, nr, 0, 1))  # BPF_JMP|BPF_JEQ|BPF_K
        prog.append(_bpf_stmt(0x06, SECCOMP_RET_ERRNO | EPERM))  # BPF_RET|BPF_K
    prog.append(_bpf_stmt(0x06, SECCOMP_RET_ALLOW))
    blob = b"".join(prog)

    class SockFprog(ctypes.Structure):
        _fields_ = [("len", ctypes.c_ushort), ("filter", ctypes.c_void_p)]

    buf = ctypes.create_string_buffer(blob, len(blob))
    fprog = SockFprog(len(prog), ctypes.cast(buf, ctypes.c_void_p))
    libc = ctypes.CDLL(None, use_errno=True)
    PR_SET_NO_NEW_PRIVS = 38
    PR_SET_SECCOMP = 22
    SECCOMP_MODE_FILTER = 2
    if libc.prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0:
        raise OSError(ctypes.get_errno(), "prctl(NO_NEW_PRIVS) failed")
    if libc.prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, ctypes.byref(fprog), 0, 0) != 0:
        raise OSError(ctypes.get_errno(), "prctl(SECCOMP) failed")


def run_blocked(argv, timeout=300):
    return subprocess.run(argv, capture_output=True, text=True, timeout=timeout,
                          preexec_fn=install_landlock_block)


# ---------------------------------------------------------------- util


def probe_json(argv, timeout=900, blocked=False):
    if blocked:
        out = run_blocked(argv, timeout=timeout)
    else:
        out = subprocess.run(argv, capture_output=True, text=True, timeout=timeout)
    doc = None
    try:
        doc = json.loads(out.stdout)
    except (ValueError, TypeError):
        pass
    return out.returncode, doc, (out.stdout or "") + (out.stderr or "")


def main():
    probe = sys.argv[1]
    work = Path(sys.argv[2])
    work.mkdir(parents=True, exist_ok=True)
    flags = []
    if "--bridge-flags" in sys.argv:
        flags = sys.argv[sys.argv.index("--bridge-flags") + 1].split()
    problems = []

    # ---------------------------------------------------------- (a) G1
    rc, doc, raw = probe_json([probe, "doctor"] + flags, blocked=True)
    doctor_refused = rc != 0 or (doc and doc.get("class") == "INFRA") or "sandbox-unavailable" in raw
    if not doctor_refused:
        problems.append(("G1-doctor", f"doctor did not refuse under blocked Landlock: rc={rc} out={raw[:200]}"))
    tiny = work / "tiny_prog.py"
    tiny.write_text("def geometry():\n    return gf.box(.3, .3, .3)\n", encoding="utf-8")
    rc, doc, raw = probe_json([probe, "run", str(tiny), "--seed-key", "gcure"] + flags,
                              blocked=True)
    run_refused = (doc and doc.get("class") == "INFRA"
                   and "sandbox-unavailable" in json.dumps(doc))
    if not run_refused:
        problems.append(("G1-run", f"run not refused as sandbox-unavailable: rc={rc} out={raw[:300]}"))
    print(f"G1: doctor refused={doctor_refused}; run refused={run_refused}")

    # ---------------------------------------------------------- (b) G3
    def write_grid_stl(path, nx=1001, ny=500):
        # A real triangulated grid: degenerate triangles are dropped by
        # the importer, so the over-face mesh must have genuine faces.
        # (nx * ny quads -> 2 * nx * ny triangles = 1,001,000 faces.)
        n_tris = 2 * nx * ny
        with open(path, "wb") as f:
            f.write(b"\0" * 80)
            f.write(struct.pack("<I", n_tris))
            for j in range(ny):
                for i in range(nx):
                    x0, x1 = i * 0.01, (i + 1) * 0.01
                    y0, y1 = j * 0.01, (j + 1) * 0.01
                    for tri in (((x0, y0), (x1, y0), (x1, y1)),
                                ((x0, y0), (x1, y1), (x0, y1))):
                        f.write(struct.pack(
                            "<12fH", 0, 0, 1,
                            tri[0][0], tri[0][1], 0,
                            tri[1][0], tri[1][1], 0,
                            tri[2][0], tri[2][1], 0, 0))

    big = work / "over_faces.stl"
    write_grid_stl(big)
    rc, doc, raw = probe_json([probe, "prepare", str(big)] + flags)
    rec = (doc or {}).get("record", {})
    if not doc or doc.get("class") != "OVER-CAP":
        problems.append(("G3-faces", f"expected OVER-CAP, got {doc and doc.get('class')}: {raw[:200]}"))
    if rec.get("rlimit_data_bytes") != 4 * 1024 ** 3:
        problems.append(("G3-rlimit", f"rlimit read-back missing/wrong: {rec.get('rlimit_data_bytes')!r}"))
    print(f"G3: over-face class={doc and doc.get('class')}; rlimit_data_bytes={rec.get('rlimit_data_bytes')}")

    small = work / "one_tri.stl"
    with open(small, "wb") as f:
        f.write(b"\0" * 80)
        f.write(struct.pack("<I", 1))
        f.write(struct.pack("<12fH", 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0))
    rc, doc, raw = probe_json([probe, "prepare", str(small)] + flags)
    if not doc or doc.get("class") != "OK" or not doc.get("glb"):
        problems.append(("G3-control", f"one-triangle STL did not prepare OK: {raw[:200]}"))
    print(f"G3 control: class={doc and doc.get('class')}")

    txt = work / "notes.txt"
    txt.write_text("not a mesh", encoding="utf-8")
    rc, doc, raw = probe_json([probe, "prepare", str(txt)] + flags)
    if not doc or doc.get("class") != "REFUSAL":
        problems.append(("G3-extension", f".txt upload not REFUSAL: {raw[:200]}"))
    print(f"G3 extension: class={doc and doc.get('class')}")

    # ---------------------------------------------------------- (c) G4
    heavy = work / "over_cap.py"
    heavy.write_text("def geometry():\n    return gf.sphere(1, segments=1100, rings=550)\n",
                     encoding="utf-8")
    rc, doc, raw = probe_json([probe, "run", str(heavy), "--seed-key", "gcure-heavy"] + flags)
    rec = (doc or {}).get("record", {})
    if not doc or doc.get("class") != "OVER-CAP":
        problems.append(("G4-class", f"expected OVER-CAP, got {doc and doc.get('class')}: {raw[:200]}"))
    if doc and doc.get("glb") is not None:
        problems.append(("G4-downstream", "an over-cap GLB was handed downstream"))
    q = rec.get("quarantined_to")
    if not q or not Path(q).exists():
        problems.append(("G4-quarantine", f"quarantine-by-move not evidenced: {q!r}"))
    print(f"G4: class={doc and doc.get('class')}; quarantined_to={q}")

    print(f"problems: {len(problems)}")
    for p in problems:
        print("  PROBLEM", p)
    print("RUN PASS" if not problems else "RUN INVALID")
    return 0 if not problems else 1


if __name__ == "__main__":
    sys.exit(main())
