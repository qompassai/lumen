//! The reference compiler: a parsed project to the frozen
//! story document (spec §5). Validates declarations, types,
//! flow-condition sharing, fall-through, and gather rejoins;
//! desugars gathers to synthetic labels; flattens blocks to a
//! single instruction list; emits canonical JSON whose SHA-256
//! is the build identity every save binds to.

use crate::canon::Json;
use crate::error::{LvnResult, refuse};
use crate::parse::{
    Actor, BinOp, Decl, Expr, Literal, Project, Stmt, TextPart, Transition, TypeName,
    body_transfers,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The frozen specification text, embedded so the canon pin
/// is verifiable from the crate alone.
pub const SPEC_TEXT: &str = include_str!("../SPEC.md");

/// SHA-256 of the frozen `lvn-script/1` specification — the
/// canon pin the compiler stamps into every frozen document.
pub const SPEC_SHA256: &str = "ee79183a8ac5b5e85bf401e36a26b6fcebafd403824b5a536bfec2597e8deb0d";

/// Built-in transition names (spec §6.3).
pub const BUILTIN_TRANSITIONS: [&str; 4] = ["dissolve", "fade", "movein", "none"];

/// A compiled, frozen story build.
#[derive(Debug, Clone)]
pub struct FrozenDoc {
    /// The frozen document as a canonical JSON value.
    pub doc: Json,
    /// The canonical bytes of the document.
    pub bytes: String,
    /// SHA-256 over the canonical bytes — the build identity.
    pub build_hash: String,
}

/// SHA-256 of a byte string, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Compile a parsed project into a frozen document.
pub fn compile(project: &Project) -> LvnResult<FrozenDoc> {
    let mut compiler = Compiler::new(project);
    compiler.validate_decls()?;
    let program = compiler.flatten()?;
    let doc = compiler.frozen_document(&program);
    let bytes = doc.to_canonical();
    let build_hash = sha256_hex(bytes.as_bytes());
    Ok(FrozenDoc {
        doc,
        bytes,
        build_hash,
    })
}

struct Compiler<'a> {
    project: &'a Project,
    decls: BTreeMap<String, &'a Decl>,
    actors: BTreeMap<String, &'a Actor>,
    labels: BTreeSet<String>,
    anchors: Vec<(String, String, bool)>, // (label, heading, inert)
    block_starts: Vec<(String, usize)>,   // (label, first instruction index)
}

impl<'a> Compiler<'a> {
    fn new(project: &'a Project) -> Self {
        let decls = project.decls.iter().map(|d| (d.name.clone(), d)).collect();
        let actors = project.actors.iter().map(|a| (a.id.clone(), a)).collect();
        let labels = project.blocks.iter().map(|b| b.label.clone()).collect();
        Compiler {
            project,
            decls,
            actors,
            labels,
            anchors: Vec::new(),
            block_starts: Vec::new(),
        }
    }

    fn validate_decls(&self) -> LvnResult<()> {
        let mut seen = BTreeSet::new();
        for decl in &self.project.decls {
            if !seen.insert(decl.name.clone()) {
                return refuse(
                    "MalformedDocument",
                    format!("duplicate variable {}", decl.name),
                );
            }
        }
        let mut labels = BTreeSet::new();
        for block in &self.project.blocks {
            if !labels.insert(block.label.clone()) {
                return refuse("DuplicateLabel", block.label.clone());
            }
        }
        let mut actors = BTreeSet::new();
        for actor in &self.project.actors {
            if !actors.insert(actor.id.clone()) {
                return refuse("MalformedDocument", format!("duplicate actor {}", actor.id));
            }
        }
        Ok(())
    }

    fn var_type(&self, name: &str) -> LvnResult<TypeName> {
        match self.decls.get(name) {
            Some(decl) => Ok(decl.ty),
            None => refuse("UndeclaredVariable", name.to_string()),
        }
    }

    /// Type-check an expression; returns its type.
    fn check_expr(&self, expr: &Expr, flow: bool) -> LvnResult<TypeName> {
        match expr {
            Expr::Lit(lit) => Ok(lit.type_name()),
            Expr::Var(name) => {
                let ty = self.var_type(name)?;
                if flow {
                    let decl = self.decls[name];
                    if !decl.shared {
                        return refuse("NonSharedFlowCondition", name.clone());
                    }
                }
                Ok(ty)
            }
            Expr::Not(inner) => {
                if self.check_expr(inner, flow)? != TypeName::Bool {
                    return refuse("TypeMismatch", "'not' needs a bool operand");
                }
                Ok(TypeName::Bool)
            }
            Expr::Neg(inner) => {
                let ty = self.check_expr(inner, flow)?;
                if matches!(ty, TypeName::Int | TypeName::Float) {
                    Ok(ty)
                } else {
                    refuse("TypeMismatch", "unary '-' needs a number")
                }
            }
            Expr::Bin(lhs, op, rhs) => self.check_bin(lhs, *op, rhs, flow),
            Expr::Call(name, args) => self.check_builtin(name, args, flow),
        }
    }

    fn check_bin(&self, lhs: &Expr, op: BinOp, rhs: &Expr, flow: bool) -> LvnResult<TypeName> {
        let lt = self.check_expr(lhs, flow)?;
        let rt = self.check_expr(rhs, flow)?;
        match op {
            BinOp::And | BinOp::Or => {
                if lt == TypeName::Bool && rt == TypeName::Bool {
                    Ok(TypeName::Bool)
                } else {
                    refuse("TypeMismatch", "boolean operator on non-bool")
                }
            }
            BinOp::Eq | BinOp::Ne => {
                if lt == rt {
                    Ok(TypeName::Bool)
                } else {
                    refuse("TypeMismatch", "equality on differing types")
                }
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if lt == rt && matches!(lt, TypeName::Int | TypeName::Float | TypeName::Str) {
                    Ok(TypeName::Bool)
                } else {
                    refuse("TypeMismatch", "comparison on mismatched types")
                }
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                if lt == TypeName::Int && rt == TypeName::Int {
                    Ok(TypeName::Int)
                } else if lt == TypeName::Float && rt == TypeName::Float {
                    Ok(TypeName::Float)
                } else if op == BinOp::Add && lt == TypeName::Str && rt == TypeName::Str {
                    Ok(TypeName::Str)
                } else {
                    refuse("TypeMismatch", "arithmetic on mismatched types")
                }
            }
        }
    }

    fn check_builtin(&self, name: &str, args: &[Expr], flow: bool) -> LvnResult<TypeName> {
        let types: Vec<TypeName> = args
            .iter()
            .map(|a| self.check_expr(a, flow))
            .collect::<LvnResult<_>>()?;
        match (name, types.len()) {
            ("len", 1) if types[0] == TypeName::Str => Ok(TypeName::Int),
            ("min" | "max", 2)
                if types[0] == types[1] && matches!(types[0], TypeName::Int | TypeName::Float) =>
            {
                Ok(types[0])
            }
            ("clamp", 3)
                if types.iter().all(|t| *t == types[0])
                    && matches!(types[0], TypeName::Int | TypeName::Float) =>
            {
                Ok(types[0])
            }
            _ => refuse("TypeMismatch", format!("builtin {name} argument shape")),
        }
    }

    fn check_transition(&self, trans: &Transition) -> LvnResult<()> {
        if BUILTIN_TRANSITIONS.contains(&trans.name.as_str()) {
            return Ok(());
        }
        if self
            .project
            .transition_aliases
            .iter()
            .any(|(n, _, _)| n == &trans.name)
        {
            return Ok(());
        }
        refuse(
            "MalformedDocument",
            format!("unknown transition '{}'", trans.name),
        )
    }

    /// Flatten all blocks into one instruction list. Also
    /// performs every statement-level validation.
    fn flatten(&mut self) -> LvnResult<Vec<Json>> {
        let mut out: Vec<Json> = Vec::new();
        let mut inert_region = false;
        for block in &self.project.blocks {
            // The anchor sits at the block's first statement, so
            // its inertness is the region state at the label
            // line — what earlier blocks left behind.
            self.block_starts.push((block.label.clone(), out.len()));
            if let Some(heading) = &block.heading {
                self.anchors
                    .push((block.label.clone(), heading.clone(), inert_region));
                out.push(instr(
                    &format!("{}#anchor", block.label),
                    "anchor",
                    [
                        ("heading", Json::Str(heading.clone())),
                        ("inert", Json::Bool(inert_region)),
                        ("label", Json::Str(block.label.clone())),
                    ],
                ));
            }
            let mut flattener = Flattener {
                compiler: self,
                out: &mut out,
                label: block.label.clone(),
                stmt_is_last: false,
            };
            flattener.flatten_stmts(&block.statements, "", 0)?;
            inert_region = region_after(&block.statements, inert_region);
            // Fall-through is checked after flattening so a
            // menu-last block with a fall-through branch
            // reports GatherWithoutRejoin (raised during
            // flattening) rather than the blunter
            // FallThroughBlock.
            if !body_transfers(&block.statements) {
                return refuse("FallThroughBlock", block.label.clone());
            }
        }
        Ok(out)
    }

    fn frozen_document(&self, program: &[Json]) -> Json {
        let mut lumen = BTreeMap::new();
        lumen.insert("spec".into(), Json::Str(SPEC_SHA256.into()));
        lumen.insert(
            "title".into(),
            match &self.project.title {
                Some(t) => Json::Str(t.clone()),
                None => Json::Null,
            },
        );
        lumen.insert("seed".into(), Json::Int(self.project.seed as i64));
        lumen.insert("state".into(), self.state_json());
        lumen.insert("actors".into(), self.actors_json());
        lumen.insert("transitions".into(), self.transitions_json());
        lumen.insert("styles".into(), self.styles_json());
        lumen.insert("anchors".into(), self.anchors_json());
        lumen.insert(
            "blocks".into(),
            Json::Arr(
                self.block_starts
                    .iter()
                    .map(|(label, start)| {
                        obj([
                            ("label", Json::Str(label.clone())),
                            ("start", Json::Int(*start as i64)),
                        ])
                    })
                    .collect(),
            ),
        );
        lumen.insert("program".into(), Json::Arr(program.to_vec()));
        let mut root = BTreeMap::new();
        root.insert("format".into(), Json::Str("lvn-script/1".into()));
        root.insert("inkVersion".into(), Json::Int(21));
        root.insert("listDefs".into(), Json::Obj(BTreeMap::new()));
        root.insert("lumen".into(), Json::Obj(lumen));
        root.insert("root".into(), self.ink_projection(program));
        Json::Obj(root)
    }

    fn state_json(&self) -> Json {
        let arr = self
            .project
            .decls
            .iter()
            .map(|d| {
                obj([
                    ("name", Json::Str(d.name.clone())),
                    ("type", Json::Str(type_name_str(d.ty).into())),
                    ("default", literal_json(&d.default)),
                    ("shared", Json::Bool(d.shared)),
                ])
            })
            .collect();
        Json::Arr(arr)
    }

    fn actors_json(&self) -> Json {
        let arr = self
            .project
            .actors
            .iter()
            .map(|a| {
                obj([
                    ("id", Json::Str(a.id.clone())),
                    (
                        "expressions",
                        Json::Arr(a.expressions.iter().map(|e| Json::Str(e.clone())).collect()),
                    ),
                    (
                        "color",
                        match &a.color {
                            Some(c) => Json::Str(c.clone()),
                            None => Json::Null,
                        },
                    ),
                ])
            })
            .collect();
        Json::Arr(arr)
    }

    fn transitions_json(&self) -> Json {
        let arr = self
            .project
            .transition_aliases
            .iter()
            .map(|(name, base, dur)| {
                obj([
                    ("name", Json::Str(name.clone())),
                    ("base", Json::Str(base.clone())),
                    ("duration_ms", Json::Int(*dur)),
                ])
            })
            .collect();
        Json::Arr(arr)
    }

    fn styles_json(&self) -> Json {
        let arr = self
            .project
            .styles
            .iter()
            .map(|(name, pairs)| {
                let pair_arr = pairs
                    .iter()
                    .map(|(k, v)| Json::Arr(vec![Json::Str(k.clone()), Json::Str(v.clone())]))
                    .collect();
                obj([
                    ("name", Json::Str(name.clone())),
                    ("pairs", Json::Arr(pair_arr)),
                ])
            })
            .collect();
        Json::Arr(arr)
    }

    fn anchors_json(&self) -> Json {
        let arr = self
            .anchors
            .iter()
            .map(|(label, heading, inert)| {
                obj([
                    ("label", Json::Str(label.clone())),
                    ("heading", Json::Str(heading.clone())),
                    ("inert", Json::Bool(*inert)),
                ])
            })
            .collect();
        Json::Arr(arr)
    }

    /// The ink projection profile: a flow-core sketch of the
    /// program — say text as content strings, pace and identity
    /// as tags, jumps as diverts, menus as choice points. The
    /// `lumen` object is the semantic whole; this is the
    /// interchange view (spec §5.2).
    fn ink_projection(&self, program: &[Json]) -> Json {
        let mut knots = BTreeMap::new();
        let mut current: Vec<Json> = Vec::new();
        let mut current_label = String::new();
        for ins in program {
            let kind = ins.get("kind").and_then(Json::as_str).unwrap_or("");
            match kind {
                "anchor" => {
                    if !current_label.is_empty() {
                        knots.insert(
                            current_label.clone(),
                            Json::Arr(std::mem::take(&mut current)),
                        );
                    }
                    current_label = ins
                        .get("label")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string();
                }
                "say" => {
                    let text = say_plain_text(ins);
                    current.push(Json::Str(text));
                    let id = ins.get("id").and_then(Json::as_str).unwrap_or("");
                    current.push(Json::Str(format!("# {id}")));
                }
                "jump" => {
                    let target = ins.get("target").and_then(Json::as_str).unwrap_or("");
                    current.push(obj([("->", Json::Str(target.into()))]));
                }
                "menu" => {
                    if let Some(options) = ins.get("options") {
                        current.push(Json::Arr(vec![
                            Json::Str("choicepoint".into()),
                            options.clone(),
                        ]));
                    }
                }
                _ => {}
            }
        }
        if !current_label.is_empty() {
            knots.insert(current_label, Json::Arr(current));
        }
        Json::Arr(vec![Json::Obj(knots)])
    }
}

fn region_after(statements: &[Stmt], mut inert: bool) -> bool {
    for stmt in statements {
        match stmt {
            Stmt::Nosave => inert = true,
            Stmt::Saveok => inert = false,
            _ => {}
        }
    }
    inert
}

fn say_plain_text(ins: &Json) -> String {
    let mut out = String::new();
    if let Some(parts) = ins.get("parts").and_then(Json::as_arr) {
        for part in parts {
            if part.get("t").and_then(Json::as_str) == Some("plain")
                && let Some(s) = part.get("s").and_then(Json::as_str)
            {
                out.push_str(s);
            }
        }
    }
    out
}

/// Build a JSON object from key/value pairs.
pub fn obj<const N: usize>(pairs: [(&str, Json); N]) -> Json {
    Json::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn instr(id: &str, kind: &str, fields: [(&str, Json); 3]) -> Json {
    let mut map = BTreeMap::new();
    map.insert("id".into(), Json::Str(id.into()));
    map.insert("kind".into(), Json::Str(kind.into()));
    for (k, v) in fields {
        map.insert(k.into(), v);
    }
    Json::Obj(map)
}

fn type_name_str(ty: TypeName) -> &'static str {
    match ty {
        TypeName::Int => "int",
        TypeName::Float => "float",
        TypeName::Str => "string",
        TypeName::Bool => "bool",
    }
}

fn literal_json(lit: &Literal) -> Json {
    match lit {
        Literal::Int(v) => Json::Int(*v),
        Literal::Float(v) => Json::Float(*v),
        Literal::Str(s) => Json::Str(s.clone()),
        Literal::Bool(b) => Json::Bool(*b),
    }
}

fn expr_json(expr: &Expr) -> Json {
    match expr {
        Expr::Lit(lit) => obj([
            ("op", Json::Str("lit".into())),
            ("value", literal_json(lit)),
        ]),
        Expr::Var(name) => obj([
            ("op", Json::Str("var".into())),
            ("name", Json::Str(name.clone())),
        ]),
        Expr::Bin(lhs, op, rhs) => obj([
            ("op", Json::Str("bin".into())),
            ("binop", Json::Str(binop_str(*op).into())),
            ("lhs", expr_json(lhs)),
            ("rhs", expr_json(rhs)),
        ]),
        Expr::Not(inner) => obj([("op", Json::Str("not".into())), ("inner", expr_json(inner))]),
        Expr::Neg(inner) => obj([("op", Json::Str("neg".into())), ("inner", expr_json(inner))]),
        Expr::Call(name, args) => obj([
            ("op", Json::Str("call".into())),
            ("name", Json::Str((*name).into())),
            ("args", Json::Arr(args.iter().map(expr_json).collect())),
        ]),
    }
}

fn binop_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Mod => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "and",
        BinOp::Or => "or",
    }
}

fn transition_json(trans: &Transition) -> Json {
    obj([
        ("name", Json::Str(trans.name.clone())),
        (
            "duration_ms",
            match trans.duration_ms {
                Some(d) => Json::Int(d),
                None => Json::Null,
            },
        ),
    ])
}

fn opt_transition_json(trans: &Option<Transition>) -> Json {
    match trans {
        Some(t) => transition_json(t),
        None => Json::Null,
    }
}

fn parts_json(parts: &[TextPart], stmt_id: &str) -> LvnResult<Json> {
    let mut out = Vec::new();
    let mut variation_ordinal = 0usize;
    for part in parts {
        out.push(part_json(part, stmt_id, &mut variation_ordinal)?);
    }
    Ok(Json::Arr(out))
}

fn part_json(part: &TextPart, stmt_id: &str, variation_ordinal: &mut usize) -> LvnResult<Json> {
    Ok(match part {
        TextPart::Plain(s) => obj([
            ("t", Json::Str("plain".into())),
            ("s", Json::Str(s.replace(crate::parse::ESCAPED_BRACE, "{"))),
        ]),
        TextPart::Wait(ms) => obj([
            ("t", Json::Str("wait".into())),
            (
                "ms",
                match ms {
                    Some(v) => Json::Int(*v),
                    None => Json::Null,
                },
            ),
        ]),
        TextPart::NoWait => obj([("t", Json::Str("nw".into()))]),
        TextPart::Page => obj([("t", Json::Str("page".into()))]),
        TextPart::Ruby(reading, body) => obj([
            ("t", Json::Str("ruby".into())),
            ("r", Json::Str(reading.clone())),
            ("body", parts_json(body, stmt_id)?),
        ]),
        TextPart::Interp(expr) => {
            obj([("t", Json::Str("interp".into())), ("expr", expr_json(expr))])
        }
        TextPart::Cycle(alts) => {
            let id = format!("{stmt_id}%{variation_ordinal}");
            *variation_ordinal += 1;
            obj([
                ("t", Json::Str("cycle".into())),
                ("id", Json::Str(id)),
                (
                    "alts",
                    Json::Arr(alts.iter().map(|a| Json::Str(a.clone())).collect()),
                ),
            ])
        }
        TextPart::Shuffle(alts) => {
            let id = format!("{stmt_id}%{variation_ordinal}");
            *variation_ordinal += 1;
            obj([
                ("t", Json::Str("shuffle".into())),
                ("id", Json::Str(id)),
                (
                    "alts",
                    Json::Arr(alts.iter().map(|a| Json::Str(a.clone())).collect()),
                ),
            ])
        }
    })
}

struct Flattener<'c, 'a> {
    compiler: &'c mut Compiler<'a>,
    out: &'c mut Vec<Json>,
    label: String,
    stmt_is_last: bool,
}

impl Flattener<'_, '_> {
    fn flatten_stmts(&mut self, stmts: &[Stmt], prefix: &str, depth: usize) -> LvnResult<()> {
        if depth > crate::parse::NESTING_MAX {
            return refuse("NestingTooDeep", "statement nesting exceeds bound");
        }
        for (ordinal, stmt) in stmts.iter().enumerate() {
            let id = if prefix.is_empty() {
                format!("{}#{}", self.label, ordinal)
            } else {
                let sub = format!("{prefix}{ordinal}");
                format!("{}#{}", self.label, sub)
            };
            self.stmt_is_last = ordinal + 1 == stmts.len();
            self.flatten_stmt(stmt, &id, depth)?;
        }
        Ok(())
    }

    fn push(&mut self, value: Json) {
        self.out.push(value);
    }

    fn simple(&mut self, id: &str, kind: &str, fields: Vec<(&str, Json)>) {
        let mut map = BTreeMap::new();
        map.insert("id".into(), Json::Str(id.into()));
        map.insert("kind".into(), Json::Str(kind.into()));
        for (k, v) in fields {
            map.insert(k.into(), v);
        }
        self.push(Json::Obj(map));
    }

    fn flatten_stmt(&mut self, stmt: &Stmt, id: &str, depth: usize) -> LvnResult<()> {
        match stmt {
            Stmt::Say {
                speaker,
                expression,
                parts,
            } => {
                if let Some(speaker) = speaker {
                    let Some(actor_decl) = self.compiler.actors.get(speaker) else {
                        return refuse("UndeclaredActor", speaker.clone());
                    };
                    if let Some(expression) = expression
                        && !actor_decl.expressions.iter().any(|e| e == expression)
                    {
                        return refuse("UndeclaredExpression", format!("{speaker}/{expression}"));
                    }
                }
                for part in parts {
                    self.check_text_part(part)?;
                }
                self.simple(
                    id,
                    "say",
                    vec![
                        (
                            "speaker",
                            match speaker {
                                Some(s) => Json::Str(s.clone()),
                                None => Json::Null,
                            },
                        ),
                        (
                            "expression",
                            match expression {
                                Some(e) => Json::Str(e.clone()),
                                None => Json::Null,
                            },
                        ),
                        ("parts", parts_json(parts, id)?),
                    ],
                );
            }
            Stmt::Scene { bg, with } => {
                if let Some(t) = with {
                    self.compiler.check_transition(t)?;
                }
                self.simple(
                    id,
                    "scene",
                    vec![
                        ("bg", Json::Str(bg.clone())),
                        ("with", opt_transition_json(with)),
                    ],
                );
            }
            Stmt::Show {
                actor,
                expression,
                slot,
                with,
            } => {
                let Some(actor_decl) = self.compiler.actors.get(actor) else {
                    return refuse("UndeclaredActor", actor.clone());
                };
                if !actor_decl.expressions.iter().any(|e| e == expression) {
                    return refuse("UndeclaredExpression", format!("{actor}/{expression}"));
                }
                if let Some(t) = with {
                    self.compiler.check_transition(t)?;
                }
                self.simple(
                    id,
                    "show",
                    vec![
                        ("actor", Json::Str(actor.clone())),
                        ("expression", Json::Str(expression.clone())),
                        (
                            "slot",
                            match slot {
                                Some(s) => Json::Str(s.clone()),
                                None => Json::Null,
                            },
                        ),
                        ("with", opt_transition_json(with)),
                    ],
                );
            }
            Stmt::Hide { actor, with } => {
                if !self.compiler.actors.contains_key(actor) {
                    return refuse("UndeclaredActor", actor.clone());
                }
                if let Some(t) = with {
                    self.compiler.check_transition(t)?;
                }
                self.simple(
                    id,
                    "hide",
                    vec![
                        ("actor", Json::Str(actor.clone())),
                        ("with", opt_transition_json(with)),
                    ],
                );
            }
            Stmt::PlayMusic { asset, fade_ms } => {
                self.simple(
                    id,
                    "play_music",
                    vec![
                        ("asset", Json::Str(asset.clone())),
                        ("fade_ms", opt_int(*fade_ms)),
                    ],
                );
            }
            Stmt::StopMusic { fade_ms } => {
                self.simple(id, "stop_music", vec![("fade_ms", opt_int(*fade_ms))]);
            }
            Stmt::PlaySound {
                asset,
                channel,
                fade_ms,
            } => {
                self.simple(
                    id,
                    "play_sound",
                    vec![
                        ("asset", Json::Str(asset.clone())),
                        ("channel", Json::Int(*channel)),
                        ("fade_ms", opt_int(*fade_ms)),
                    ],
                );
            }
            Stmt::Set { var, expr } => {
                if var.starts_with("tf.") {
                    return refuse("TypeMismatch", format!("set targets transient {var}"));
                }
                let target_ty = self.compiler.var_type(var)?;
                let value_ty = self.compiler.check_expr(expr, false)?;
                if target_ty != value_ty {
                    return refuse("TypeMismatch", format!("set {var}"));
                }
                self.simple(
                    id,
                    "set",
                    vec![("var", Json::Str(var.clone())), ("expr", expr_json(expr))],
                );
            }
            Stmt::If { cond, then, els } => {
                if self.compiler.check_expr(cond, true)? != TypeName::Bool {
                    return refuse("TypeMismatch", "if condition is not bool");
                }
                // Layout: cond_jump -> else_start; then-body;
                // jump -> after; else-body; (fall through).
                let cond_pos = self.out.len();
                self.push(Json::Null); // patched below
                let then_prefix = format!("{}.", id_path(id));
                self.flatten_nested(then, &then_prefix, depth)?;
                let jump_pos = self.out.len();
                self.push(Json::Null);
                let else_start = self.out.len();
                let else_prefix = format!("{}.", id_path(id));
                self.flatten_nested(els, &else_prefix, depth)?;
                let after = self.out.len();
                self.out[cond_pos] = self.simple_owned(
                    id,
                    "cond_jump",
                    vec![
                        ("expr", expr_json(cond)),
                        ("target", Json::Int(else_start as i64)),
                    ],
                );
                self.out[jump_pos] = self.simple_owned(
                    &format!("{id}.join"),
                    "jump_to",
                    vec![("target", Json::Int(after as i64))],
                );
            }
            Stmt::Menu { choices } => self.flatten_menu(id, choices, depth)?,
            Stmt::Jump(target) => {
                if !self.compiler.labels.contains(target) {
                    return refuse("UnknownLabel", target.clone());
                }
                self.simple(id, "jump", vec![("target", Json::Str(target.clone()))]);
            }
            Stmt::Call(target) => {
                if !self.compiler.labels.contains(target) {
                    return refuse("UnknownLabel", target.clone());
                }
                self.simple(id, "call", vec![("target", Json::Str(target.clone()))]);
            }
            Stmt::Return => self.simple(id, "return", vec![]),
            Stmt::Commit => self.simple(id, "commit", vec![]),
            Stmt::Nosave => self.simple(id, "nosave", vec![]),
            Stmt::Saveok => self.simple(id, "saveok", vec![]),
            Stmt::End => self.simple(id, "end", vec![]),
        }
        Ok(())
    }

    fn flatten_nested(&mut self, stmts: &[Stmt], prefix: &str, depth: usize) -> LvnResult<()> {
        // Nested statements extend the parent's ordinal path:
        // prefix is "<parent path>." and ordinals append.
        let parent_path = prefix.trim_end_matches('.');
        for (ordinal, stmt) in stmts.iter().enumerate() {
            let id = format!("{}#{parent_path}.{ordinal}", self.label);
            self.stmt_is_last = ordinal + 1 == stmts.len();
            self.flatten_stmt(stmt, &id, depth + 1)?;
        }
        Ok(())
    }

    fn simple_owned(&self, id: &str, kind: &str, fields: Vec<(&str, Json)>) -> Json {
        let mut map = BTreeMap::new();
        map.insert("id".into(), Json::Str(id.into()));
        map.insert("kind".into(), Json::Str(kind.into()));
        for (k, v) in fields {
            map.insert(k.into(), v);
        }
        Json::Obj(map)
    }

    fn check_text_part(&self, part: &TextPart) -> LvnResult<()> {
        match part {
            TextPart::Interp(expr) => {
                self.compiler.check_expr(expr, false)?;
            }
            TextPart::Ruby(_, body) => {
                for inner in body {
                    self.check_text_part(inner)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn flatten_menu(
        &mut self,
        id: &str,
        choices: &[crate::parse::Choice],
        depth: usize,
    ) -> LvnResult<()> {
        // Layout: menu instruction; then each branch body
        // consecutively. A branch that ends in a transfer ends
        // itself. A fall-through branch is gather sugar (§3.3):
        // it gets an appended jump_to the rejoin index — the
        // first instruction after the whole menu. If the menu
        // is the last statement of its statement list there is
        // no rejoin point: GatherWithoutRejoin.
        let menu_is_last = self.stmt_is_last;
        let menu_pos = self.out.len();
        self.push(Json::Null); // patched below
        let mut branch_starts = Vec::new();
        let mut gather_slots: Vec<Option<usize>> = Vec::new();
        for (ci, choice) in choices.iter().enumerate() {
            if let Some(cond) = &choice.cond
                && self.compiler.check_expr(cond, true)? != TypeName::Bool
            {
                return refuse("TypeMismatch", "choice condition is not bool");
            }
            branch_starts.push(self.out.len());
            for (ordinal, inner) in choice.body.iter().enumerate() {
                let inner_id = format!("{}#{}.{}.{}", self.label, id_path(id), ci, ordinal);
                self.stmt_is_last = ordinal + 1 == choice.body.len();
                self.flatten_stmt(inner, &inner_id, depth + 1)?;
            }
            if body_transfers(&choice.body) {
                gather_slots.push(None);
            } else {
                if menu_is_last {
                    return refuse("GatherWithoutRejoin", id.to_string());
                }
                let pos = self.out.len();
                self.push(Json::Null); // patched with the gather jump
                gather_slots.push(Some(pos));
            }
        }
        let rejoin = self.out.len();
        let mut option_json = Vec::new();
        for (ci, choice) in choices.iter().enumerate() {
            if let Some(pos) = gather_slots[ci] {
                self.out[pos] = self.simple_owned(
                    &format!("{id}.{ci}$gather"),
                    "jump_to",
                    vec![("target", Json::Int(rejoin as i64))],
                );
            }
            option_json.push(obj([
                ("text", Json::Str(choice.text.clone())),
                (
                    "cond",
                    match &choice.cond {
                        Some(e) => expr_json(e),
                        None => Json::Null,
                    },
                ),
                ("target", Json::Int(branch_starts[ci] as i64)),
            ]));
        }
        self.out[menu_pos] = self.simple_owned(
            id,
            "menu",
            vec![
                ("options", Json::Arr(option_json)),
                ("rejoin", Json::Int(rejoin as i64)),
            ],
        );
        Ok(())
    }
}

fn id_path(id: &str) -> &str {
    id.split_once('#').map(|(_, p)| p).unwrap_or(id)
}

fn opt_int(value: Option<i64>) -> Json {
    match value {
        Some(v) => Json::Int(v),
        None => Json::Null,
    }
}
