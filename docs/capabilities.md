# Capability doc — lumen

- **Server:** lumen 0.4.0 (`ai.qompass/lumen`)
- **Implementation:** rmcp
- **Protocol era:** 2026-07-28
- **Transport:** stdio
- **Surface of record:**
  - The installed server at `/opt/lumen/bin/lumen` (gunsmith specs generated from source commit `27da6c0`)
  - This repo's source at `96e388d` (origin/main tip, which contains `27da6c0`)
- **Evidence rule:** every claim below traces to a live probe of the installed server (2026-12-11) or to source in this tree — file and line named where it matters.
  - The probe was list/discover only: no engine session was opened and no tool was called, because the session tools are stateful.
  - Where a claim rests on source alone (e.g. the absence of `structuredContent`), the doc says so.
- **Scope:** this doc is descriptive and prescriptive only; it changes no code.

---

## Format spec — the fixed section set for every fleet capability doc

- Every fleet MCP server carries one capability doc in its repo's docs, following this exact section set, in this order:
  - **0. Header**
    - Server name, version, registry name, implementation, protocol era, transport
    - The surface of record (installed binary / card / specs) and the date of the probe the doc rests on
    - Example:
    ```markdown
    # Capability doc — lumen

    - **Server:** lumen 0.4.0 (`ai.qompass/lumen`)
    - **Implementation:** rmcp
    - **Protocol era:** 2026-07-28
    - **Transport:** stdio
    - **Surface of record:** the installed server at `/opt/lumen/bin/lumen` (probe date 2026-12-11)
    ```
  - **1. Instructions**
    - The server's `instructions` string, drafted to the surveyed pattern (see the fleet instructions survey)
    - First line ≤ 250 chars carrying the key rule (some clients show only the first 250 chars of a deferred server's first line)
    - Call rules paired with skip rules
    - Failure behaviour stated
    - Total ≤ 2,048 chars (the known client truncation ceiling)
    - The doc prints the string verbatim and its two counts
    - Example (excerpt — the string as entered, first and last lines shown):
    ```json
    "instructions": "Open an engine session before any other engine_* call: engine_session_open returns the session_id every engine tool needs, sessions are bounded at 8 live, and engine_session_close frees the slot — never leave sessions open to accumulate.\n…\nDeterminism is the contract: engine_seek equals engine_step bit for bit, one canonical pose serialization carries one hash across engine_pose, engine_capture, engine_step and engine_seek, and engine_session_freeze/replay is the audit artefact."
    ```
  - **2. Capability declarations**
    - Field by field, alphabetical (completions, experimental, extensions, logging, prompts, resources, tools)
    - Current declaration (from a live discover/probe or the code)
    - Recommended declaration
    - The behaviour that backs it — or why it stays undeclared
    - No recommended declaration without the behaviour that backs it
    - Example (one field, entered as lumen enters it):
    ```json
    "resources": {}
    ```
    - Example (the field's doc entry):
    ```markdown
    - **Current:** declared `{}`
    - **Recommended:** keep `{}`
    - **Why:** `list_resources` returns exactly one resource (the engine-session App view) and `read_resource` renders it from live state; no `subscribe` (no update notifications exist) and no `listChanged` (the list is static per build).
    ```
  - **3. Per-tool annotations**
    - A table over *every* tool from a live `tools/list`
    - The four hints (readOnly, destructive, idempotent, openWorld)
    - Current value (or "unset → spec default") and recommended value
    - Each justified by what the tool does in code
    - The meaning of each hint, with its spec citation
    - Example (one tool's row, and the profile it comes from):
    ```markdown
    | engine_session_status | T | F | T | F | Rig summary, current frame, loaded clips with freeze hashes; reads the registry, changes nothing. |
    ```
    ```json
    "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
    ```
  - **4. Completions candidates**
    - Which prompt arguments / resource-template variables should complete, and from which server-held set
    - If no surface exists where completions apply, the doc says so plainly, with the evidence
    - Example (the exchange a candidate would serve):
    ```json
    → { "method": "completion/complete",
        "params": {
          "ref": { "type": "ref/prompt", "name": "pose" },
          "argument": { "name": "rig", "value": "lum" } } }

    ← { "result": { "completion": {
          "values": ["lumen-rig/1/example.json"],
          "total": 1, "hasMore": false } } }
    ```
    - Example (the no-surface verdict, as lumen's doc states it):
    ```markdown
    - **Verdict: none.** Live probes return `prompts: []`, `resources/templates/list` goes unanswered, and the single resource is a fixed URI with no template variables — there is no argument surface a `completion/complete` handler could serve.
    ```
  - **5. Structured-output candidates**
    - Which tools should declare `outputSchema` and return `structuredContent` (schema shape sketched for the top candidates)
    - Which stay text, and why
    - Example (one candidate's declaration):
    ```json
    "outputSchema": { "type": "object", "properties": { "session_id": { "type": "integer" }, "frame": { "type": "integer" } }, "required": ["session_id", "frame"] }
    ```
  - **6. Gaps summary**
    - The delta between current and recommended, ordered by value
    - The implementation backlog this doc creates
    - Example (one gap entry):
    ```markdown
    - **1. `instructions` never mentions the engine sessions or the canon gate.**
      - The two stateful, rule-bound surfaces are exactly the ones a caller can misuse blind.
      - Fix: replace the §1 string in `get_info`. One string, no surface change.
    ```

---

## 1. Instructions

- **Current state: present, but one 663-char line that omits the two rule-bound surfaces.**
  - A live `server/discover` against the installed server returns an `instructions` string of 663 chars on a single line — so its "first line" is 663 chars, over the 250-char window some clients show.
  - In source, `get_info` (`src/main.rs`, `impl ServerHandler for Lumen`) sets the string with `.with_instructions(...)`.
  - What it covers: the conversion framing, sprite/atlas, style, VRM, Bevy discovery, the character factory, the generation lane, and the HF backup rule.
  - What it never mentions:
    - The engine session lifecycle — `engine_session_open` / `close`, the 8-live-session bound, the `session_id` every engine tool needs.
    - The canon surface by name — handles, lane law, gate-before-convert/deliver, PASS releasing to the eye sheet only.
    - Any skip rule, and any failure behaviour beyond the HF upload's own description.
- **Counts (recommended string):** 1,565 chars total; first line 237 chars.
- **Cite:** [MCP schema — `instructions` on the discover/initialize result](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter:**

```json
"instructions": "Open an engine session before any other engine_* call: engine_session_open returns the session_id every engine tool needs, sessions are bounded at 8 live, and engine_session_close frees the slot — never leave sessions open to accumulate.\nLumen is the SFW cross-media conversion engine: canon records (canon_resolve, canon_gate, canon_convert, canon_generate), the deterministic engine evaluator, sprite/atlas and VRM inspection, style grades, and pinned-template image generation.\nFor canon work, resolve first (canon_resolve), gate before you convert or deliver (canon_gate, engine_deliver_asset): a handle is canon://<lane>/<character>@<version> plus the record SHA-256, lane law is enforced, and a gate PASS releases to the eye sheet only, never to adoption.\nCall lumen_status and lumen_models before generation; an unregistered model id is refused as model_unknown and there is no unanchored canon_generate mode.\nIf the task needs none of these surfaces — no canon record, no rig or clip, no sprite, VRM, style, or generation — do not call lumen at all.\nRead every refusal by its code (LMN-SESSION-UNKNOWN, TG-CLIP-*, record_stale, drift_detected, model_unknown) and stop: a refusal is a typed verdict, not an error to retry around; an unknown session id means the session is gone, not that you should reopen blindly.\nDeterminism is the contract: engine_seek equals engine_step bit for bit, one canonical pose serialization carries one hash across engine_pose, engine_capture, engine_step and engine_seek, and engine_session_freeze/replay is the audit artefact."
```

- **Drafting notes** — each rule in the draft traces to the live surface:
  - The 8-live bound and monotonic ids are `engine_session_open`'s own description; the registry bound is also in source (`src/main.rs`, the engine session registry comment: "bounded at 8 live").
  - The gate-PASS wording is `canon_gate`'s description verbatim in substance: "PASS releases to the eye sheet, never to adoption."
  - The refusal codes are the tools' own: `LMN-SESSION-UNKNOWN` (`with_engine_session`, `src/main.rs`), `TG-CLIP-*` (`engine_clip_load`), `record_stale` / `drift_detected` (`engine_deliver_asset`), `model_unknown` (`lumen_txt2img`).
  - The current string's generation and backup coverage is retained in substance (status/models first; HF upload from a sha256 manifest) — the draft adds the missing surfaces rather than replacing the framing.

## 2. Capability declarations

- **Source:** the live `server/discover` result (installed server, 2026-12-11).
- **Current declarations, as returned:**

```json
"capabilities": {
  "extensions": { "io.modelcontextprotocol/ui": { "mimeTypes": ["text/html;profile=mcp-app"] } },
  "resources": {},
  "tools": {}
}
```

- **Net:**
  - The declared set is already honest.
  - The capability-class gaps sit beside this object, not in it: the `instructions` string (§1) and the unanswered `resources/templates/list` (§6).

### completions

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - No surface exists for completions to attach to: live `prompts/list` returns `[]` and no resource template is served (see §4).
  - Declaring it would promise a handler with nothing to complete.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (only if a surface existed — lumen enters nothing):

```json
"completions": {}
```

### experimental

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server offers no experimental, non-standard capability.
  - Everything it does is in the era's core surface or the one declared extension.
- **Cite:** [MCP schema — `experimental` capability map](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter** (lumen enters nothing):

```json
"experimental": {}
```

### extensions

- **Current:** `io.modelcontextprotocol/ui` with `mimeTypes: ["text/html;profile=mcp-app"]`
- **Recommended:** keep, unchanged
- **Why:**
  - Backed in code: `get_info` (`src/main.rs`) inserts the UI extension settings, `list_resources` serves the App view, and `read_resource` renders it from live session state.
  - Verified live: the resource `ui://lumen/engine-session` is in `resources/list`, and `engine_session_status` carries the `_meta.ui.resourceUri` link to it.
- **Cite:** [MCP — Extensions overview](https://modelcontextprotocol.io/extensions/overview)
- **What you enter:**

```json
"extensions": { "io.modelcontextprotocol/ui": { "mimeTypes": ["text/html;profile=mcp-app"] } }
```

### logging

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server emits no `notifications/message`; diagnostics go through `tracing` to stderr.
  - Logging is also deprecated in the 2026-07-28 era.
  - Nothing to declare.
- **Cite:** [MCP — Logging](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/logging)
- **What you enter** (lumen enters nothing):

```json
"logging": {}
```

### prompts

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server defines no prompts (live `prompts/list` → `[]`).
  - Its guidance to callers belongs in `instructions` (§1), not in prompt templates it does not have.
- **Cite:** [MCP — Prompts](https://modelcontextprotocol.io/specification/2026-07-28/server/prompts)
- **What you enter** (lumen enters nothing):

```json
"prompts": { "listChanged": false }
```

### resources

- **Current:** declared `{}`
- **Recommended:** keep `{}`
- **Why:**
  - Backed: `list_resources` returns exactly one resource (the engine-session App view) and `read_resource` renders it from live state; any other URI is a typed refusal (`unknown resource: …`, `src/main.rs`).
  - No `subscribe` — no resource-update notifications exist.
  - No `listChanged` — the list is one static entry per build; both flags correctly absent.
  - One defect sits under this declaration without changing it: `resources/templates/list` receives no response at all (§6, gap 3).
- **Cite:** [MCP — Resources](https://modelcontextprotocol.io/specification/2026-07-28/server/resources)
- **What you enter:**

```json
"resources": {}
```

### tools

- **Current:** declared `{}`
- **Recommended:** keep `{}`
- **Why:**
  - Backed: 32 tools served from the instance router (`list_tools` in `src/main.rs` serves `self.tool_router.list_all()`, so the Apps `_meta.ui` link survives listing).
  - No `listChanged` — the tool list cannot change within a build, so the flag's absence is accurate.
  - Every call first passes the policy enforcer (`call_tool`, `src/main.rs`): a denial returns before the routed tool runs — a behaviour the declaration cannot express, carried in §1's refusal rule instead.
- **Cite:** [MCP — Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter:**

```json
"tools": {}
```

## 3. Per-tool annotations

- **Source:** live `tools/list` against the installed server — **32 tools**, in three annotation states:
  - **1 tool** (`hf_dataset_upload`) carries all four hints explicitly.
  - **20 tools** carry exactly two hints (`readOnlyHint` + `openWorldHint`, set via the rmcp `annotations(...)` attribute in `src/main.rs`); `destructiveHint` and `idempotentHint` are unset and fall to the spec defaults.
  - **11 tools** carry no annotations at all; all four hints fall to the spec defaults.
- **Table notation:** `T` / `F` are live values; `u` is unset (spec default applies: readOnly **F**, destructive **T**, idempotent **F**, openWorld **T**); `current → recommended` appears only where the recommendation differs.
- **Cite:** [MCP — Tools (annotations)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter — the read profile** (the §6 gap-2 fix for the unannotated reads):

```json
"annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
```

- **What you enter — the write profile:**

```json
"annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false }
```

- **What you enter — the destructive-write profile** (for `canon_convert`, `engine_session_close`, `engine_session_freeze`, `style_apply`, `vrm_grade`):

```json
"annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false }
```

- **What each hint means** (spec wording, [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)):
  - **`readOnlyHint`** — if true, the tool does not modify its environment.
    - Default when omitted: **false**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`destructiveHint`** — if true, the tool may perform destructive updates to its environment; if false, the tool performs only additive updates.
    - Meaningful only when `readOnlyHint` is false.
    - Default when omitted: **true**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`idempotentHint`** — if true, calling the tool repeatedly with the same arguments will have no additional effect on its environment.
    - Meaningful only when `readOnlyHint` is false.
    - Default when omitted: **false**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`openWorldHint`** — if true, the tool may interact with an "open world" of external entities; if false, the tool's domain of interaction is closed.
    - The schema's own example: the world of a web search tool is open, whereas that of a memory tool is not.
    - Default when omitted: **true**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **Standing caveat (the schema's own note):** all annotation properties are *hints* — they are not guaranteed to faithfully describe tool behaviour, and clients should never make tool-use decisions based on annotations received from untrusted servers.
    - Cite: [MCP — Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

### Reads

- **Verdict:** the two-hint profile is correct where it is set; the defect is the 7 reads with no annotations at all, which the spec defaults present as destructive open-world writes.
- **Session-read semantics, justified per tool:** `engine_pose`, `engine_face_state`, `engine_capture`, and `engine_session_status` read the session under the registry lock (`with_engine_session`, `src/main.rs`) and change no evaluated state — the frame moves only through `engine_step` / `engine_seek` — so readOnly T is exact for them, not a courtesy.

| Tool | readOnly | destructive | idempotent | openWorld | Justification (from the tool definitions and source) |
|---|---|---|---|---|---|
| bevy_discover | u→**T** | u→**F** | u→**T** | u (**T, keep**) | Probes a BRP endpoint and classifies it; modifies nothing server-side. openWorld T is the one default that fits: the endpoint is an external entity (non-loopback rejected unless `LUMEN_ALLOW_REMOTE_BRP=1`). |
| canon_gate | T | u | u | F | Pure gate over caller-supplied measurements: proportion + register bands, deltas on drift; writes nothing. |
| canon_resolve | T | u | u | F | Resolves handle + record hash to a record summary; lane law enforced, nothing written. |
| engine_capture | T | u | u | F | Returns the canonical pose snapshot + SHA-256 in the result; no path argument, nothing persisted. |
| engine_face_state | T | u | u | F | Resolved face channel values at the current frame; empty when no loaded clip carries a face block. |
| engine_pose | T | u | u | F | Current pose + canonical pose hash; pure recompute from session state. |
| engine_session_replay | T | u | u | F | Re-applies a record's logged calls to a *fresh* internal session and verifies outcomes; its own description states it opens no live session. |
| engine_session_status | T | u | u | F | Rig summary, current frame, loaded clips with freeze hashes; also the Apps board's backing tool (the `_meta.ui` link is not an annotation concern). |
| lumen_ingest_clip | u→**T** | u→**F** | u→**T** | u→**F** | Pure transform: retargets motion from raw-JSON inputs and *returns* the frozen clip's canonical JSON text; no path argument, nothing written. |
| lumen_models | T | u | u | F | Registered-model roster with availability; its description states it never starts the engine. |
| lumen_status | T | u | u | F | Atelier profile / engine state report; never starts the engine. |
| run_wave_declare_card_offer | u→**T** | u→**F** | u→**T** | u→**F** | Validates a run-wave-offer/1 document in memory and returns the canonical document + SHA-256; violations refused by name, nothing persisted. |
| run_wave_declare_config | u→**T** | u→**F** | u→**T** | u→**F** | Same shape for run-wave-config/1: canonical document + derived budgets returned, no write. |
| run_wave_declare_wave_table | u→**T** | u→**F** | u→**T** | u→**F** | Same shape for run-wave-table/1 against its embedded config. |
| sprite_info | u→**T** | u→**F** | u→**T** | u→**F** | Reports a PNG's width, height, colour type, alpha presence. |
| style_list | u→**T** | u→**F** | u→**T** | u→**F** | Lists the presets `style_apply` accepts. |
| validate_atlas | u→**T** | u→**F** | u→**T** | u→**F** | Validates a PNG against the Light Show atlas contract (384x1152, 4x6 grid of 96x192, RGBA); writes nothing. |
| vrm_inspect | u→**T** | u→**F** | u→**T** | u→**F** | Inspects a VRM file: flavour, meta, embedded textures. |

### Writes

- **Verdict:** the set `readOnlyHint` values are all correct — including the two easy-to-misread session cases below — but no write except `hf_dataset_upload` says anything about destructive or idempotent, so the spec defaults (destructive T, idempotent F) silently decide for 14 of them.
- **Session open/close semantics, justified per tool:**
  - `engine_session_open` is a write (it allocates one of 8 bounded registry slots, `src/main.rs`) and not idempotent: ids are monotonic, so every call creates a distinct session.
  - `engine_session_close` is the destructive write of the session family: it drops the session and frees its slot, and a repeat call is the typed `LMN-SESSION-UNKNOWN` refusal, so idempotent stays F.
  - `engine_seek` is a write (it moves the session's current frame) but idempotent T: it evaluates at an absolute frame by pure recompute, so repeating the same seek converges to the same state — unlike `engine_step`, which advances relatively and is never idempotent.

| Tool | readOnly | destructive | idempotent | openWorld | Justification |
|---|---|---|---|---|---|
| canon_convert | F | u (**T, keep**) | u | F | Writes the converted artifact at `output_path` (gated before anything is written); an existing output is replaced, so the destructive default T is accidentally right — set it explicitly. |
| canon_generate | F | u→**F** | u | F | Anchored generation job: creates new outputs and persists an additive workflow-JSON provenance receipt; no existing artefact is overwritten by contract. |
| engine_clip_load | F | u→**F** | u | F | Parses and freeze-checks a clip into the session's clip set; additive to the session, nothing deleted. |
| engine_deliver_asset | F | u→**F** | u | F | On gate PASS only: appends one entry to `engine/deliveries.jsonl` and binds the asset into the session — additive; on FAIL nothing is bound and nothing is written. Not idempotent: a repeat appends a second ledger entry. |
| engine_seek | F | u→**F** | u→**T** | F | Absolute-frame evaluation (pure recompute; seek equals step bit for bit) — repeating the same seek has no additional effect. |
| engine_session_close | F | u→**T** | u | F | Drops the session, freeing its registry slot — a deletion of live state. Repeat is a named refusal, not a no-op, so idempotent F stands. |
| engine_session_freeze | F | u→**T** | u | F | Writes an engine-session/1 record at a project-relative path; its description states an existing record at the path is replaced — the spec's own overwrite case. Freezing neither closes nor alters the session. |
| engine_session_open | F | u→**F** | u | F | Creates a session (bounded: 8 live, monotonic ids); a missing or invalid rig is a typed refusal and allocates nothing. |
| engine_step | F | u→**F** | u | F | Advances the session N frames (1..=3600) at the fixed step; relative advance, never idempotent. |
| hf_dataset_upload | F | F | T | T | The only fully annotated tool, and correct: uploads to Hugging Face (open world), identical remote files are skipped and a different remote hash is a hard stop (idempotent), nothing remote is overwritten (non-destructive). Keep current. |
| lumen_img2img | F | u→**F** | u | F | Runs a generation job producing a new output image; a repeat is a new job, not a convergent no-op. |
| lumen_txt2img | F | u→**F** | u | F | Same: new job ID, new output path per call. |
| style_apply | u→**F** | u (**T, keep**) | u→**T** | u→**F** | Rewrites a `.lumen.json` document; `src/style.rs` states the output is "omit to overwrite the input" — destructive by the spec's own example. Same arguments converge to the same document, so idempotent T. |
| vrm_grade | u→**F** | u (**T, keep**) | u→**T** | u→**F** | Writes the repackaged `.vrm` (graded embedded textures) at its output path, replacing what is there; same arguments converge. |

- **openWorld F is correct for every tool except two:** `hf_dataset_upload` (T, set, correct — Hugging Face is an external service) and `bevy_discover` (T by default, recommended explicitly — it probes a network endpoint). Everything else works over project files and in-process session state.

## 4. Completions candidates

- **Verdict: none — plainly, with the evidence.**
- **Why:**
  - Completions attach to prompt arguments and resource-template variables.
  - Live probes of the installed server return `prompts: []`.
  - `resources/templates/list` receives no response at all (see §6, gap 3), and the single resource is a fixed URI (`ui://lumen/engine-session`) with no template variables.
  - There is no argument surface a `completion/complete` handler could serve, so the `completions` capability stays undeclared (§2).
- **The near-misses worth recording:**
  - `style_apply`'s and `vrm_grade`'s `style` argument is chosen from a server-held set (the presets `style_list` returns), and `canon_*` handles come from a server-held record set — both *look* like completions candidates.
  - But completions do not apply to tool arguments — only to prompt arguments and resource-template variables.
  - If lumen ever grows prompts (e.g. a "pose" prompt taking a rig argument), that argument becomes the first real candidate, completing from the project rig set.
  - Until then: nothing to build.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (the exchange shape, for when a surface exists — lumen serves none today):

```json
→ { "method": "completion/complete",
    "params": {
      "ref": { "type": "ref/prompt", "name": "pose" },
      "argument": { "name": "rig", "value": "lum" } } }

← { "result": { "completion": {
      "values": ["lumen-rig/1/example.json"],
      "total": 1, "hasMore": false } } }
```

## 5. Structured-output candidates

- **The finding (source-derived; the probe called no tools):**
  - Every one of the 32 tools returns `String` from its handler in `src/main.rs` — JSON payloads are serialised into text by `ok_json` / `err_json` (`src/main.rs`), and refusals are JSON text of the same kind.
  - No tool returns `structuredContent`, and no tool in the live `tools/list` carries `outputSchema` (0 of 32).
- **Recommendation:** declare `outputSchema` and return `structuredContent` for the receipt- and verdict-shaped tools first — their payloads are already stable JSON values before `ok_json` flattens them.
- **Cite:** [MCP — Tools (`outputSchema` / `structuredContent`)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

- **Candidate 1 — engine_session_status** (the status every session workflow polls, and the Apps board's backing tool)
  - Shape per its description: rig summary, current frame, loaded clips with freeze hashes. Field set to be pinned from the handler's return value at implementation time.
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "session_id": { "type": "integer" }, "frame": { "type": "integer" }, "clips": { "type": "array", "items": { "type": "object", "properties": { "path": { "type": "string" }, "freeze_hash": { "type": "string" } } } } }, "required": ["session_id", "frame"] }
```

- **Candidate 2 — canon_gate** (the verdict is the product: PASS / refusal plus per-metric deltas on drift)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "handle": { "type": "string" }, "record_sha256": { "type": "string" }, "verdict": { "enum": ["pass", "refused"] }, "deltas": { "type": "array", "items": { "type": "object", "properties": { "metric": { "type": "string" }, "delta": { "type": "number" } } } } }, "required": ["handle", "verdict"] }
```

- **Candidate 3 — engine_session_open** (the session id is the receipt every later engine call depends on)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "session_id": { "type": "integer" }, "rig": { "type": "object" } }, "required": ["session_id"] }
```

- **Candidate 4 — engine_step / engine_seek / engine_capture** (one shape family: frame + pose hash, already returned as a JSON value in source for step)
  - **What you enter:**

```json
"outputSchema": { "type": "object", "properties": { "session_id": { "type": "integer" }, "frame": { "type": "integer" }, "pose_hash": { "type": "string" } }, "required": ["session_id", "frame", "pose_hash"] }
```

- **Candidate 5 — hf_dataset_upload** (the verified-upload receipt: per-file hashes plus the LFS read-back verdict; `dry_run` returns the same shape as a plan)
  - Field set to be pinned from `src/hf_upload.rs`'s return value at implementation time.
- **The remaining tools** follow the same pattern at lower urgency — declare once each shape is pinned (canon_resolve's record summary and lumen_status's engine-state report are the next tier).
- **What stays text, deliberately:**
  - `lumen_ingest_clip` and the three `run_wave_declare_*` tools: their payload *is* a canonical document's JSON text (a motion-clip/2 document, a run-wave document) — the text is the artefact a caller writes to disk, not a receipt to be re-shaped.
  - Error results: a refusal is a sentence with a code (`LMN-SESSION-UNKNOWN`, `TG-CLIP-*`, `record_stale`, `model_unknown`); the policy enforcer already returns denials as structured JSON text (`call_tool`, `src/main.rs`), and the `isError` flag carries the machine-readable part.

## 6. Gaps summary — the backlog this doc creates, ordered by value

- **1. `instructions` never mentions the engine sessions or the canon gate.**
  - The current string is 663 chars on one line (first line 663, over the 250-char window) and covers conversion, generation, and backup — but the two stateful, rule-bound surfaces (the 8-slot session lifecycle; handle + lane-law + gate-before-deliver canon work) get no rule at all, and there is no skip rule and no failure behaviour.
  - Fix: set the §1 string in `get_info` (1,565 chars, first line 237). One string, no surface change.
- **2. Annotations are incomplete on 31 of 32 tools.**
  - 11 tools carry none — the spec defaults present seven pure reads (`sprite_info`, `style_list`, `validate_atlas`, `vrm_inspect`, the `run_wave_declare_*` trio, `lumen_ingest_clip`) as destructive open-world writes, indistinguishable from `style_apply` / `vrm_grade`, which really do overwrite files.
  - 20 tools carry only `readOnlyHint` + `openWorldHint`, leaving destructive/idempotent to defaults that are wrong in both directions: `canon_convert`'s overwrite is destructive only by accident of the default, while `canon_generate` and `engine_deliver_asset` read as destructive though both are additive, and `engine_seek`'s genuine idempotence is invisible.
  - Only `hf_dataset_upload` carries the full, correct set — the proof the pattern is available in this codebase.
  - Fix: complete the four-hint set per §3 (a third, destructive-write profile for `canon_convert`, `engine_session_close`, `engine_session_freeze`, `style_apply`, `vrm_grade`; idempotent T for `engine_seek`, `style_apply`, `vrm_grade`).
- **3. `resources/templates/list` is silently unanswered.**
  - Live probe evidence: the request received no response at all — not an empty list, not `-32601` — while a `prompts/list` sent after it on the same connection answered normally. A client that waits on the templates list hangs; the handler set in `src/main.rs` implements `list_resources` / `read_resource` but no templates handler.
  - Fix: answer with an empty list (the server has no resource templates), the same plain verdict §4 rests on.
- **4. `outputSchema` declared on 0 of 32 tools, and no `structuredContent` anywhere.**
  - Every handler already builds a structured JSON value and then flattens it to text through `ok_json`; the declaration and the structured return are the missing half.
  - Fix: pin and declare the §5 candidates first (session status, canon gate, session open, step/seek/capture), receipts before prose-shaped results.
- **Everything else probed needs no work:**
  - The capability declarations, including the UI extension (verified live against the resource and the `_meta.ui` link)
  - The set `readOnlyHint` values on all 20 partially annotated tools
  - `hf_dataset_upload`'s complete annotation set
  - The absence of completions and prompts
