//! The deterministic evaluator. Consumes only a frozen
//! document (spec §5.4): one step = one statement; staging
//! statements accumulate into a pending delta that commits at
//! the next interacting statement; say/menu statements emit
//! events and wait for reader input. Saves are written only
//! at anchors and bind to the build hash (§8). No rollback
//! in v1 (LQ-2).

use crate::canon::Json;
use crate::compile::{FrozenDoc, sha256_hex};
use crate::error::{LvnError, LvnResult, refuse};
use crate::rng::SplitMix64;
use std::collections::BTreeMap;

/// Spec §11: call-stack depth.
pub const CALL_STACK_MAX: usize = 64;
/// Spec §11: evaluation steps per run (fuel).
pub const STEP_BUDGET_MAX: u64 = 1_000_000;

/// A runtime value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Integer.
    Int(i64),
    /// Float (always finite inside the evaluator).
    Float(f64),
    /// String.
    Str(String),
    /// Boolean.
    Bool(bool),
}

impl Value {
    fn from_json(value: &Json) -> LvnResult<Value> {
        match value {
            Json::Int(v) => Ok(Value::Int(*v)),
            Json::Float(v) if v.is_finite() => Ok(Value::Float(*v)),
            Json::Str(s) => Ok(Value::Str(s.clone())),
            Json::Bool(b) => Ok(Value::Bool(*b)),
            _ => refuse("MalformedDocument", "bad default value"),
        }
    }

    fn to_json(&self) -> Json {
        match self {
            Value::Int(v) => Json::Int(*v),
            Value::Float(v) => Json::Float(*v),
            Value::Str(s) => Json::Str(s.clone()),
            Value::Bool(b) => Json::Bool(*b),
        }
    }

    fn render(&self) -> String {
        match self {
            Value::Int(v) => v.to_string(),
            Value::Float(v) => crate::canon::format_float(*v),
            Value::Str(s) => s.clone(),
            Value::Bool(b) => b.to_string(),
        }
    }
}

/// Staging state: pure data, part of every save.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stage {
    /// Background asset id.
    pub background: Option<String>,
    /// Actor placements: actor -> (slot, expression).
    pub actors: BTreeMap<String, (String, String)>,
    /// Music channel asset.
    pub music: Option<String>,
    /// Sound channels: channel -> asset.
    pub sounds: BTreeMap<i64, String>,
}

impl Stage {
    fn to_json(&self) -> Json {
        let actors = self
            .actors
            .iter()
            .map(|(actor, (slot, expr))| {
                crate::compile::obj([
                    ("actor", Json::Str(actor.clone())),
                    ("slot", Json::Str(slot.clone())),
                    ("expression", Json::Str(expr.clone())),
                ])
            })
            .collect();
        let sounds = self
            .sounds
            .iter()
            .map(|(ch, asset)| Json::Arr(vec![Json::Int(*ch), Json::Str(asset.clone())]))
            .collect();
        crate::compile::obj([
            ("background", opt_str(&self.background)),
            ("actors", Json::Arr(actors)),
            ("music", opt_str(&self.music)),
            ("sounds", Json::Arr(sounds)),
        ])
    }

    fn from_json(value: &Json) -> LvnResult<Stage> {
        let mut stage = Stage {
            background: value
                .get("background")
                .and_then(Json::as_str)
                .map(str::to_string),
            ..Stage::default()
        };
        if let Some(actors) = value.get("actors").and_then(Json::as_arr) {
            for entry in actors {
                let actor = entry.get("actor").and_then(Json::as_str).unwrap_or("");
                let slot = entry.get("slot").and_then(Json::as_str).unwrap_or("");
                let expr = entry.get("expression").and_then(Json::as_str).unwrap_or("");
                stage
                    .actors
                    .insert(actor.into(), (slot.into(), expr.into()));
            }
        }
        stage.music = value
            .get("music")
            .and_then(Json::as_str)
            .map(str::to_string);
        if let Some(sounds) = value.get("sounds").and_then(Json::as_arr) {
            for entry in sounds {
                if let Some(pair) = entry.as_arr()
                    && let (Some(ch), Some(asset)) = (
                        pair.first().and_then(Json::as_int),
                        pair.get(1).and_then(Json::as_str),
                    )
                {
                    stage.sounds.insert(ch, asset.to_string());
                }
            }
        }
        Ok(stage)
    }
}

fn opt_str(value: &Option<String>) -> Json {
    match value {
        Some(s) => Json::Str(s.clone()),
        None => Json::Null,
    }
}

/// Reader input: the only influence on a run besides the
/// frozen build and the starting state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// Advance past a say line.
    Advance,
    /// Take the choice at this index among the offered ones.
    Choose(usize),
}

/// An event emitted by the evaluator.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A say line was displayed. The evaluator now waits for
    /// `Input::Advance`.
    Text {
        /// Statement id.
        stmt: String,
        /// Speaker actor id, or None for narration.
        speaker: Option<String>,
        /// Fully rendered text (interpolation and variation
        /// resolved).
        text: String,
    },
    /// A menu is offered. The evaluator now waits for
    /// `Input::Choose`.
    Choices {
        /// Statement id of the menu.
        stmt: String,
        /// Offered choice texts, in source order.
        options: Vec<String>,
    },
    /// The story ended.
    Ended,
    /// The evaluator arrived at a save anchor. `save()` is
    /// valid now; `Input::Advance` continues past the anchor.
    Anchor {
        /// The anchor's label.
        label: String,
    },
}

/// What the evaluator is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waiting {
    Nothing,
    Advance,
    Choice,
}

/// The deterministic LVN evaluator over one frozen build.
pub struct Evaluator {
    build_hash: String,
    program: Vec<Json>,
    labels: BTreeMap<String, usize>,
    pc: usize,
    call_stack: Vec<usize>,
    state: BTreeMap<String, Value>,
    sf_state: BTreeMap<String, Value>,
    stage: Stage,
    pending: Vec<PendingOp>,
    pending_transition: Option<String>,
    rng: SplitMix64,
    cycles: BTreeMap<String, u64>,
    seen: Vec<String>,
    choices: Vec<u64>,
    steps: u64,
    waiting: Waiting,
    offered: Vec<usize>, // program indices of offered branch targets
    ended: bool,
    anchor_reported: bool,
}

#[derive(Debug, Clone)]
enum PendingOp {
    Scene(String),
    Show(String, String, String),
    Hide(String),
    Music(Option<String>),
    Sound(i64, String),
}

impl Evaluator {
    /// Create an evaluator over a frozen build. Refuses a
    /// document whose format is not `lvn-script/1`.
    pub fn new(frozen: &FrozenDoc) -> LvnResult<Evaluator> {
        let doc = &frozen.doc;
        match doc.get("format").and_then(Json::as_str) {
            Some("lvn-script/1") => {}
            other => {
                return refuse("UnsupportedFormat", format!("frozen doc format {other:?}"));
            }
        }
        let lumen = doc
            .get("lumen")
            .ok_or_else(|| LvnError::new("MalformedDocument", "missing lumen object"))?;
        // The evaluator implements exactly one spec revision:
        // a frozen doc stamped with another canon pin refuses.
        match lumen.get("spec").and_then(Json::as_str) {
            Some(pin) if pin == crate::compile::SPEC_SHA256 => {}
            other => {
                return refuse("UnsupportedFormat", format!("spec pin {other:?}"));
            }
        }
        let program = lumen
            .get("program")
            .and_then(Json::as_arr)
            .ok_or_else(|| LvnError::new("MalformedDocument", "missing program"))?
            .to_vec();
        let mut labels = BTreeMap::new();
        if let Some(blocks) = lumen.get("blocks").and_then(Json::as_arr) {
            for block in blocks {
                if let (Some(label), Some(start)) = (
                    block.get("label").and_then(Json::as_str),
                    block.get("start").and_then(Json::as_int),
                ) {
                    labels.insert(label.to_string(), start as usize);
                }
            }
        }
        let mut state = BTreeMap::new();
        let mut sf_state = BTreeMap::new();
        if let Some(decls) = lumen.get("state").and_then(Json::as_arr) {
            for decl in decls {
                let name = decl.get("name").and_then(Json::as_str).unwrap_or("");
                let default = decl
                    .get("default")
                    .ok_or_else(|| LvnError::new("MalformedDocument", "decl without default"))?;
                let value = Value::from_json(default)?;
                if name.starts_with("sf.") {
                    sf_state.insert(name.to_string(), value);
                } else if name.starts_with("f.") {
                    state.insert(name.to_string(), value);
                }
            }
        }
        let seed = lumen.get("seed").and_then(Json::as_int).unwrap_or(0) as u64;
        // Entry point: the first block in source order (the
        // blocks array preserves it; the label map does not).
        let pc = lumen
            .get("blocks")
            .and_then(Json::as_arr)
            .and_then(|blocks| blocks.first())
            .and_then(|block| block.get("start"))
            .and_then(Json::as_int)
            .unwrap_or(0) as usize;
        Ok(Evaluator {
            build_hash: frozen.build_hash.clone(),
            program,
            labels,
            pc,
            call_stack: Vec::new(),
            state,
            sf_state,
            stage: Stage::default(),
            pending: Vec::new(),
            pending_transition: None,
            rng: SplitMix64::new(seed),
            cycles: BTreeMap::new(),
            seen: Vec::new(),
            choices: Vec::new(),
            steps: 0,
            waiting: Waiting::Nothing,
            offered: Vec::new(),
            ended: false,
            anchor_reported: false,
        })
    }

    /// The build hash this evaluator is bound to.
    pub fn build_hash(&self) -> &str {
        &self.build_hash
    }

    /// Current `f.`/`sf.` variable value, for hosts and tests.
    pub fn var(&self, name: &str) -> Option<&Value> {
        self.state.get(name).or_else(|| self.sf_state.get(name))
    }

    /// The committed staging state.
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// Whether the evaluator rests at a save anchor with no
    /// pending staging delta (spec §8).
    pub fn at_anchor(&self) -> Option<String> {
        if !self.pending.is_empty() || self.waiting != Waiting::Nothing || self.ended {
            return None;
        }
        let ins = self.program.get(self.pc)?;
        if ins.get("kind").and_then(Json::as_str) != Some("anchor") {
            return None;
        }
        if ins.get("inert").and_then(|v| match v {
            Json::Bool(b) => Some(*b),
            _ => None,
        }) == Some(true)
        {
            return None;
        }
        ins.get("label").and_then(Json::as_str).map(str::to_string)
    }

    /// Write a save document (canonical JSON string). Refuses
    /// unless the evaluator rests at a live anchor.
    pub fn save(&self) -> LvnResult<String> {
        let Some(ins) = self.program.get(self.pc) else {
            return refuse("SaveNotAtAnchor", "end of program");
        };
        if ins.get("kind").and_then(Json::as_str) != Some("anchor") {
            return refuse("SaveNotAtAnchor", format!("pc={}", self.pc));
        }
        let inert = matches!(ins.get("inert"), Some(Json::Bool(true)));
        if inert {
            return refuse("AnchorInert", "anchor inside a nosave region");
        }
        if !self.pending.is_empty() || self.waiting != Waiting::Nothing || self.ended {
            return refuse(
                "SaveNotAtAnchor",
                "staging delta pending or input outstanding",
            );
        }
        let label = ins
            .get("label")
            .and_then(Json::as_str)
            .ok_or_else(|| LvnError::new("MalformedDocument", "anchor without label"))?
            .to_string();
        let state_obj: BTreeMap<String, Json> = self
            .state
            .iter()
            .map(|(k, v)| (k.clone(), v.to_json()))
            .collect();
        let cycle_obj: BTreeMap<String, Json> = self
            .cycles
            .iter()
            .map(|(k, v)| (k.clone(), Json::Int(*v as i64)))
            .collect();
        let doc = crate::compile::obj([
            ("format", Json::Str("lvn-save/1".into())),
            ("build", Json::Str(self.build_hash.clone())),
            ("at", Json::Str(format!("{label}#anchor"))),
            ("state", Json::Obj(state_obj)),
            ("stage", self.stage.to_json()),
            (
                "variation",
                crate::compile::obj([
                    ("rng", Json::Int(self.rng.state() as i64)),
                    ("cycle", Json::Obj(cycle_obj)),
                ]),
            ),
            (
                "seen",
                Json::Arr(self.seen.iter().map(|s| Json::Str(s.clone())).collect()),
            ),
            (
                "choices",
                Json::Arr(self.choices.iter().map(|c| Json::Int(*c as i64)).collect()),
            ),
        ]);
        Ok(doc.to_canonical())
    }

    /// Restore from a save document. Refuses by name on a
    /// format or build mismatch; on refusal the evaluator is
    /// untouched.
    pub fn restore(&mut self, save_text: &str) -> LvnResult<()> {
        let doc = crate::canon::parse_document(save_text)?;
        match doc.get("format").and_then(Json::as_str) {
            Some("lvn-save/1") => {}
            other => {
                return refuse("UnsupportedFormat", format!("save format {other:?}"));
            }
        }
        let build = doc.get("build").and_then(Json::as_str).unwrap_or("");
        if build != self.build_hash {
            return refuse(
                "BuildMismatch",
                format!("save build {build} != story build {}", self.build_hash),
            );
        }
        let at = doc.get("at").and_then(Json::as_str).unwrap_or("");
        let label = at.strip_suffix("#anchor").unwrap_or(at);
        let Some(&pc) = self.labels.get(label) else {
            return refuse("UnknownLabel", label.to_string());
        };
        // Validate everything before mutating (validate ->
        // prepare -> commit).
        let mut new_state = self.state.clone();
        if let Some(saved) = doc.get("state")
            && let Json::Obj(map) = saved
        {
            for (name, value) in map {
                new_state.insert(name.clone(), Value::from_json(value)?);
            }
        }
        let new_stage = match doc.get("stage") {
            Some(stage) => Stage::from_json(stage)?,
            None => Stage::default(),
        };
        let mut rng_state = self.rng.state();
        let mut cycles = BTreeMap::new();
        if let Some(variation) = doc.get("variation") {
            if let Some(r) = variation.get("rng").and_then(Json::as_int) {
                rng_state = r as u64;
            }
            if let Some(Json::Obj(map)) = variation.get("cycle") {
                for (id, count) in map {
                    if let Some(c) = count.as_int() {
                        cycles.insert(id.clone(), c as u64);
                    }
                }
            }
        }
        let seen = match doc.get("seen").and_then(Json::as_arr) {
            Some(items) => items
                .iter()
                .filter_map(|i| i.as_str().map(str::to_string))
                .collect(),
            None => Vec::new(),
        };
        let choices = match doc.get("choices").and_then(Json::as_arr) {
            Some(items) => items
                .iter()
                .filter_map(Json::as_int)
                .map(|c| c as u64)
                .collect(),
            None => Vec::new(),
        };
        self.pc = pc;
        self.state = new_state;
        self.stage = new_stage;
        self.rng = SplitMix64::from_state(rng_state);
        self.cycles = cycles;
        self.seen = seen;
        self.choices = choices;
        self.pending.clear();
        self.pending_transition = None;
        self.call_stack.clear();
        self.waiting = Waiting::Nothing;
        self.offered.clear();
        self.ended = false;
        self.anchor_reported = false;
        Ok(())
    }

    /// Run until the next event, consuming `input` if the
    /// evaluator was waiting for one. The first call passes
    /// `Input::Advance` (ignored if nothing is waiting).
    pub fn next_event(&mut self, input: Input) -> LvnResult<Event> {
        match self.waiting {
            Waiting::Advance => {
                if input != Input::Advance {
                    return refuse("MalformedDocument", "expected Advance input");
                }
                self.waiting = Waiting::Nothing;
            }
            Waiting::Choice => match input {
                Input::Choose(index) => {
                    let Some(&target) = self.offered.get(index) else {
                        return refuse("ChoiceOutOfRange", format!("index {index}"));
                    };
                    self.choices.push(index as u64);
                    self.pc = target;
                    self.waiting = Waiting::Nothing;
                    self.offered.clear();
                }
                Input::Advance => {
                    return refuse("MalformedDocument", "expected Choose input");
                }
            },
            Waiting::Nothing => {}
        }
        if self.ended {
            return Ok(Event::Ended);
        }
        self.run_until_event()
    }

    fn run_until_event(&mut self) -> LvnResult<Event> {
        loop {
            self.steps += 1;
            if self.steps > STEP_BUDGET_MAX {
                return refuse("StepBudgetExhausted", "evaluation step budget");
            }
            let Some(ins) = self.program.get(self.pc).cloned() else {
                self.ended = true;
                return Ok(Event::Ended);
            };
            let kind = ins
                .get("kind")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            match kind.as_str() {
                "anchor" => {
                    // An anchor is a statement boundary, and a
                    // statement boundary is always a committed
                    // state (§4.1): flush any pending delta.
                    self.commit_pending();
                    if !self.anchor_reported {
                        // Rest on the anchor and report it: the
                        // host may save here. The next call steps
                        // past.
                        self.anchor_reported = true;
                        let label = ins
                            .get("label")
                            .and_then(Json::as_str)
                            .unwrap_or("")
                            .to_string();
                        return Ok(Event::Anchor { label });
                    }
                    self.anchor_reported = false;
                    self.pc += 1;
                }
                "nosave" | "saveok" => {
                    self.pc += 1;
                }
                "say" => return self.do_say(&ins),
                "menu" => return self.do_menu(&ins),
                "end" => {
                    self.ended = true;
                    return Ok(Event::Ended);
                }
                "scene" | "show" | "hide" | "play_music" | "stop_music" | "play_sound" => {
                    self.do_stage(&ins)?;
                    self.pc += 1;
                }
                "commit" => {
                    self.commit_pending();
                    self.pc += 1;
                }
                "set" => {
                    self.do_set(&ins)?;
                    self.pc += 1;
                }
                "cond_jump" => {
                    let cond = self.eval_expr(ins.get("expr"))?;
                    let target = ins.get("target").and_then(Json::as_int).unwrap_or(0) as usize;
                    self.pc = if cond == Value::Bool(true) {
                        self.pc + 1
                    } else {
                        target
                    };
                }
                "jump_to" => {
                    self.pc = ins.get("target").and_then(Json::as_int).unwrap_or(0) as usize;
                }
                "jump" | "call" => {
                    let label = ins.get("target").and_then(Json::as_str).unwrap_or("");
                    let Some(&target) = self.labels.get(label) else {
                        return refuse("UnknownLabel", label.to_string());
                    };
                    if kind == "call" {
                        if self.call_stack.len() >= CALL_STACK_MAX {
                            return refuse("CallStackOverflow", label.to_string());
                        }
                        self.call_stack.push(self.pc + 1);
                    }
                    self.pc = target;
                }
                "return" => {
                    let Some(ret) = self.call_stack.pop() else {
                        self.ended = true;
                        return Ok(Event::Ended);
                    };
                    self.pc = ret;
                }
                other => {
                    return refuse("MalformedDocument", format!("unknown instruction {other}"));
                }
            }
        }
    }

    fn do_say(&mut self, ins: &Json) -> LvnResult<Event> {
        // A say line carrying an expression stages that
        // expression change, committed with the line (§3.1).
        if let (Some(speaker), Some(expression)) = (
            ins.get("speaker").and_then(Json::as_str),
            ins.get("expression").and_then(Json::as_str),
        ) {
            let slot = self
                .stage
                .actors
                .get(speaker)
                .map(|(s, _)| s.clone())
                .unwrap_or_else(|| "center".into());
            self.pending
                .push(PendingOp::Show(speaker.into(), slot, expression.into()));
        }
        self.commit_pending();
        let stmt = ins
            .get("id")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let speaker = ins
            .get("speaker")
            .and_then(Json::as_str)
            .map(str::to_string);
        // Render against a snapshot of the variation state: a
        // refused render leaves the published state untouched.
        let rng_before = self.rng;
        let cycles_before = self.cycles.clone();
        let mut text = String::new();
        let rendered = (|| -> LvnResult<()> {
            if let Some(parts) = ins.get("parts").and_then(Json::as_arr) {
                for part in parts {
                    self.render_part(part, &mut text)?;
                }
            }
            Ok(())
        })();
        if let Err(err) = rendered {
            self.rng = rng_before;
            self.cycles = cycles_before;
            return Err(err);
        }
        self.seen.push(stmt.clone());
        self.pc += 1;
        self.waiting = Waiting::Advance;
        Ok(Event::Text {
            stmt,
            speaker,
            text,
        })
    }

    fn render_part(&mut self, part: &Json, out: &mut String) -> LvnResult<()> {
        match part.get("t").and_then(Json::as_str).unwrap_or("") {
            "plain" => {
                if let Some(s) = part.get("s").and_then(Json::as_str) {
                    out.push_str(s);
                }
            }
            "interp" => {
                let value = self.eval_expr(part.get("expr"))?;
                out.push_str(&value.render());
            }
            "cycle" => {
                let id = part.get("id").and_then(Json::as_str).unwrap_or("");
                let alts = part
                    .get("alts")
                    .and_then(Json::as_arr)
                    .map(<[Json]>::to_vec)
                    .unwrap_or_default();
                if alts.is_empty() {
                    return refuse("MalformedDocument", "cycle with no alternatives");
                }
                let counter = self.cycles.entry(id.to_string()).or_insert(0);
                let index = (*counter % alts.len() as u64) as usize;
                *counter += 1;
                if let Some(s) = alts[index].as_str() {
                    out.push_str(s);
                }
            }
            "shuffle" => {
                let alts = part
                    .get("alts")
                    .and_then(Json::as_arr)
                    .map(<[Json]>::to_vec)
                    .unwrap_or_default();
                if alts.is_empty() {
                    return refuse("MalformedDocument", "shuffle with no alternatives");
                }
                let index = self.rng.next_index(alts.len());
                if let Some(s) = alts[index].as_str() {
                    out.push_str(s);
                }
            }
            "ruby" => {
                if let Some(body) = part.get("body").and_then(Json::as_arr) {
                    for inner in body {
                        self.render_part(inner, out)?;
                    }
                }
            }
            // wait / nw / page are presentation marks: they do
            // not change the rendered text.
            "wait" | "nw" | "page" => {}
            other => {
                return refuse("MalformedDocument", format!("unknown text part {other}"));
            }
        }
        Ok(())
    }

    fn do_menu(&mut self, ins: &Json) -> LvnResult<Event> {
        self.commit_pending();
        let stmt = ins
            .get("id")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let mut options = Vec::new();
        let mut targets = Vec::new();
        if let Some(opts) = ins.get("options").and_then(Json::as_arr) {
            for opt in opts {
                let offered = match opt.get("cond") {
                    None | Some(Json::Null) => true,
                    Some(expr) => self.eval_expr(Some(expr))? == Value::Bool(true),
                };
                if offered {
                    options.push(
                        opt.get("text")
                            .and_then(Json::as_str)
                            .unwrap_or("")
                            .to_string(),
                    );
                    targets.push(opt.get("target").and_then(Json::as_int).unwrap_or(0) as usize);
                }
            }
        }
        if options.is_empty() {
            return refuse("EmptyMenu", stmt);
        }
        self.seen.push(stmt.clone());
        self.offered = targets;
        self.waiting = Waiting::Choice;
        // pc stays on the menu until a choice is taken.
        Ok(Event::Choices { stmt, options })
    }

    fn do_stage(&mut self, ins: &Json) -> LvnResult<()> {
        let kind = ins.get("kind").and_then(Json::as_str).unwrap_or("");
        match kind {
            "scene" => {
                let bg = ins
                    .get("bg")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string();
                self.pending.push(PendingOp::Scene(bg));
            }
            "show" => {
                let actor = ins.get("actor").and_then(Json::as_str).unwrap_or("");
                let expr = ins.get("expression").and_then(Json::as_str).unwrap_or("");
                let slot = ins
                    .get("slot")
                    .and_then(Json::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        self.stage
                            .actors
                            .get(actor)
                            .map(|(s, _)| s.clone())
                            .unwrap_or_else(|| "center".into())
                    });
                self.pending
                    .push(PendingOp::Show(actor.into(), slot, expr.into()));
            }
            "hide" => {
                let actor = ins.get("actor").and_then(Json::as_str).unwrap_or("");
                self.pending.push(PendingOp::Hide(actor.into()));
            }
            "play_music" => {
                let asset = ins.get("asset").and_then(Json::as_str).unwrap_or("");
                self.pending.push(PendingOp::Music(Some(asset.into())));
            }
            "stop_music" => {
                self.pending.push(PendingOp::Music(None));
            }
            "play_sound" => {
                let asset = ins.get("asset").and_then(Json::as_str).unwrap_or("");
                let channel = ins.get("channel").and_then(Json::as_int).unwrap_or(0);
                self.pending.push(PendingOp::Sound(channel, asset.into()));
            }
            _ => {}
        }
        if let Some(trans) = ins.get("with")
            && !matches!(trans, Json::Null)
        {
            let name = trans
                .get("name")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(existing) = &self.pending_transition {
                if *existing != name {
                    return refuse("ConflictingTransition", format!("{existing} vs {name}"));
                }
            } else {
                self.pending_transition = Some(name);
            }
        }
        Ok(())
    }

    fn commit_pending(&mut self) {
        for op in std::mem::take(&mut self.pending) {
            match op {
                PendingOp::Scene(bg) => self.stage.background = Some(bg),
                PendingOp::Show(actor, slot, expr) => {
                    // One actor per slot: evict any other actor
                    // holding this slot.
                    self.stage.actors.retain(|_, (s, _)| *s != slot);
                    self.stage.actors.insert(actor, (slot, expr));
                }
                PendingOp::Hide(actor) => {
                    self.stage.actors.remove(&actor);
                }
                PendingOp::Music(asset) => self.stage.music = asset,
                PendingOp::Sound(channel, asset) => {
                    self.stage.sounds.insert(channel, asset);
                }
            }
        }
        self.pending_transition = None;
    }

    fn do_set(&mut self, ins: &Json) -> LvnResult<()> {
        let var = ins.get("var").and_then(Json::as_str).unwrap_or("");
        let value = self.eval_expr(ins.get("expr"))?;
        if var.starts_with("sf.") {
            self.sf_state.insert(var.to_string(), value);
        } else {
            self.state.insert(var.to_string(), value);
        }
        Ok(())
    }

    fn eval_expr(&self, expr: Option<&Json>) -> LvnResult<Value> {
        let expr = expr.ok_or_else(|| LvnError::new("MalformedDocument", "missing expr"))?;
        self.eval_expr_at(expr, 0)
    }

    fn eval_expr_at(&self, expr: &Json, depth: usize) -> LvnResult<Value> {
        if depth > crate::parse::EXPR_DEPTH_MAX {
            return refuse("NestingTooDeep", "expression depth in frozen doc");
        }
        match expr.get("op").and_then(Json::as_str).unwrap_or("") {
            "lit" => Value::from_json(expr.get("value").unwrap_or(&Json::Null)),
            "var" => {
                let name = expr.get("name").and_then(Json::as_str).unwrap_or("");
                self.state
                    .get(name)
                    .or_else(|| self.sf_state.get(name))
                    .cloned()
                    .ok_or_else(|| LvnError::new("UndeclaredVariable", name.to_string()))
            }
            "not" => {
                match self.eval_expr_at(expr.get("inner").unwrap_or(&Json::Null), depth + 1)? {
                    Value::Bool(b) => Ok(Value::Bool(!b)),
                    _ => refuse("TypeMismatch", "not on non-bool"),
                }
            }
            "neg" => {
                match self.eval_expr_at(expr.get("inner").unwrap_or(&Json::Null), depth + 1)? {
                    Value::Int(v) => {
                        Ok(Value::Int(v.checked_neg().ok_or_else(|| {
                            LvnError::new("ArithmeticOverflow", "negation")
                        })?))
                    }
                    Value::Float(v) => Ok(Value::Float(-v)),
                    _ => refuse("TypeMismatch", "negation of non-number"),
                }
            }
            "bin" => self.eval_bin(expr, depth),
            "call" => self.eval_builtin(expr, depth),
            other => refuse("MalformedDocument", format!("expr op {other}")),
        }
    }

    fn eval_bin(&self, expr: &Json, depth: usize) -> LvnResult<Value> {
        let op = expr.get("binop").and_then(Json::as_str).unwrap_or("");
        if op == "and" || op == "or" {
            let lhs = self.eval_expr_at(expr.get("lhs").unwrap_or(&Json::Null), depth + 1)?;
            let Value::Bool(a) = lhs else {
                return refuse("TypeMismatch", "boolean op on non-bool");
            };
            if (op == "and" && !a) || (op == "or" && a) {
                return Ok(Value::Bool(a));
            }
            return self.eval_expr_at(expr.get("rhs").unwrap_or(&Json::Null), depth + 1);
        }
        let lhs = self.eval_expr_at(expr.get("lhs").unwrap_or(&Json::Null), depth + 1)?;
        let rhs = self.eval_expr_at(expr.get("rhs").unwrap_or(&Json::Null), depth + 1)?;
        match (op, &lhs, &rhs) {
            ("==", _, _) => Ok(Value::Bool(lhs == rhs)),
            ("!=", _, _) => Ok(Value::Bool(lhs != rhs)),
            ("<", Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a < b)),
            ("<=", Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a <= b)),
            (">", Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a > b)),
            (">=", Value::Int(a), Value::Int(b)) => Ok(Value::Bool(a >= b)),
            ("<", Value::Float(a), Value::Float(b)) => Ok(Value::Bool(a < b)),
            ("<=", Value::Float(a), Value::Float(b)) => Ok(Value::Bool(a <= b)),
            (">", Value::Float(a), Value::Float(b)) => Ok(Value::Bool(a > b)),
            (">=", Value::Float(a), Value::Float(b)) => Ok(Value::Bool(a >= b)),
            ("+", Value::Int(a), Value::Int(b)) => checked_int(a.checked_add(*b), "+"),
            ("-", Value::Int(a), Value::Int(b)) => checked_int(a.checked_sub(*b), "-"),
            ("*", Value::Int(a), Value::Int(b)) => checked_int(a.checked_mul(*b), "*"),
            ("/", Value::Int(a), Value::Int(b)) => {
                if *b == 0 {
                    return refuse("DivisionByZero", "int division");
                }
                checked_int(a.checked_div(*b), "/")
            }
            ("%", Value::Int(a), Value::Int(b)) => {
                if *b == 0 {
                    return refuse("DivisionByZero", "int modulo");
                }
                checked_int(a.checked_rem(*b), "%")
            }
            ("+", Value::Float(a), Value::Float(b)) => checked_float(a + b),
            ("-", Value::Float(a), Value::Float(b)) => checked_float(a - b),
            ("*", Value::Float(a), Value::Float(b)) => checked_float(a * b),
            ("/", Value::Float(a), Value::Float(b)) => {
                if *b == 0.0 {
                    return refuse("DivisionByZero", "float division");
                }
                checked_float(a / b)
            }
            ("%", Value::Float(a), Value::Float(b)) => {
                if *b == 0.0 {
                    return refuse("DivisionByZero", "float modulo");
                }
                checked_float(a % b)
            }
            ("+", Value::Str(a), Value::Str(b)) => Ok(Value::Str(format!("{a}{b}"))),
            _ => refuse("TypeMismatch", format!("binary {op}")),
        }
    }

    fn eval_builtin(&self, expr: &Json, depth: usize) -> LvnResult<Value> {
        let name = expr.get("name").and_then(Json::as_str).unwrap_or("");
        let args = expr
            .get("args")
            .and_then(Json::as_arr)
            .map(<[Json]>::to_vec)
            .unwrap_or_default();
        let mut values = Vec::new();
        for arg in &args {
            values.push(self.eval_expr_at(arg, depth + 1)?);
        }
        match (name, values.as_slice()) {
            ("len", [Value::Str(s)]) => Ok(Value::Int(s.chars().count() as i64)),
            ("min", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int((*a).min(*b))),
            ("max", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int((*a).max(*b))),
            ("min", [Value::Float(a), Value::Float(b)]) => Ok(Value::Float(a.min(*b))),
            ("max", [Value::Float(a), Value::Float(b)]) => Ok(Value::Float(a.max(*b))),
            ("clamp", [Value::Int(v), Value::Int(lo), Value::Int(hi)]) => {
                Ok(Value::Int((*v).clamp(*lo, *hi)))
            }
            ("clamp", [Value::Float(v), Value::Float(lo), Value::Float(hi)]) => {
                Ok(Value::Float(v.clamp(*lo, *hi)))
            }
            _ => refuse("TypeMismatch", format!("builtin {name}")),
        }
    }
}

fn checked_int(value: Option<i64>, op: &str) -> LvnResult<Value> {
    match value {
        Some(v) => Ok(Value::Int(v)),
        None => refuse("ArithmeticOverflow", format!("int {op}")),
    }
}

fn checked_float(value: f64) -> LvnResult<Value> {
    if value.is_finite() {
        Ok(Value::Float(value))
    } else {
        refuse("NonFiniteFloat", "float operation produced non-finite")
    }
}

/// Verify a frozen document's canonical bytes hash to the
/// build hash claimed for it (used by hosts that load frozen
/// bytes from disk rather than compiling in-process).
pub fn verify_build_bytes(bytes: &str) -> LvnResult<String> {
    let doc = crate::canon::parse_document(bytes)?;
    match doc.get("format").and_then(Json::as_str) {
        Some("lvn-script/1") => {}
        other => {
            return refuse("UnsupportedFormat", format!("frozen doc format {other:?}"));
        }
    }
    if doc.to_canonical() != bytes {
        return refuse("MalformedDocument", "document is not in canonical form");
    }
    Ok(sha256_hex(bytes.as_bytes()))
}
