//! The static part census (DESIGN section 10.3): from the programme
//! text alone, the ordered list of parts the executor's build will
//! assemble, each with its resolved name and its structural fate.
//!
//! The census is deliberately a small, refusal-prone interpreter over
//! the tree-sitter parse: it tracks only what part structure needs —
//! list building (literals, appends, extends, loop unrolling over
//! constant bounds), geometry construction trees (assembly / boolean /
//! unary wrappers), and constant folding for loop bounds. Anything it
//! cannot resolve exactly is a named refusal (`Err(cause)`), never a
//! guess: the census is one side of the ledger-accuracy gate, and a
//! guessed census would make the gate certify the guess.
//!
//! Name resolution follows section 10.3 in order: an authored `tag=`
//! string on the member expression; the variable the member is bound
//! to; the top-level helper that produced it; else the positional
//! `part_NN` in assembly order. Unary placement wrappers (`place`,
//! `transform`, `mirror`, ...) are transparent to naming: they place a
//! part, they do not rename it.
//!
//! The census's root classification mirrors what the runtime's own
//! provenance can decompose (the driver's check is the other side of
//! the gate): a bare `gf.assembly(...)` return decomposes; a
//! `weld(assembly)` return merges; a boolean-rooted return consumes
//! its leaf solids; anything else is one part. An assembly wrapped in
//! any other word loses its provenance at runtime, so the census
//! classifies it Single here too — the two sides agree by construction
//! or the gate reports the disagreement, loudly.

use std::collections::HashMap;

use tree_sitter::Node;

use crate::ledger::{NameSource, PartStatus};
use crate::program::Program;

/// Words whose call consumes leaf solids into a boolean result.
const BOOLEAN_WORDS: &[&str] = &["union", "cut", "intersect", "hole"];
/// Unary words transparent to naming and to leaf identity.
const WRAPPER_WORDS: &[&str] = &[
    "place", "transform", "mirror", "subsurf", "thicken", "triangulate", "weld", "array", "polar",
    "shade", "remesh", "smooth", "spin",
];
/// Bounds that keep the static interpreter finite by construction.
const MAX_TRIP: usize = 100_000;
const MAX_PARTS: usize = 100_000;
const MAX_DEPTH: usize = 8;

/// The census's classification of the programme's return value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootShape {
    /// `gf.assembly(...)` at the root: members are preserved parts.
    Assembly,
    /// `weld(gf.assembly(...))`: members merged into the welded whole.
    WeldAssembly,
    /// A boolean-rooted return: leaf solids consumed by their boolean.
    Boolean,
    /// Anything else: the return is a single part.
    Single,
}

impl RootShape {
    pub fn as_str(&self) -> &'static str {
        match self {
            RootShape::Assembly => "assembly",
            RootShape::WeldAssembly => "weld-assembly",
            RootShape::Boolean => "boolean",
            RootShape::Single => "single",
        }
    }
}

/// One part of the census, in assembly (or consumption) order.
#[derive(Debug, Clone)]
pub struct CensusPart {
    /// The resolved node name (sanitised, collision-suffixed).
    pub name: String,
    /// The name before sanitisation, when it differed.
    pub raw_name: Option<String>,
    pub source: NameSource,
    pub status: PartStatus,
    pub notes: Vec<String>,
}

/// The full static census of one programme.
#[derive(Debug, Clone)]
pub struct PartCensus {
    pub shape: RootShape,
    /// The name the single exported node carries (boolean / weld /
    /// single shapes), resolved like a part name.
    pub result_name: String,
    pub result_source: NameSource,
    pub parts: Vec<CensusPart>,
    pub notes: Vec<String>,
}

/// A symbolic value in the census interpreter.
#[derive(Debug, Clone)]
enum Sym<'a> {
    Const(f64),
    Text(String),
    /// An ordered list of member expressions (their AST nodes).
    List(Vec<Node<'a>>),
    /// A single member expression flowing as a value (a loop variable
    /// over a member list, a starred element, ...).
    Elem(Node<'a>),
    /// A call to a helper that returns a list, not yet interpreted:
    /// interpretation is demanded only when the value flows into a
    /// part list (vertex-data helpers are never interpreted).
    HelperList(String),
    /// A tuple of symbolic values (pattern-loop destructuring).
    Tuple(Vec<Sym<'a>>),
    /// A geometry value's construction tree.
    Geo(Tree<'a>),
    Opaque,
}

/// A geometry construction tree.
#[derive(Debug, Clone)]
enum Tree<'a> {
    Leaf(Node<'a>),
    Assembly {
        members: Vec<Node<'a>>,
        call: Node<'a>,
    },
    Bool {
        op: String,
        operands: Vec<Tree<'a>>,
    },
    Unary {
        word: String,
        inner: Box<Tree<'a>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Flow<'a> {
    Normal,
    Break,
    Continue,
    Return(Node<'a>),
}

struct Interp<'a> {
    prog: &'a Program,
    funcs: HashMap<String, Node<'a>>,
    module_env: HashMap<String, Sym<'a>>,
    depth: usize,
    active_helpers: Vec<String>,
}

type Env<'a> = HashMap<String, Sym<'a>>;

/// Census one programme's text. `Err` is the named refusal cause.
pub fn census_programme(prog: &Program) -> Result<PartCensus, String> {
    if prog.has_error() {
        return Err("PARSE".to_string());
    }
    let mut interp = Interp {
        prog,
        funcs: HashMap::new(),
        module_env: HashMap::new(),
        depth: 0,
        active_helpers: Vec::new(),
    };
    interp.collect_module()?;
    let geo = *interp
        .funcs
        .get("geometry")
        .ok_or_else(|| "no geometry() entry point".to_string())?;
    let body = geo
        .child_by_field_name("body")
        .ok_or("geometry() has no body")?;
    let mut env = interp.module_env.clone();
    let flow = interp.eval_block(body, &mut env)?;
    let ret = match flow {
        Flow::Return(e) => e,
        _ => return Err("geometry() has no top-level return".to_string()),
    };
    interp.classify_root(ret, &env)
}

impl<'a> Interp<'a> {
    fn text(&self, n: Node<'a>) -> &'a str {
        self.prog.text(n)
    }

    fn children(&self, n: Node<'a>) -> Vec<Node<'a>> {
        self.prog.children(n)
    }

    fn statements(&self, block: Node<'a>) -> Vec<Node<'a>> {
        self.prog.statements(block)
    }

    /// Module scope: the function table plus the module's own
    /// bindings (constants and constant lists, in statement order —
    /// a programme's part loops may iterate a module-level table).
    fn collect_module(&mut self) -> Result<(), String> {
        for stmt in self.statements(self.prog.root()) {
            match stmt.kind() {
                "function_definition" => {
                    if let Some(name) = stmt.child_by_field_name("name") {
                        self.funcs.insert(self.text(name).to_string(), stmt);
                    }
                }
                "assignment" => {
                    if let (Some(left), Some(right)) = (
                        stmt.child_by_field_name("left"),
                        stmt.child_by_field_name("right"),
                    ) {
                        if left.kind() == "identifier" {
                            let mut env = self.module_env.clone();
                            if let Ok(v) = self.eval_expr(right, &mut env) {
                                match v {
                                    Sym::Const(_) | Sym::Text(_) | Sym::List(_) => {
                                        self.module_env.insert(self.text(left).to_string(), v);
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Statement interpretation
    // ------------------------------------------------------------------

    fn eval_block(&mut self, block: Node<'a>, env: &mut Env<'a>) -> Result<Flow<'a>, String> {
        for stmt in self.statements(block) {
            let flow = self.eval_stmt(stmt, env)?;
            if flow != Flow::Normal {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    fn eval_stmt(&mut self, stmt: Node<'a>, env: &mut Env<'a>) -> Result<Flow<'a>, String> {
        match stmt.kind() {
            "assignment" => {
                let left = stmt.child_by_field_name("left").ok_or("assignment without left")?;
                let right = stmt.child_by_field_name("right").ok_or("assignment without right")?;
                self.assign(left, right, env)?;
                Ok(Flow::Normal)
            }
            "augmented_assignment" => {
                let left = stmt.child_by_field_name("left").ok_or("augmented without left")?;
                let right = stmt.child_by_field_name("right").ok_or("augmented without right")?;
                if left.kind() != "identifier" {
                    return Err("augmented assignment to a non-name".to_string());
                }
                let name = self.text(left).to_string();
                let cur = env.get(&name).cloned().unwrap_or(Sym::Opaque);
                let rhs = self.eval_expr(right, env)?;
                let cur = match self.resolve_list(&cur)? {
                    Some(m) => Sym::List(m),
                    None => cur,
                };
                let rhs = match self.resolve_list(&rhs)? {
                    Some(m) => Sym::List(m),
                    None => rhs,
                };
                let merged = match (cur, rhs) {
                    (Sym::List(mut a), Sym::List(b)) => {
                        a.extend(b);
                        Sym::List(a)
                    }
                    (Sym::Const(a), Sym::Const(b)) => {
                        let op = stmt
                            .child_by_field_name("operator")
                            .map(|o| self.text(o).to_string())
                            .unwrap_or_default();
                        match op.as_str() {
                            "+=" => Sym::Const(a + b),
                            "-=" => Sym::Const(a - b),
                            "*=" => Sym::Const(a * b),
                            _ => return Err(format!("augmented operator {op} on a constant")),
                        }
                    }
                    (Sym::Geo(_), _) | (_, Sym::Geo(_)) => {
                        return Err("augmented assignment on a geometry value".to_string());
                    }
                    (Sym::List(_), _) | (_, Sym::List(_)) => {
                        return Err("list extended by a non-list".to_string());
                    }
                    _ => Sym::Opaque,
                };
                env.insert(name, merged);
                Ok(Flow::Normal)
            }
            "call" => {
                // A statement-level call: only list append/extend mutate
                // anything the census tracks.
                self.eval_call_statement(stmt, env)?;
                Ok(Flow::Normal)
            }
            "for_statement" => self.eval_for(stmt, env),
            "if_statement" => self.eval_if(stmt, env),
            "while_statement" => {
                let body = stmt.child_by_field_name("body").ok_or("while without body")?;
                if self.touches_tracked(body, env) {
                    return Err("while loop over tracked state".to_string());
                }
                Ok(Flow::Normal)
            }
            "with_statement" | "try_statement" => {
                if self.touches_tracked(stmt, env) {
                    return Err(format!("{} over tracked state", stmt.kind()));
                }
                Ok(Flow::Normal)
            }
            "return_statement" => {
                let expr = self
                    .children(stmt)
                    .into_iter()
                    .next()
                    .ok_or("bare return in a tracked scope")?;
                Ok(Flow::Return(expr))
            }
            "break_statement" => Ok(Flow::Break),
            "continue_statement" => Ok(Flow::Continue),
            "pass_statement" | "import_statement" | "import_from_statement"
            | "expression_statement" | "comment" | "assert_statement" => Ok(Flow::Normal),
            "delete_statement" => {
                if self.touches_tracked(stmt, env) {
                    Err("delete of tracked state".to_string())
                } else {
                    Ok(Flow::Normal)
                }
            }
            other => Err(format!("statement kind {other} in a tracked scope")),
        }
    }

    fn assign(&mut self, left: Node<'a>, right: Node<'a>, env: &mut Env<'a>) -> Result<(), String> {
        match left.kind() {
            "identifier" => {
                let value = self.eval_expr(right, env)?;
                env.insert(self.text(left).to_string(), value);
                Ok(())
            }
            "pattern_list" | "tuple" => {
                // Tuple unpacking: the census does not track through it;
                // the names become opaque and any later tracked use
                // refuses at that use.
                for el in self.children(left) {
                    if el.kind() == "identifier" {
                        env.insert(self.text(el).to_string(), Sym::Opaque);
                    }
                }
                Ok(())
            }
            "subscript" | "attribute" => {
                // A mutation inside an object: fatal only when the base
                // is a tracked value.
                let base = left.child_by_field_name("value").or_else(|| self.children(left).into_iter().next());
                if let Some(b) = base {
                    if b.kind() == "identifier" {
                        if let Some(Sym::List(_)) | Some(Sym::Geo(_)) = env.get(self.text(b)) {
                            return Err("subscript mutation of a tracked value".to_string());
                        }
                    }
                }
                Ok(())
            }
            other => Err(format!("assignment target kind {other}")),
        }
    }

    fn eval_call_statement(&mut self, call: Node<'a>, env: &mut Env<'a>) -> Result<(), String> {
        let func = call.child_by_field_name("function").ok_or("call without function")?;
        if func.kind() != "attribute" {
            return Ok(());
        }
        let base = func.child_by_field_name("object").ok_or("attribute without object")?;
        let method = func
            .child_by_field_name("attribute")
            .map(|a| self.text(a).to_string())
            .unwrap_or_default();
        if base.kind() != "identifier" {
            return Ok(());
        }
        let name = self.text(base).to_string();
        let tracked = matches!(env.get(&name), Some(Sym::List(_)));
        if !tracked {
            return Ok(());
        }
        let args = self.positional_args(call);
        match method.as_str() {
            "append" => {
                if args.len() != 1 {
                    return Err("append with != 1 argument".to_string());
                }
                let member = match self.eval_expr(args[0], env)? {
                    Sym::Elem(n) => n,
                    _ => args[0],
                };
                if let Some(Sym::List(list)) = env.get_mut(&name) {
                    list.push(member);
                    if list.len() > MAX_PARTS {
                        return Err("part bound exceeded".to_string());
                    }
                }
                Ok(())
            }
            "extend" => {
                if args.len() != 1 {
                    return Err("extend with != 1 argument".to_string());
                }
                let more = self.eval_list(args[0], env)?;
                if let Some(Sym::List(list)) = env.get_mut(&name) {
                    list.extend(more);
                    if list.len() > MAX_PARTS {
                        return Err("part bound exceeded".to_string());
                    }
                }
                Ok(())
            }
            other => Err(format!("method {other} on a tracked part list")),
        }
    }

    fn eval_for(&mut self, stmt: Node<'a>, env: &mut Env<'a>) -> Result<Flow<'a>, String> {
        let left = stmt.child_by_field_name("left").ok_or("for without left")?;
        let right = stmt.child_by_field_name("right").ok_or("for without iterable")?;
        let body = stmt.child_by_field_name("body").ok_or("for without body")?;
        let items = match self.iter_items(right, env) {
            Ok(v) => v,
            Err(e) => {
                if self.touches_tracked(body, env) {
                    return Err(e);
                }
                return Ok(Flow::Normal);
            }
        };
        if items.len() > MAX_TRIP {
            return Err("loop trip bound exceeded".to_string());
        }
        for item in items {
            self.bind_pattern(left, item, env)?;
            match self.eval_block(body, env)? {
                Flow::Normal | Flow::Continue => {}
                Flow::Break => break,
                f @ Flow::Return(_) => return Ok(f),
            }
        }
        Ok(Flow::Normal)
    }

    fn eval_if(&mut self, stmt: Node<'a>, env: &mut Env<'a>) -> Result<Flow<'a>, String> {
        // Collect the branch bodies (consequence + elif/else chain).
        let mut branches: Vec<Node<'a>> = Vec::new();
        let mut cur = stmt;
        let mut has_else = false;
        loop {
            let cons = cur.child_by_field_name("consequence").ok_or("if without consequence")?;
            branches.push(cons);
            match cur.child_by_field_name("alternative") {
                None => break,
                Some(alt) => match alt.kind() {
                    "elif_clause" => {
                        cur = alt;
                    }
                    "else_clause" => {
                        let b = alt.child_by_field_name("body").ok_or("else without body")?;
                        branches.push(b);
                        has_else = true;
                        break;
                    }
                    _ => break,
                },
            }
        }
        if !has_else {
            // A branch that changes nothing is the implicit else.
            branches.push(stmt); // marker: handled below via pre-env clone
        }
        let pre = env.clone();
        let mut results: Vec<Env<'a>> = Vec::new();
        for (i, b) in branches.iter().enumerate() {
            if !has_else && i == branches.len() - 1 {
                results.push(pre.clone());
                continue;
            }
            let mut benv = pre.clone();
            match self.eval_block(*b, &mut benv)? {
                Flow::Normal => results.push(benv),
                Flow::Return(e) => return Ok(Flow::Return(e)),
                _ => return Err("break/continue across an if branch".to_string()),
            }
        }
        // Merge: every tracked name must agree across all branches.
        let mut names: Vec<String> = pre.keys().cloned().collect();
        for r in &results {
            for k in r.keys() {
                if !names.contains(k) {
                    names.push(k.clone());
                }
            }
        }
        let mut merged = pre.clone();
        for name in names {
            let vals: Vec<Option<Sym<'a>>> = results.iter().map(|r| r.get(&name).cloned()).collect();
            let first = &vals[0];
            let all_same = vals.iter().all(|v| sym_same(v, first));
            if all_same {
                if let Some(v) = first {
                    merged.insert(name, v.clone());
                }
                continue;
            }
            let any_list = vals.iter().flatten().any(|v| matches!(v, Sym::List(_)));
            if any_list {
                return Err(format!("conditional part list ({name})"));
            }
            let all_geo_leaf = vals
                .iter()
                .flatten()
                .all(|v| matches!(v, Sym::Geo(Tree::Leaf(_))));
            if all_geo_leaf && vals.iter().all(|v| v.is_some()) {
                if let Some(v) = first {
                    merged.insert(name, v.clone());
                }
                continue;
            }
            let any_geo = vals.iter().flatten().any(|v| matches!(v, Sym::Geo(_)));
            if any_geo {
                return Err(format!("conditional geometry merge ({name})"));
            }
            merged.insert(name, Sym::Opaque);
        }
        *env = merged;
        Ok(Flow::Normal)
    }

    /// Does this subtree assign to, append to, or return through any
    /// name the census currently tracks as a list or a geometry value?
    fn touches_tracked(&self, node: Node<'a>, env: &Env<'a>) -> bool {
        let tracked: Vec<&String> = env
            .iter()
            .filter(|(_, v)| matches!(v, Sym::List(_) | Sym::Geo(_)))
            .map(|(k, _)| k)
            .collect();
        if tracked.is_empty() {
            return false;
        }
        for n in self.prog.walk(node) {
            if n.kind() == "identifier" {
                if tracked.iter().any(|t| *t == self.text(n)) {
                    let p = n.parent();
                    if let Some(p) = p {
                        if matches!(p.kind(), "assignment" | "augmented_assignment" | "attribute") {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// Bind a loop variable (or pattern) to one iterated item.
    fn bind_pattern(&mut self, left: Node<'a>, item: Sym<'a>, env: &mut Env<'a>) -> Result<(), String> {
        match left.kind() {
            "identifier" => {
                env.insert(self.text(left).to_string(), item);
                Ok(())
            }
            "pattern_list" | "tuple" => {
                let parts: Vec<Sym<'a>> = match &item {
                    Sym::Tuple(v) => v.clone(),
                    Sym::Elem(n) if *n != left && n.kind() == "tuple" => {
                        let mut out = Vec::new();
                        for el in self.list_elements(*n) {
                            match el {
                                Elem::One(e) => out.push(self.elem_sym(e, env)?),
                                Elem::Splice(_) => {
                                    return Err("splat in a loop pattern".to_string())
                                }
                            }
                        }
                        out
                    }
                    _ => return Err("loop pattern over a non-tuple item".to_string()),
                };
                let targets = self.children(left);
                if targets.len() != parts.len() {
                    return Err("loop pattern arity mismatch".to_string());
                }
                for (t, v) in targets.into_iter().zip(parts) {
                    self.bind_pattern(t, v, env)?;
                }
                Ok(())
            }
            _ => Err("loop over an unsupported pattern".to_string()),
        }
    }

    /// The items a for-loop / comprehension iterates, as symbolic
    /// values (constants for ranges, member elements for lists).
    fn iter_items(&mut self, expr: Node<'a>, env: &mut Env<'a>) -> Result<Vec<Sym<'a>>, String> {
        match expr.kind() {
            "call" => {
                let fname = self.call_name(expr);
                match fname.as_deref() {
                    Some("range") => {
                        let args = self.positional_args(expr);
                        let nums: Vec<f64> = args
                            .iter()
                            .map(|a| self.const_eval(*a, env))
                            .collect::<Option<Vec<_>>>()
                            .ok_or_else(|| {
                                format!("range bound is not constant: {}", self.text(expr))
                            })?;
                        let (start, stop, step) = match nums.len() {
                            1 => (0.0, nums[0], 1.0),
                            2 => (nums[0], nums[1], 1.0),
                            3 => (nums[0], nums[1], nums[2]),
                            _ => return Err("range with != 1..3 arguments".to_string()),
                        };
                        if step == 0.0 {
                            return Err("range step 0".to_string());
                        }
                        let mut out = Vec::new();
                        let mut v = start;
                        while (step > 0.0 && v < stop) || (step < 0.0 && v > stop) {
                            out.push(Sym::Const(v));
                            v += step;
                            if out.len() > MAX_TRIP {
                                return Err("loop trip bound exceeded".to_string());
                            }
                        }
                        Ok(out)
                    }
                    Some("enumerate") => {
                        let args = self.positional_args(expr);
                        if args.is_empty() {
                            return Err("enumerate without an iterable".to_string());
                        }
                        let inner = self.iter_items(args[0], env)?;
                        Ok(inner
                            .into_iter()
                            .enumerate()
                            .map(|(i, v)| Sym::Tuple(vec![Sym::Const(i as f64), v]))
                            .collect())
                    }
                    _ => Err(format!(
                        "loop over an unresolvable iterable: {}",
                        self.text(expr)
                    )),
                }
            }
            "list" | "tuple" => {
                let mut out = Vec::new();
                for el in self.list_elements(expr) {
                    match el {
                        Elem::One(n) => {
                            if n.kind() == "tuple" {
                                let mut parts = Vec::new();
                                for sub in self.list_elements(n) {
                                    match sub {
                                        Elem::One(e) => parts.push(self.elem_sym(e, env)?),
                                        Elem::Splice(_) => {
                                            return Err("splat in an iterated tuple".to_string())
                                        }
                                    }
                                }
                                out.push(Sym::Tuple(parts));
                            } else {
                                out.push(self.elem_sym(n, env)?);
                            }
                        }
                        Elem::Splice(n) => {
                            for m in self.eval_list(n, env)? {
                                out.push(Sym::Elem(m));
                            }
                        }
                    }
                }
                Ok(out)
            }
            "identifier" => match env.get(self.text(expr)).cloned() {
                Some(Sym::List(members)) => Ok(members.into_iter().map(Sym::Elem).collect()),
                Some(Sym::HelperList(h)) => {
                    let members = self.interpret_helper_list(&h)?;
                    Ok(members.into_iter().map(Sym::Elem).collect())
                }
                _ => Err(format!(
                    "loop over an unresolvable iterable: {}",
                    self.text(expr)
                )),
            },
            _ => Err(format!(
                "loop over an unresolvable iterable: {}",
                self.text(expr)
            )),
        }
    }

    fn elem_sym(&mut self, n: Node<'a>, env: &mut Env<'a>) -> Result<Sym<'a>, String> {
        if let Some(v) = self.const_eval(n, env) {
            return Ok(Sym::Const(v));
        }
        Ok(Sym::Elem(n))
    }

    // ------------------------------------------------------------------
    // Expression evaluation
    // ------------------------------------------------------------------

    fn eval_expr(&mut self, expr: Node<'a>, env: &mut Env<'a>) -> Result<Sym<'a>, String> {
        match expr.kind() {
            "integer" | "float" => Ok(self
                .const_eval(expr, env)
                .map(Sym::Const)
                .unwrap_or(Sym::Opaque)),
            "string" => Ok(Sym::Text(string_literal(self.text(expr)))),
            "list" | "tuple" => Ok(Sym::List(self.eval_list(expr, env)?)),
            "list_comprehension" => Ok(Sym::List(self.eval_comprehension(expr, env)?)),
            "identifier" => Ok(env
                .get(self.text(expr))
                .cloned()
                .unwrap_or(Sym::Opaque)),
            "call" => {
                if let Some(name) = self.call_name(expr) {
                    if matches!(name.as_str(), "min" | "max" | "abs" | "int" | "float" | "round" | "len") {
                        if let Some(v) = self.const_eval(expr, env) {
                            return Ok(Sym::Const(v));
                        }
                    }
                }
                self.eval_call(expr, env)
            }
            "binary_operator" | "unary_operator" | "parenthesized_expression" => {
                if let Some(v) = self.const_eval(expr, env) {
                    Ok(Sym::Const(v))
                } else if expr.kind() == "parenthesized_expression" {
                    let inner = self.children(expr).into_iter().next().ok_or("empty parens")?;
                    self.eval_expr(inner, env)
                } else {
                    Ok(Sym::Opaque)
                }
            }
            _ => Ok(Sym::Opaque),
        }
    }

    fn eval_call(&mut self, call: Node<'a>, env: &mut Env<'a>) -> Result<Sym<'a>, String> {
        if let Some(word) = self.gf_word(call) {
            if word == "assembly" {
                let members = self.assembly_members(call, env)?;
                return Ok(Sym::Geo(Tree::Assembly { members, call }));
            }
            if BOOLEAN_WORDS.contains(&word.as_str()) {
                let tree = self.bool_tree(word.clone(), call, env)?;
                return Ok(Sym::Geo(tree));
            }
            // Any other gf word: a unary wrapper when its first
            // argument carries structure, else a leaf.
            let args = self.positional_args(call);
            if let Some(first) = args.first() {
                if let Sym::Geo(t) = self.eval_expr(*first, env)? {
                    if matches!(t, Tree::Assembly { .. } | Tree::Bool { .. }) {
                        return Ok(Sym::Geo(Tree::Unary {
                            word,
                            inner: Box::new(t),
                        }));
                    }
                }
            }
            return Ok(Sym::Geo(Tree::Leaf(call)));
        }
        if let Some(helper) = self.helper_name(call) {
            return match self.classify_helper(&helper)? {
                HelperClass::List => Ok(Sym::HelperList(helper)),
                // An assembly/boolean helper in a value context is one
                // part (the call); only the root classification follows
                // it in, where its members are the programme's parts.
                HelperClass::Assembly | HelperClass::Bool | HelperClass::Leaf => {
                    Ok(Sym::Geo(Tree::Leaf(call)))
                }
            };
        }
        Ok(Sym::Opaque)
    }

    /// A call's member list when it is `gf.assembly(...)`.
    fn assembly_members(&mut self, call: Node<'a>, env: &mut Env<'a>) -> Result<Vec<Node<'a>>, String> {
        let args = self.positional_args(call);
        let list_expr = args
            .first()
            .copied()
            .or_else(|| self.keyword_arg(call, "parts"))
            .ok_or("gf.assembly without a parts argument")?;
        self.eval_list(list_expr, env)
    }

    fn bool_tree(&mut self, op: String, call: Node<'a>, env: &mut Env<'a>) -> Result<Tree<'a>, String> {
        let args = self.positional_args(call);
        if args.is_empty() {
            return Err(format!("gf.{op} without arguments"));
        }
        let mut operands = Vec::new();
        if op == "hole" {
            operands.push(self.eval_tree(args[0], env)?);
            return Ok(Tree::Bool { op, operands });
        }
        if op == "union" && args.len() == 1 {
            // union(parts) / union([a, b, ...]): the list is the operands.
            if self.is_list_like(args[0], env) {
                for m in self.eval_list(args[0], env)? {
                    operands.push(self.eval_tree(m, env)?);
                }
                return Ok(Tree::Bool { op, operands });
            }
        }
        for (i, a) in args.iter().enumerate() {
            if i > 0 && op != "intersect" && self.is_list_like(*a, env) {
                // cut(body, [tools...]): the tool list splices in.
                for m in self.eval_list(*a, env)? {
                    operands.push(self.eval_tree(m, env)?);
                }
            } else {
                operands.push(self.eval_tree(*a, env)?);
            }
        }
        Ok(Tree::Bool { op, operands })
    }

    /// Resolve a symbolic value to a concrete member list when it is
    /// one (interpreting a list helper on demand).
    fn resolve_list(&mut self, v: &Sym<'a>) -> Result<Option<Vec<Node<'a>>>, String> {
        match v {
            Sym::List(m) => Ok(Some(m.clone())),
            Sym::HelperList(h) => Ok(Some(self.interpret_helper_list(h)?)),
            _ => Ok(None),
        }
    }

    fn eval_tree(&mut self, expr: Node<'a>, env: &mut Env<'a>) -> Result<Tree<'a>, String> {
        if expr.kind() == "identifier" {
            if let Some(Sym::Geo(Tree::Leaf(_))) = env.get(self.text(expr)) {
                return Ok(Tree::Leaf(expr));
            }
        }
        match self.eval_expr(expr, env)? {
            Sym::Geo(t) => Ok(t),
            Sym::Elem(n) => self.eval_tree(n, env),
            _ => Ok(Tree::Leaf(expr)),
        }
    }

    fn is_list_like(&mut self, expr: Node<'a>, env: &mut Env<'a>) -> bool {
        match expr.kind() {
            "list" | "tuple" | "list_comprehension" => true,
            "identifier" => matches!(
                env.get(self.text(expr)),
                Some(Sym::List(_)) | Some(Sym::HelperList(_))
            ),
            "call" => matches!(
                self.helper_name(expr)
                    .and_then(|h| self.classify_helper(&h).ok()),
                Some(HelperClass::List)
            ),
            _ => false,
        }
    }

    /// Evaluate a list-valued expression to its ordered member nodes.
    fn eval_list(&mut self, expr: Node<'a>, env: &mut Env<'a>) -> Result<Vec<Node<'a>>, String> {
        match expr.kind() {
            "list" | "tuple" => {
                let mut out = Vec::new();
                for el in self.list_elements(expr) {
                    match el {
                        Elem::One(n) => {
                            if n.kind() == "identifier" {
                                if let Some(Sym::Elem(m)) = env.get(self.text(n)).cloned() {
                                    out.push(m);
                                    continue;
                                }
                            }
                            out.push(n);
                        }
                        Elem::Splice(n) => out.extend(self.eval_list(n, env)?),
                    }
                    if out.len() > MAX_PARTS {
                        return Err("part bound exceeded".to_string());
                    }
                }
                Ok(out)
            }
            "list_comprehension" => self.eval_comprehension(expr, env),
            "identifier" => match env.get(self.text(expr)).cloned() {
                Some(Sym::List(m)) => Ok(m),
                Some(Sym::HelperList(h)) => self.interpret_helper_list(&h),
                _ => Err(format!("{} is not a resolvable list", self.text(expr))),
            },
            "call" => {
                if let Some(helper) = self.helper_name(expr) {
                    return self.interpret_helper_list(&helper);
                }
                Err("list from an unresolvable call".to_string())
            }
            "binary_operator" => {
                // list + list concatenation.
                let left = expr.child_by_field_name("left").ok_or("binary without left")?;
                let right = expr.child_by_field_name("right").ok_or("binary without right")?;
                let mut out = self.eval_list(left, env)?;
                out.extend(self.eval_list(right, env)?);
                Ok(out)
            }
            "parenthesized_expression" => {
                let inner = self.children(expr).into_iter().next().ok_or("empty parens")?;
                self.eval_list(inner, env)
            }
            other => Err(format!("list expression kind {other} is not resolvable")),
        }
    }

    fn eval_comprehension(&mut self, expr: Node<'a>, env: &mut Env<'a>) -> Result<Vec<Node<'a>>, String> {
        let body = expr
            .child_by_field_name("body")
            .or_else(|| self.children(expr).into_iter().next())
            .ok_or("comprehension without a body")?;
        let clauses: Vec<Node<'a>> = self
            .children(expr)
            .into_iter()
            .filter(|c| c.kind() == "for_in_clause" || c.kind() == "if_clause")
            .collect();
        let mut out = Vec::new();
        self.comprehension_rec(body, &clauses, 0, env, &mut out)?;
        Ok(out)
    }

    fn comprehension_rec(
        &mut self,
        body: Node<'a>,
        clauses: &[Node<'a>],
        idx: usize,
        env: &mut Env<'a>,
        out: &mut Vec<Node<'a>>,
    ) -> Result<(), String> {
        if idx == clauses.len() {
            match self.eval_expr(body, env)? {
                Sym::Elem(n) => out.push(n),
                _ => out.push(body),
            }
            if out.len() > MAX_PARTS {
                return Err("part bound exceeded".to_string());
            }
            return Ok(());
        }
        let clause = clauses[idx];
        if clause.kind() == "if_clause" {
            return Err("filtered comprehension over parts".to_string());
        }
        let left = clause.child_by_field_name("left").ok_or("for_in without left")?;
        let right = clause.child_by_field_name("right").ok_or("for_in without right")?;
        let items = match self.iter_items(right, env) {
            Ok(v) => v,
            Err(e) => {
                if self.touches_tracked(body, env) {
                    return Err(e);
                }
                return Ok(());
            }
        };
        for item in items {
            let mut benv = env.clone();
            self.bind_pattern(left, item, &mut benv)?;
            self.comprehension_rec(body, clauses, idx + 1, &mut benv, out)?;
        }
        Ok(())
    }

    /// The elements of a list/tuple literal, marking starred splices.
    fn list_elements(&self, list: Node<'a>) -> Vec<Elem<'a>> {
        let mut out = Vec::new();
        for child in self.children(list) {
            match child.kind() {
                "list_splat" => {
                    if let Some(inner) = self.children(child).into_iter().next() {
                        out.push(Elem::Splice(inner));
                    }
                }
                _ => out.push(Elem::One(child)),
            }
        }
        out
    }

    // ------------------------------------------------------------------
    // Helpers (top-level programme functions)
    // ------------------------------------------------------------------

    /// The weak class of a helper's return, by its return expressions.
    fn classify_helper(&mut self, name: &str) -> Result<HelperClass, String> {
        if self.depth >= MAX_DEPTH || self.active_helpers.iter().any(|h| h == name) {
            return Err(format!("helper recursion at {name}"));
        }
        let def = *self
            .funcs
            .get(name)
            .ok_or_else(|| format!("unknown helper {name}"))?;
        let body = def.child_by_field_name("body").ok_or("helper without a body")?;
        let mut classes: Vec<HelperClass> = Vec::new();
        for n in self.prog.walk(body) {
            if n.kind() == "function_definition" && n != body {
                continue;
            }
            if n.kind() == "return_statement" {
                let expr = self
                    .children(n)
                    .into_iter()
                    .next()
                    .ok_or("bare return in a helper")?;
                classes.push(self.classify_return_expr(expr, name)?);
            }
        }
        if classes.is_empty() {
            return Ok(HelperClass::Leaf);
        }
        let first = classes[0].clone();
        if classes.iter().all(|c| class_same(c, &first)) {
            Ok(first)
        } else {
            Err(format!("helper {name} has mixed return classes"))
        }
    }

    fn classify_return_expr(&mut self, expr: Node<'a>, owner: &str) -> Result<HelperClass, String> {
        match expr.kind() {
            "call" => {
                if let Some(word) = self.gf_word(expr) {
                    if word == "assembly" {
                        return Ok(HelperClass::Assembly);
                    }
                    if BOOLEAN_WORDS.contains(&word.as_str()) {
                        return Ok(HelperClass::Bool);
                    }
                    return Ok(HelperClass::Leaf);
                }
                if let Some(h) = self.helper_name(expr) {
                    self.depth += 1;
                    let c = self.classify_helper(&h);
                    self.depth -= 1;
                    return c;
                }
                Ok(HelperClass::Leaf)
            }
            "list" | "tuple" | "list_comprehension" => Ok(HelperClass::List),
            "identifier" => {
                // Find the name's assignments in the owner body and
                // classify their right-hand sides.
                let def = *self
                    .funcs
                    .get(owner)
                    .ok_or_else(|| format!("unknown helper {owner}"))?;
                let body = def.child_by_field_name("body").ok_or("helper without a body")?;
                let target = self.text(expr);
                let mut found: Vec<HelperClass> = Vec::new();
                for n in self.prog.walk(body) {
                    if n.kind() == "assignment" {
                        if let (Some(l), Some(r)) = (
                            n.child_by_field_name("left"),
                            n.child_by_field_name("right"),
                        ) {
                            if l.kind() == "identifier" && self.text(l) == target {
                                found.push(self.classify_return_expr(r, owner)?);
                            }
                        }
                    }
                }
                if found.is_empty() {
                    return Ok(HelperClass::Leaf);
                }
                let first = found[0].clone();
                if found.iter().all(|c| class_same(c, &first)) {
                    Ok(first)
                } else {
                    Err(format!("helper {owner} returns {target} with mixed classes"))
                }
            }
            _ => Ok(HelperClass::Leaf),
        }
    }

    /// Fully interpret a helper whose return is a part list; the
    /// members are the return expression's elements, in order.
    fn interpret_helper_list(&mut self, name: &str) -> Result<Vec<Node<'a>>, String> {
        let (ret, env) = self.interpret_helper(name)?;
        let mut env = env;
        match self.eval_expr(ret, &mut env)? {
            Sym::List(m) => Ok(m),
            _ => Err(format!("helper {name} did not return a resolvable list")),
        }
    }

    fn interpret_helper_assembly(&mut self, name: &str) -> Result<Vec<Node<'a>>, String> {
        let (ret, env) = self.interpret_helper(name)?;
        let mut env = env;
        match self.eval_expr(ret, &mut env)? {
            Sym::Geo(Tree::Assembly { members, .. }) => Ok(members),
            _ => Err(format!("helper {name} did not return an assembly")),
        }
    }

    fn interpret_helper_bool(&mut self, name: &str) -> Result<Tree<'a>, String> {
        let (ret, env) = self.interpret_helper(name)?;
        let mut env = env;
        match self.eval_expr(ret, &mut env)? {
            Sym::Geo(t @ Tree::Bool { .. }) => Ok(t),
            _ => Err(format!("helper {name} did not return a boolean tree")),
        }
    }

    /// Interpret a helper body in a fresh environment (parameters
    /// opaque, module constants visible); returns its return
    /// expression and the final environment.
    fn interpret_helper(&mut self, name: &str) -> Result<(Node<'a>, Env<'a>), String> {
        if self.depth >= MAX_DEPTH || self.active_helpers.iter().any(|h| h == name) {
            return Err(format!("helper recursion at {name}"));
        }
        let def = *self
            .funcs
            .get(name)
            .ok_or_else(|| format!("unknown helper {name}"))?;
        let body = def.child_by_field_name("body").ok_or("helper without a body")?;
        let mut env = self.module_env.clone();
        if let Some(params) = def.child_by_field_name("parameters") {
            for p in self.children(params) {
                match p.kind() {
                    "identifier" => {
                        env.insert(self.text(p).to_string(), Sym::Opaque);
                    }
                    "default_parameter" => {
                        if let Some(n) = p.child_by_field_name("name") {
                            env.insert(self.text(n).to_string(), Sym::Opaque);
                        }
                    }
                    "typed_parameter" | "typed_default_parameter" => {
                        if let Some(n) = self.children(p).into_iter().next() {
                            if n.kind() == "identifier" {
                                env.insert(self.text(n).to_string(), Sym::Opaque);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        self.depth += 1;
        self.active_helpers.push(name.to_string());
        let flow = self.eval_block(body, &mut env);
        self.active_helpers.pop();
        self.depth -= 1;
        let flow = flow.map_err(|e| format!("in helper {name}: {e}"))?;
        match flow {
            Flow::Return(e) => Ok((e, env)),
            _ => Err(format!("helper {name} has no top-level return")),
        }
    }

    // ------------------------------------------------------------------
    // Small expression utilities
    // ------------------------------------------------------------------

    /// The gf word of a call (`gf.box(...)` -> "box"), if it is one.
    fn gf_word(&self, call: Node<'a>) -> Option<String> {
        let func = call.child_by_field_name("function")?;
        if func.kind() != "attribute" {
            return None;
        }
        let obj = func.child_by_field_name("object")?;
        if obj.kind() != "identifier" || self.text(obj) != "gf" {
            return None;
        }
        let attr = func.child_by_field_name("attribute")?;
        Some(self.text(attr).to_string())
    }

    /// The top-level helper a call invokes, if it is one.
    fn helper_name(&self, call: Node<'a>) -> Option<String> {
        let func = call.child_by_field_name("function")?;
        if func.kind() != "identifier" {
            return None;
        }
        let name = self.text(func);
        if self.funcs.contains_key(name) {
            Some(name.to_string())
        } else {
            None
        }
    }

    /// A call's plain name (identifier callee), if it has one.
    fn call_name(&self, call: Node<'a>) -> Option<String> {
        let func = call.child_by_field_name("function")?;
        if func.kind() == "identifier" {
            Some(self.text(func).to_string())
        } else {
            None
        }
    }

    fn positional_args(&self, call: Node<'a>) -> Vec<Node<'a>> {
        let args = match call.child_by_field_name("arguments") {
            Some(a) => a,
            None => return Vec::new(),
        };
        self.children(args)
            .into_iter()
            .filter(|a| a.kind() != "keyword_argument")
            .collect()
    }

    fn keyword_arg(&self, call: Node<'a>, name: &str) -> Option<Node<'a>> {
        let args = call.child_by_field_name("arguments")?;
        for a in self.children(args) {
            if a.kind() == "keyword_argument" {
                if let Some(n) = a.child_by_field_name("name") {
                    if self.text(n) == name {
                        return a.child_by_field_name("value");
                    }
                }
            }
        }
        None
    }


    /// Constant folding for the census's arithmetic: literals, names
    /// bound to constants, + - * / // %, unary minus, int()/float().
    fn const_eval(&mut self, expr: Node<'a>, env: &mut Env<'a>) -> Option<f64> {
        match expr.kind() {
            "integer" => self.text(expr).replace('_', "").parse::<i64>().ok().map(|v| v as f64),
            "float" => self.text(expr).replace('_', "").parse::<f64>().ok(),
            "identifier" => match env.get(self.text(expr)) {
                Some(Sym::Const(v)) => Some(*v),
                _ => None,
            },
            "unary_operator" => {
                let inner = self.children(expr).into_iter().last()?;
                let v = self.const_eval(inner, env)?;
                if self.text(expr).starts_with('-') {
                    Some(-v)
                } else {
                    Some(v)
                }
            }
            "binary_operator" => {
                let l = expr.child_by_field_name("left")?;
                let r = expr.child_by_field_name("right")?;
                let op = expr.child_by_field_name("operator")?;
                let (a, b) = (self.const_eval(l, env)?, self.const_eval(r, env)?);
                match self.text(op) {
                    "+" => Some(a + b),
                    "-" => Some(a - b),
                    "*" => Some(a * b),
                    "/" => Some(a / b),
                    "//" => Some((a / b).floor()),
                    "%" => Some(a % b),
                    "**" => Some(a.powf(b)),
                    _ => None,
                }
            }
            "parenthesized_expression" => {
                let inner = self.children(expr).into_iter().next()?;
                self.const_eval(inner, env)
            }
            "call" => {
                let name = self.call_name(expr)?;
                match name.as_str() {
                    "int" | "float" | "abs" | "round" => {
                        let arg = self.positional_args(expr).into_iter().next()?;
                        let v = self.const_eval(arg, env)?;
                        Some(match name.as_str() {
                            "abs" => v.abs(),
                            "round" => v.round(),
                            _ => v,
                        })
                    }
                    "min" | "max" => {
                        let mut best: Option<f64> = None;
                        for arg in self.positional_args(expr) {
                            let v = self.const_eval(arg, env)?;
                            best = Some(match best {
                                None => v,
                                Some(b) if name == "min" => b.min(v),
                                Some(b) => b.max(v),
                            });
                        }
                        best
                    }
                    "len" => {
                        let arg = self.positional_args(expr).into_iter().next()?;
                        match self.eval_expr(arg, env).ok()? {
                            Sym::List(m) => Some(m.len() as f64),
                            Sym::HelperList(h) => {
                                self.interpret_helper_list(&h).ok().map(|m| m.len() as f64)
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            "attribute" => {
                // math.pi / math.e fold; every other attribute is opaque.
                let obj = expr.child_by_field_name("object")?;
                let attr = expr.child_by_field_name("attribute")?;
                if obj.kind() == "identifier" && self.text(obj) == "math" {
                    match self.text(attr) {
                        "pi" => Some(std::f64::consts::PI),
                        "e" => Some(std::f64::consts::E),
                        "tau" => Some(std::f64::consts::TAU),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    // ------------------------------------------------------------------
    // Root classification and naming
    // ------------------------------------------------------------------

    fn classify_root(&mut self, ret: Node<'a>, env: &Env<'a>) -> Result<PartCensus, String> {
        let mut env = env.clone();
        let tree = if ret.kind() == "call" {
            match self.helper_name(ret) {
                Some(h) => match self.classify_helper(&h)? {
                    HelperClass::Assembly => Tree::Assembly {
                        members: self.interpret_helper_assembly(&h)?,
                        call: ret,
                    },
                    HelperClass::Bool => self.interpret_helper_bool(&h)?,
                    _ => self.eval_tree(ret, &mut env)?,
                },
                None => self.eval_tree(ret, &mut env)?,
            }
        } else {
            self.eval_tree(ret, &mut env)?
        };
        let (result_name, result_source) = self.result_name(ret, &env);
        let mut notes: Vec<String> = Vec::new();
        // Peel unary wrappers at the root: they post-process the
        // returned value, they do not change what consumed its parts.
        let mut wrappers: Vec<String> = Vec::new();
        let mut inner_tree = &tree;
        while let Tree::Unary { word, inner } = inner_tree {
            wrappers.push(word.clone());
            inner_tree = inner;
        }
        let welded = wrappers.iter().any(|w| w == "weld");
        for w in &wrappers {
            if w != "weld" {
                notes.push(format!(
                    "the result carries gf.{w} post-processing over its root value"
                ));
            }
        }
        let (shape, raw_parts) = match inner_tree {
            Tree::Assembly { members, call } => {
                if self.assembly_shade_smooth(*call, &mut env) {
                    notes.push(
                        "assembly carries shade_smooth: the runtime records no provenance for it, \
                         so the export cannot decompose it"
                            .to_string(),
                    );
                    (RootShape::Single, vec![(ret, PartStatus::Preserved)])
                } else if wrappers.is_empty() {
                    (
                        RootShape::Assembly,
                        members
                            .iter()
                            .map(|m| (*m, PartStatus::Preserved))
                            .collect::<Vec<_>>(),
                    )
                } else if wrappers.len() == 1 && welded {
                    (
                        RootShape::WeldAssembly,
                        members
                            .iter()
                            .map(|m| {
                                (
                                    *m,
                                    PartStatus::MergedInto {
                                        survivor: result_name.clone(),
                                    },
                                )
                            })
                            .collect::<Vec<_>>(),
                    )
                } else {
                    notes.push(
                        "the assembly is wrapped: the runtime records no provenance \
                         through the wrapper, so the export cannot decompose it"
                            .to_string(),
                    );
                    (RootShape::Single, vec![(ret, PartStatus::Preserved)])
                }
            }
            Tree::Bool { .. } => {
                if welded {
                    notes.push("the boolean result is welded after consumption".to_string());
                }
                let mut leaves = Vec::new();
                collect_leaves(inner_tree, None, &mut leaves);
                (
                    RootShape::Boolean,
                    leaves
                        .into_iter()
                        .map(|(n, op)| (n, PartStatus::ConsumedByBoolean { op: op.unwrap_or_default() }))
                        .collect::<Vec<_>>(),
                )
            }
            Tree::Leaf(_) | Tree::Unary { .. } => {
                let status = if self.base_is_mesh(ret, &mut env) {
                    PartStatus::SingleMesh
                } else {
                    PartStatus::Preserved
                };
                if welded {
                    notes.push("the single part is welded".to_string());
                }
                (RootShape::Single, vec![(ret, status)])
            }
        };
        // Name every part in order, applying sanitisation and the
        // collision suffix rule of section 10.3.
        let mut used: Vec<String> = Vec::new();
        let mut parts: Vec<CensusPart> = Vec::new();
        for (i, (expr, status)) in raw_parts.iter().enumerate() {
            let (raw, source, mut pnotes) = self.member_name(*expr, i + 1, &mut env);
            let clean = sanitise(&raw);
            let mut name = clean.clone();
            if clean != raw {
                pnotes.push(format!("name sanitised from {raw:?}"));
            }
            if used.contains(&name) {
                let mut k = 2;
                while used.contains(&format!("{name}-{k}")) {
                    k += 1;
                }
                pnotes.push(format!(
                    "name collision: {name:?} already used; suffixed -{k}"
                ));
                name = format!("{name}-{k}");
            }
            used.push(name.clone());
            parts.push(CensusPart {
                name,
                raw_name: if clean != raw { Some(raw) } else { None },
                source,
                status: status.clone(),
                notes: pnotes,
            });
        }
        Ok(PartCensus {
            shape,
            result_name,
            result_source,
            parts,
            notes,
        })
    }

    fn assembly_shade_smooth(&mut self, call: Node<'a>, _env: &mut Env<'a>) -> bool {
        if let Some(v) = self.keyword_arg(call, "shade_smooth") {
            return self.text(v) == "True";
        }
        false
    }

    /// The result node's name: the returned variable when the return
    /// is (or wraps) a variable, else the positional `result`.
    fn result_name(&mut self, ret: Node<'a>, _env: &Env<'a>) -> (String, NameSource) {
        let mut expr = ret;
        loop {
            match expr.kind() {
                "identifier" => return (sanitise(self.text(expr)), NameSource::Variable),
                "call" => {
                    if self.gf_word(expr).is_some() {
                        let args = self.positional_args(expr);
                        if let Some(first) = args.first() {
                            expr = *first;
                            continue;
                        }
                    }
                    return ("result".to_string(), NameSource::Positional);
                }
                _ => return ("result".to_string(), NameSource::Positional),
            }
        }
    }

    /// Section 10.3 naming for one member/leaf expression.
    fn member_name(
        &mut self,
        expr: Node<'a>,
        position: usize,
        env: &mut Env<'a>,
    ) -> (String, NameSource, Vec<String>) {
        let mut notes = Vec::new();
        // Rule 1: an authored tag= string on the member expression —
        // or on the call that defines it, when the member is a variable
        // bound to that call (the construct is the member; the variable
        // is only its handle).
        let def_expr = if expr.kind() == "identifier" {
            match env.get(self.text(expr)) {
                Some(Sym::Geo(Tree::Leaf(n))) => Some(*n),
                _ => None,
            }
        } else {
            None
        };
        for cand in [Some(expr), def_expr].into_iter().flatten() {
            if cand.kind() == "call" {
                if let Some(tag) = self.keyword_arg(cand, "tag") {
                    if tag.kind() == "string" {
                        return (string_literal(self.text(tag)), NameSource::AuthoredTag, notes);
                    }
                    notes.push("tag= is not a string literal; name fell through".to_string());
                }
            }
        }
        // Unwrap placement wrappers (they place, they do not rename).
        let mut cur = expr;
        while cur.kind() == "call" {
            match self.gf_word(cur) {
                Some(w) if WRAPPER_WORDS.contains(&w.as_str()) => {
                    let args = self.positional_args(cur);
                    match args.first() {
                        Some(first) => cur = *first,
                        None => break,
                    }
                }
                _ => break,
            }
        }
        match cur.kind() {
            "identifier" => (self.text(cur).to_string(), NameSource::Variable, notes),
            "call" => {
                if let Some(h) = self.helper_name(cur) {
                    (h, NameSource::Helper, notes)
                } else {
                    (format!("part_{position:02}"), NameSource::Positional, notes)
                }
            }
            _ => (format!("part_{position:02}"), NameSource::Positional, notes),
        }
    }

    /// Is this single-part return built on a raw `gf.mesh` base?
    fn base_is_mesh(&mut self, expr: Node<'a>, env: &mut Env<'a>) -> bool {
        let mut cur = expr;
        loop {
            match cur.kind() {
                "call" => {
                    if let Some(w) = self.gf_word(cur) {
                        if w == "mesh" {
                            return true;
                        }
                        if WRAPPER_WORDS.contains(&w.as_str()) {
                            let args = self.positional_args(cur);
                            match args.first() {
                                Some(f) => {
                                    cur = *f;
                                    continue;
                                }
                                None => return false,
                            }
                        }
                        return false;
                    }
                    if let Some(h) = self.helper_name(cur) {
                        // Follow one level: the helper's return base.
                        match self.interpret_helper(&h) {
                            Ok((ret, mut henv)) => return self.base_is_mesh(ret, &mut henv),
                            Err(_) => return false,
                        }
                    }
                    return false;
                }
                "identifier" => match env.get(self.text(cur)).cloned() {
                    Some(Sym::Geo(Tree::Leaf(n))) => {
                        cur = n;
                    }
                    _ => return false,
                },
                _ => return false,
            }
        }
    }
}

/// The leaf solids of a boolean tree, in consumption order, each with
/// the boolean word that directly consumes it.
fn collect_leaves<'a>(tree: &Tree<'a>, parent_op: Option<&str>, out: &mut Vec<(Node<'a>, Option<String>)>) {
    match tree {
        Tree::Bool { op, operands } => {
            for o in operands {
                collect_leaves(o, Some(op.as_str()), out);
            }
        }
        Tree::Unary { inner, .. } => collect_leaves(inner, parent_op, out),
        Tree::Assembly { members, .. } => {
            for m in members {
                out.push((*m, parent_op.map(|s| s.to_string())));
            }
        }
        Tree::Leaf(n) => out.push((*n, parent_op.map(|s| s.to_string()))),
    }
}

enum Elem<'a> {
    One(Node<'a>),
    Splice(Node<'a>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HelperClass {
    List,
    Assembly,
    Bool,
    Leaf,
}

fn class_same(a: &HelperClass, b: &HelperClass) -> bool {
    a == b
}

fn sym_same(a: &Option<Sym>, b: &Option<Sym>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => match (x, y) {
            (Sym::Const(p), Sym::Const(q)) => p == q,
            (Sym::Text(p), Sym::Text(q)) => p == q,
            (Sym::List(p), Sym::List(q)) => {
                p.len() == q.len()
                    && p.iter()
                        .zip(q.iter())
                        .all(|(u, v)| u.start_byte() == v.start_byte() && u.end_byte() == v.end_byte())
            }
            (Sym::Opaque, Sym::Opaque) => true,
            _ => false,
        },
        _ => false,
    }
}

/// Section 10.3 sanitisation: a node name keeps [A-Za-z0-9_-]; every
/// other character becomes an underscore.
pub fn sanitise(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The contents of a Python string literal node (quotes stripped,
/// common escapes resolved). Only plain literals are expected here.
fn string_literal(text: &str) -> String {
    let t = text.trim();
    let inner = if (t.starts_with("\"\"\"") && t.ends_with("\"\"\"") && t.len() >= 6)
        || (t.starts_with("'''") && t.ends_with("'''") && t.len() >= 6)
    {
        &t[3..t.len() - 3]
    } else if t.len() >= 2 && (t.starts_with('"') || t.starts_with('\'')) {
        &t[1..t.len() - 1]
    } else {
        t
    };
    inner.replace("\\\"", "\"").replace("\\'", "'").replace("\\\\", "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn census(src: &str) -> PartCensus {
        census_programme(&Program::parse(src)).expect("census should resolve")
    }

    fn names(c: &PartCensus) -> Vec<&str> {
        c.parts.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn naming_precedence_tag_variable_helper_positional() {
        let c = census(
            "def leg():\n    return gf.cylinder(.05, .5)\n\n\
             def geometry():\n    top = gf.box(1, .05, 1, tag='tabletop')\n    \
             post = gf.box(.08, .7, .08)\n    \
             return gf.assembly([top, post, leg(), gf.cylinder(.02, .1)])\n",
        );
        assert_eq!(c.shape, RootShape::Assembly);
        assert_eq!(names(&c), ["tabletop", "post", "leg", "part_04"]);
        assert_eq!(c.parts[0].source, NameSource::AuthoredTag);
        assert_eq!(c.parts[1].source, NameSource::Variable);
        assert_eq!(c.parts[2].source, NameSource::Helper);
        assert_eq!(c.parts[3].source, NameSource::Positional);
        assert!(c.parts.iter().all(|p| p.status == PartStatus::Preserved));
    }

    #[test]
    fn name_collisions_take_suffixes_in_order() {
        let c = census(
            "def geometry():\n    a = gf.box(1, 1, 1, tag='widget')\n    \
             b = gf.box(2, 2, 2, tag='widget')\n    return gf.assembly([a, b])\n",
        );
        assert_eq!(names(&c), ["widget", "widget-2"]);
        assert!(c.parts[1].notes.iter().any(|n| n.contains("collision")));
    }

    #[test]
    fn weld_over_assembly_merges_into_the_result() {
        let c = census(
            "def geometry():\n    parts = gf.assembly([gf.box(1, 1, 1), gf.box(2, 2, 2)])\n    \
             return gf.weld(parts, .001)\n",
        );
        assert_eq!(c.shape, RootShape::WeldAssembly);
        assert_eq!(c.parts.len(), 2);
        assert!(c.parts.iter().all(|p| matches!(
            &p.status,
            PartStatus::MergedInto { survivor } if survivor == "parts"
        )));
    }

    #[test]
    fn boolean_leaves_are_consumed_by_their_boolean() {
        let c = census(
            "def geometry():\n    body = gf.solid([gf.circle(.3)], .2)\n    \
             tool = gf.solid([gf.circle(.1)], .3)\n    \
             body = gf.cut(body, [tool])\n    return body\n",
        );
        assert_eq!(c.shape, RootShape::Boolean);
        assert_eq!(names(&c), ["body", "tool"]);
        assert!(c.parts.iter().all(|p| matches!(
            &p.status,
            PartStatus::ConsumedByBoolean { op } if op == "cut"
        )));
        assert_eq!(c.result_name, "body");
    }

    #[test]
    fn hole_counts_only_its_body_operand() {
        let c = census(
            "def geometry():\n    body = gf.solid([gf.circle(.3)], .2)\n    \
             return gf.hole(body, [(0, 0)], .05)\n",
        );
        assert_eq!(c.shape, RootShape::Boolean);
        assert_eq!(c.parts.len(), 1);
        assert!(matches!(
            &c.parts[0].status,
            PartStatus::ConsumedByBoolean { op } if op == "hole"
        ));
    }

    #[test]
    fn fillet_wrapped_boolean_stays_boolean() {
        // The bracket regression: post-processing wrappers at the root
        // do not un-consume the boolean's leaves.
        let c = census(
            "def geometry():\n    body = gf.solid([gf.rect(1, 1)], .1)\n    \
             body = gf.union([body, gf.solid([gf.circle(.2)], .1)])\n    \
             body = gf.fillet(body, .02, edges=None)\n    return body\n",
        );
        assert_eq!(c.shape, RootShape::Boolean);
        assert_eq!(c.parts.len(), 2);
    }

    #[test]
    fn loops_and_comprehensions_expand_to_their_trip_counts() {
        let c = census(
            "def geometry():\n    parts = [gf.box(1, 1, 1)]\n    \
             for i in range(3):\n        parts.append(gf.cylinder(.1, .2))\n    \
             parts += [gf.sphere(.3) for _ in range(2)]\n    \
             return gf.assembly(parts)\n",
        );
        assert_eq!(c.shape, RootShape::Assembly);
        assert_eq!(c.parts.len(), 6);
    }

    #[test]
    fn shade_smooth_assembly_cannot_decompose() {
        let c = census(
            "def geometry():\n    \
             return gf.assembly([gf.box(1, 1, 1), gf.box(2, 2, 2)], shade_smooth=True)\n",
        );
        assert_eq!(c.shape, RootShape::Single);
        assert_eq!(c.parts.len(), 1);
    }

    #[test]
    fn unresolvable_part_loop_is_a_named_refusal() {
        let err = census_programme(&Program::parse(
            "def geometry():\n    parts = []\n    \
             for x in mystery():\n        parts.append(gf.box(1, 1, 1))\n    \
             return gf.assembly(parts)\n",
        ))
        .expect_err("an unresolvable part loop must refuse");
        assert!(err.contains("unresolvable"), "cause names itself: {err}");
    }

    #[test]
    fn single_mesh_programme_is_marked() {
        let c = census(
            "def geometry():\n    return gf.subsurf(gf.thicken(gf.mesh([], []), .005), 2)\n",
        );
        assert_eq!(c.shape, RootShape::Single);
        assert_eq!(c.parts[0].status, PartStatus::SingleMesh);
    }
}
