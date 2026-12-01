# LVN — `lvn-script/1` — FROZEN SPECIFICATION

- **Status: FROZEN.** This is the `lvn-script/1` specification
  of record. Changes require a format revision (`lvn-script/2`),
  never an edit in place.
- **Frozen:** 2026-11-30, under Matt's ruling of the same date
  ("Commission the LVN v1 build now — frozen spec, grammar,
  reference compiler, test corpus").
- **Derived from:** `LUMEN-VN-SCRIPT-FORMAT-DESIGN.md` with the
  §8 register rulings LQ-1…LQ-8 (Owner walk, 2026-11-30) written
  into the body. Where this spec and the design disagree, this
  spec governs.
- **Host declaration:** `host: lumen-core`, no waiver.
- **Names of record (LQ-1):** the format is **LVN**; source
  files carry the extension **`.lvn`**; the format identifier
  is **`lvn-script/1`**; the save format identifier is
  **`lvn-save/1`**.
- **Canon (LQ-8):** canon is meister's structured story data.
  LVN is a host-side authoring surface. The compiled frozen
  story data (§5) is what ships, saves against, and
  interchanges — never the `.lvn` text alone.

---

## 1. Position and contract

LVN is a pure-VN script format: dialogue, choices, staged
presentation. Systems-driven narrative is out of scope and the
vocabulary grows no systems constructs.

The runtime contract has four clauses:

1. **Everything is enumerable.** Every piece of state a script
   can touch is declared data the compiler and evaluator can
   list completely. If it can't be listed, it can't be saved,
   so it can't exist.
2. **Saves are positions in a frozen build.** A save names the
   SHA-256 of a frozen story build and a statement identity
   inside it. A mismatched build is refused by name (§8),
   never silently landed.
3. **Determinism is total.** Evaluation is a pure function of
   (frozen build, save state, reader input sequence). No
   wall-clock, no unseeded randomness, no ambient host state.
   Twin runs are byte-identical. Compilation is likewise
   deterministic: same sources → byte-identical frozen
   document.
4. **The script is an authoring surface, not the artefact.**
   The evaluator consumes only the frozen document (§5),
   never `.lvn` text.

## 2. Source files and structure

An LVN project is a set of UTF-8 `.lvn` files, NFC-normalized,
LF line endings. A file is a sequence of **blocks**; a block
begins with a label line and ends at the next label line or
EOF. Comments run from `#` to end of line (outside strings).

Directives (`@name …`) appear at file head and configure the
project:

| Directive | Meaning |
|---|---|
| `@format lvn-script/1` | required; any other value is refused by name |
| `@title "…"` | project title |
| `@seed <int>` | project seed for seeded variation (§7); default `0` |
| `@state` | state declaration block (§4) |
| `@actor <id>` | actor declaration block (§6.2) |
| `@transitions` | transition alias declarations (§6.3) |
| `@styles` | named style objects (presentation data, §6.4) |

A label is `* name`, optionally followed by `| "heading"`.
The heading form marks a **save anchor** (§8) and gives the
anchor its player-facing name.

**Fall-through is not implicit between blocks.** A block ends
with an explicit transfer (`jump`, `call`/`return`, `menu`
whose every branch transfers, or `end`). A block that runs off
its end without one is a compile error. The single exception
is gather fall-through *inside* a block (§3.3).

Identifiers match `[A-Za-z_][A-Za-z0-9_]*`. Identifiers
containing `$` are reserved to the compiler; a source using
one is refused.

## 3. Statements

One statement per line; indentation (spaces, in multiples of
the block's established unit) groups `menu` branches and
`if`/`else` bodies.

| Statement | Meaning |
|---|---|
| `e "Text."` | say line — speaker id + text (§3.1) |
| `"Narration."` | say line with no speaker |
| `scene <bg> [with <transition>]` | set background (§6) |
| `show <actor> <expression> [at <slot>] [with …]` | stage an actor |
| `hide <actor> [with …]` | unstage an actor |
| `play music <asset> [fade <dur>]` / `stop music [fade <dur>]` | BGM channel |
| `play sound <asset> [on <channel>]` | SE channel (default channel `0`) |
| `set f.x = <expr>` / `set sf.x = <expr>` | assignment (§4) |
| `if <expr>:` … `else:` … | conditional block |
| `menu:` | choice block (§3.2) |
| `jump <label>` / `call <label>` / `return` | transfer |
| `commit` | commit the pending staging delta now (§6.3) |
| `nosave` / `saveok` | region toggle: anchors under `nosave` are inert (§8) |
| `end` | end of story (a value, not a crash) |

Anything not in the vocabulary is not in the language. There
is no escape-hatch statement: no embedded language, no eval,
no user-defined functions or macros.

### 3.1 Say lines and pace marks

A say line is a speaker id (a declared actor, §6.2) and a
string. A say line may also carry an expression —
`rin smile "…"` — which is a staging update to that actor's
expression, committed with the line itself (§6.3). Inside
the string, pace marks are typed constructs:

- `{w}` — wait for reader
- `{w=<int>}` — timed wait, integer milliseconds, cancellable
- `{nw}` — no-wait: the line completes without a reader pause
- `{p}` — page break after this line
- `{ruby="<reading>"}…{/ruby}` — ruby annotation span
- `{f.x}` — interpolation: an expression evaluated and
  formatted at display time

Display speed is a style property (§6.4), never inline text
state; there is no `{speed=…}`.

Variation constructs (`{cycle: …}`, `{shuffle: …}`) may also
appear in say text; §7 defines them.

### 3.2 Choices

```
menu:
    "Take the early train." if f.money >= 400:
        jump platform_early
    "Wait for Rin.":
        call wait_for_rin
```

A choice is text + optional condition + an indented block.
A choice whose condition evaluates false is not offered.
Choosing is a reader input; the choice taken is recorded in
the run's input sequence (§8), which is what makes replay
exact. A menu with zero offered choices at evaluation time
is a runtime refusal (`EmptyMenu`).

### 3.3 Gather sugar (LQ-4)

Gather sugar ships in v1, alongside labels. It is **surface
syntax only**: it desugars to the label mechanism, and labels
remain the evaluator's only rejoin primitive.

- A choice branch whose block ends **without** a transfer
  statement falls through to the **rejoin point**: the
  statement immediately following the `menu` in the
  enclosing block.
- The compiler realises the fall-through by appending
  `jump g$<label>$<n>` to the branch, where `<label>` is the
  enclosing block's label and `<n>` is the menu's ordinal
  within the block, and placing the synthetic label
  `g$<label>$<n>` on the rejoin statement.
- If a menu with a fall-through branch is the **last**
  statement of its block, there is no rejoin point: compile
  error (`GatherWithoutRejoin`).
- An `if` branch is not a choice branch: `if`/`else` bodies
  rejoin structurally and need no transfer and no sugar.

## 4. State and expressions

State is declared in `@state`, in three lifetime scopes:

```
@state
    f.money: int = 0          # saved with the game
    sf.endings_seen: int = 0  # persists across saves/sessions
    tf.hover: string = ""     # never saved
```

- `f.` — game state: part of every save.
- `sf.` — system state: per-install, outside saves.
- `tf.` — transient state: evaluator scratch, never
  serialised; a save taken while `tf.` is non-default saves
  none of it.

Types are `int`, `float`, `string`, `bool`. Every variable
has a declared type and a literal default of that type.
Types are checked at compile time; undeclared variables are
compile errors (`UndeclaredVariable`). There is no silent
zero/empty dual state.

A variable declared `shared` (e.g. `f.money: int = 0 shared`)
is emitted as an ink `VAR` (§5.2). **Flow conditions** (menu
conditions, `if` conditions) may reference **only shared
variables**; the compiler rejects a flow condition over a
non-shared variable (`NonSharedFlowCondition`). This is what
makes the ink projection total.

Expressions are a restricted pure sublanguage: literals,
declared variables, arithmetic `+ - * / %`, comparison
`== != < <= > >=`, boolean `and or not`, parentheses, and
the closed builtin set `len`, `min`, `max`, `clamp`. No
function definitions, no recursion, no host calls, no I/O.
An expression always terminates. Integer arithmetic is
checked: overflow is a runtime refusal (`ArithmeticOverflow`),
never a wrap. Division or modulo by zero is
`DivisionByZero`. A float operation producing NaN or an
infinity is `NonFiniteFloat`. Float literals that do not
parse exactly are compile errors (§9).

Assignment (`set`) may target `f.` and `sf.` variables only,
never `tf.` (transient state is evaluator scratch; scripts
read it, the host writes it) and never an implicit variable
(§7).

## 5. Compilation and the frozen story data

### 5.1 Pipeline and statement identity

The compiler parses, type-checks against `@state` and actor
declarations, resolves labels, desugars gathers (§3.3),
assigns statement identities, and emits one frozen story
document per project.

Every executable statement gets an id `<label>#<ordinal>`
(ordinal = index of the statement within its block, in source
order, counting from 0). A statement nested inside an `if`
body or a choice branch extends its parent's id with the
nested ordinal path: `<label>#<ord>.<subord>` (deeper nesting
extends further). Ids are therefore stable under edits
outside the edited block and unique across the project.
Each statement also carries a content hash: the first 16
hex digits of the SHA-256 of its canonical compiled form.
Saves, voice manifests, translation overlays, and the ink
projection address statements by this id.

### 5.2 The frozen document

The frozen document is canonical JSON (§9) with root keys:

- `format`: `"lvn-script/1"`.
- `inkVersion`: `21`.
- `root`: the **flow core**, a valid ink-JSON story under
  the LVN projection profile: knots are LVN labels (flat, no
  stitches); say text appears as ink content strings; pace
  marks and statement identity ride as ink **tags** (strings
  beginning `#`), never as staging semantics; choices and
  diverts compile to ink weave structures; shared variables
  appear as ink `VAR` declarations.
- `listDefs`: `{}` (LVN defines no ink lists in v1).
- `lumen`: the extension object (§5.3). Ink runtimes ignore
  unknown root keys.

**Projection rule:** stripping the `lumen` key yields the
interchange document, byte-for-byte the flow core. Adding it
back is a merge by statement id, not a parse. A stripped
document is a *flow sketch*, not canon, and tools must label
it as such.

**Interchange direction (LQ-3): one-way, permanently.**
LVN → ink projection exists; an ink importer into LVN does
not and will not. Ink import is a meister-level act. LVN is
never a source of story data.

### 5.3 The `lumen` extension object

Keyed by statement id where applicable, it carries:

- `spec`: the SHA-256 of this specification document (the
  canon pin the build cites).
- `title`, `seed`.
- `state`: the full typed `@state` table (all scopes, shared
  flags, defaults).
- `actors`: actor declarations (expression sets, colours).
- `transitions`: transition table (built-ins + aliases).
- `styles`: named style objects.
- `anchors`: save anchors (statement id, heading, inert flag).
- `program`: the compiled statement list in execution order,
  each with `id`, `kind`, kind fields, and `hash`.

### 5.4 Evaluator input

The evaluator consumes only the frozen document. One step =
one statement: staging statements update the staging state
(§6), say statements emit a text event and wait for reader
input, choices wait for a choice input, transfers move the
program counter. All transitions are pure functions of
(current state, input).

## 6. Staging semantics

The evaluator maintains a **staging state** (pure data): a
background slot, actor slots, audio channel state. The shell
displays whatever the staging state says; the script never
touches pixels.

### 6.1 Layers

- `background` — one slot, holds a background asset id.
- `stage` — actor slots `left`, `center`, `right`, plus
  numbered overflow slots `s4`, `s5`, …. One actor per slot;
  one placement per actor.
- `message` — the text surface; not script-addressable
  except through say lines and page marks.

Layer contents are staging state, hence part of every save.

### 6.2 Actors

An actor is declared once with an expression set and a
display colour:

```
@actor rin
    expressions: neutral, smile, worried
    color: "#c96f4a"
```

`show rin smile` sets rin's placement and expression as
state. Showing an actor with an undeclared expression is a
compile error (`UndeclaredExpression`); showing an
undeclared actor is `UndeclaredActor`. Asset resolution
(which image is `rin/smile`) is a project manifest concern,
outside the format.

### 6.3 The transaction rule

Staging statements between interacting statements (say,
menu) accumulate into a **pending staging delta**. The delta
commits — atomically, as one visible change — at the next
interacting statement or at an explicit `commit`. A `with
<transition>` on any staging statement in the delta names
the transition the commit animates with; conflicting `with`s
in one delta are a compile error where statically decidable
and a runtime refusal (`ConflictingTransition`) otherwise.
Transitions are named with integer-millisecond duration
data: built-ins `dissolve(ms)`, `fade(ms)`, `movein(ms)`,
`none`, plus project aliases from `@transitions`. There are
no effect numbers. Skipping or interrupting a transition
lands on exactly the committed state: the evaluator's state
after a commit never depends on how much of an animation the
reader watched.

### 6.4 Audio and styles

One `music` channel; numbered `sound` channels; `voice`
bound via the production manifest (§10). `fade` durations
are integer milliseconds of data; channel state (asset,
target volume) is staging state; the fade itself is
presentation timing under the transaction rule. Text styles
are named style objects declared in `@styles`, referenced by
actors or the message layer.

**NVL (LQ-6):** full-screen text presentation is a
**project-wide style property only**. The script carries no
per-block NVL property, and the grammar has no construct for
it.

## 7. Seeded variation (LQ-5)

Seeded variation ships in v1. **Unseeded randomness is
excluded permanently**: there is no `rnd` verb and no
construct whose output is not a pure function of the frozen
build, the save state, and the input sequence.

Two constructs may appear inside say text:

- `{cycle: "a" | "b" | …}` — successive displays of the
  construct show successive alternatives, wrapping. The
  construct keeps a counter (starting 0): it shows
  alternative `counter mod n`, then increments the counter.
- `{shuffle: "a" | "b" | …}` — each display draws an index
  from the project RNG: `index = next_u64() mod n`. Repeats
  are possible; the construct keeps no counter.

Alternatives are string literals; inside a say string they
are written with escaped quotes (`{cycle: \"a\" | \"b\"}`).

Each construct has an identity `<stmtid>%<k>` (k = its
ordinal within the statement's text, counting from 0).

**Implicit state.** The RNG state (one unsigned 64-bit
integer) and every cycle counter live in **implicit `f.`
state**: they are part of every save (§8, key `variation`),
visible to tooling, and never directly assignable or
readable from script expressions (names under `f.__` are
reserved; referencing one is `ReservedName`).

**RNG.** SplitMix64. State `s` (u64). One draw:

```
s = s + 0x9E3779B97F4A7C15            (wrapping)
z = s
z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9   (wrapping)
z = (z ^ (z >> 27)) * 0x94D049BB133111EB   (wrapping)
return z ^ (z >> 31)
```

The initial state is the project seed (`@seed`, default 0).
Same seed + same state + same input sequence ⇒ same text,
on every platform, forever: variation is replayable exactly
like every other part of a run.

## 8. Saves

A save is a canonical JSON document:

```
{
  "format": "lvn-save/1",
  "build":  "<sha256 of the frozen story document>",
  "at":     "<statement id — a save anchor>",
  "state":  { …every f. variable, by name… },
  "stage":  { …background, actor placements+expressions,
              audio channel state… },
  "variation": { "rng": <u64>, "cycle": { "<construct id>": <count>, … } },
  "seen":   [ …statement ids already read… ],
  "choices":[ …choice indices taken, in order… ]
}
```

- `build` binds the save to one frozen build. Loading a save
  whose `build` differs from the loaded story's hash is
  refused (`BuildMismatch`).
- `at` is a save anchor — a label with a heading. Saves are
  written only when the program counter rests at an anchor
  and no staging delta is pending (anchors are statement
  boundaries, and a statement boundary is always a committed
  state). Anchors inside a `nosave` region are inert: saving
  there is refused (`AnchorInert`).
- `state` is the complete `f.` scope. `sf.` state lives in a
  separate per-install store, written independently; `tf.`
  is in no save.
- `seen` is the read-history: statement ids displayed. It
  drives skip-read-text and the backlog (a read-only
  presentation of `seen`; the backlog is not state).
- `choices` records the input sequence. `build` + `choices`
  + the initial state define the entire run: replaying the
  choices from the start reproduces any save exactly.

**Rollback (LQ-2): NOT in v1.** v1 ships anchors-only saves.
Rollback (snapshot ring at interacting statements) is
`lvn-script/2` material, to be added once one title has
exercised this save contract. The save format carries no
rollback trace, by design.

## 9. Canonical serialization

Frozen documents and saves are canonical JSON:

1. **Floats:** the shortest decimal that round-trips to the
   identical binary64 value, parsed only through an
   exactly-rounded parser. NaN and infinities are
   unrepresentable: producing one fails the compile or the
   evaluation. Integers are integers — `400` never
   serializes as `400.0`. Durations are integer
   milliseconds; the format has no float seconds.
2. **Objects:** keys sorted lexicographically; no duplicate
   keys. **Arrays:** semantic order (statement order, slot
   order), never re-sorted.
3. **Text:** UTF-8, NFC, LF endings in sources; string
   escapes minimal (only what JSON requires).
4. **Identity:** the frozen document's hash is SHA-256 over
   its canonical bytes.
5. **Versioning:** every document carries its format
   string. A reader must refuse a major version it does not
   implement, by name (`UnsupportedFormat`), not degrade
   silently.

## 10. Deliberate exclusions

Stated so a future contributor doesn't "fix" them:

1. **No embedded general-purpose language.** No eval, no
   user functions/macros. A vocabulary gap is answered by a
   format revision, never an escape hatch. Computation a
   title needs belongs in the host, entering the story as
   declared state.
2. **No unseeded randomness** (§7). Variation comes from
   reader choice or seeded, save-visible state.
3. **No UI definition.** No screens or layout language; the
   shell owns UI. The story emits text/choice events.
4. **No asset embedding or asset logic.** Scripts name
   assets by id; resolution lives in the project manifest.
5. **No mid-transaction or mid-statement saves.** Anchors
   only (§8).
6. **No localisation machinery in the script.** Every line
   has a stable statement identity (§5.1) — the hook
   extraction and overlay tools (meister-side) need.
   Translation files are separate artefacts keyed by
   statement id.
7. **No networking, file I/O, or clock.**
8. **No voice manifest in the format (LQ-7).** Voice binding
   (statement id → voice asset) is a **meister production
   artefact**, outside this format's scope. Re-voicing never
   edits script text.
9. **No ink importer (LQ-3)** and **no per-block NVL
   property (LQ-6)**, per §5.2 and §6.4.

## 11. Bounds

All implementations must enforce, and refuse beyond:

| Bound | Value |
|---|---|
| Source size per file | 1 MiB |
| Files per project | 256 |
| Statements per project | 65,536 |
| Blocks (labels) per project | 4,096 |
| Nesting depth (`if`/`menu`) | 32 |
| Call-stack depth | 64 |
| Expression depth | 64 |
| String literal length | 16 KiB |
| Alternatives per variation construct | 64 |
| Evaluation steps per run (fuel) | 1,000,000 |
| Save document size | 4 MiB |

## 12. Refusals (named)

Compilers and evaluators refuse by these names, never by
silent degradation:

`UnsupportedFormat`, `SourceTooLarge`, `TooManyStatements`,
`DuplicateLabel`, `UnknownLabel`, `UndeclaredVariable`,
`UndeclaredActor`, `UndeclaredExpression`, `TypeMismatch`,
`NonSharedFlowCondition`, `FallThroughBlock`,
`GatherWithoutRejoin`, `ReservedName`, `ConflictingTransition`,
`NonFiniteFloat`, `DivisionByZero`, `ArithmeticOverflow`,
`EmptyMenu`, `ChoiceOutOfRange`, `CallStackOverflow`,
`StepBudgetExhausted`, `BuildMismatch`, `AnchorInert`,
`SaveNotAtAnchor`, `MalformedDocument`, `NestingTooDeep`.

## 13. Grammar (normative)

```
project     := directive* block*
directive   := "@format" ident
             | "@title" string
             | "@seed" int
             | "@state" decl*
             | "@actor" ident actorprop*
             | "@transitions" alias*
             | "@styles" style*
decl        := scope "." ident ":" type ("=" literal)? ("shared")?
scope       := "f" | "sf" | "tf"
type        := "int" | "float" | "string" | "bool"
actorprop   := "expressions" ":" ident ("," ident)*
             | "color" ":" string
alias       := ident "=" ident "(" int ")"
style       := ident ":" pair ("," pair)*
block       := label statement*
label       := "*" ident ("|" string)?
statement   := say | stage | audio | set | if | menu
             | jump | call | "return" | "commit" | "end"
             | "nosave" | "saveok"
say         := (ident (ident)?)? string
stage       := "scene" ident with?
             | "show" ident ident ("at" slot)? with?
             | "hide" ident with?
with        := "with" transition
transition  := ident ("(" int ")")?
audio       := "play" "music" ident ("fade" int)?
             | "stop" "music" ("fade" int)?
             | "play" "sound" ident ("on" int)? ("fade" int)?
set         := "set" var "=" expr
if          := "if" expr ":" statement* ("else" ":" statement*)?
menu        := "menu" ":" choice+
choice      := string ("if" expr)? ":" statement*
jump        := "jump" ident
call        := "call" ident
var         := scope "." ident
slot        := "left" | "center" | "right" | "s" int
expr        := or
or          := and ("or" and)*
and         := not ("and" not)*
not         := "not" not | cmp
cmp         := add (("=="|"!="|"<"|"<="|">"|">=") add)?
add         := mul (("+"|"-") mul)*
mul         := unary (("*"|"/"|"%") unary)*
unary       := "-" unary | atom
atom        := literal | var | builtin "(" expr ("," expr)* ")"
             | "(" expr ")"
builtin     := "len" | "min" | "max" | "clamp"
literal     := int | float | string | "true" | "false"
textpart    := plain | "{w}" | "{w=" int "}" | "{nw}" | "{p}"
             | "{ruby=" string "}" textpart* "{/ruby}"
             | "{" expr "}"
             | "{cycle:" alt ("|" alt)* "}"
             | "{shuffle:" alt ("|" alt)* "}"
alt         := string
```

*End of `lvn-script/1`.*
