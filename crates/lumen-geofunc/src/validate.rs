//! The static validator (DESIGN section 5): pre-execution, Rust-side, and
//! syntactic only. Anything it cannot fully census it refuses to certify.
//! The verdict set is `VALID`, `INVALID(<named cause>)`, and
//! `UNCENSUSABLE(<named construct>)`. Semantic validity is the executor's
//! verdict; surface validity is the validator's; the two are never
//! conflated (section 5.6).

use std::collections::{BTreeSet, HashSet};

use tree_sitter::Node;

use crate::program::Program;
use crate::registry::{Registry, GN_MODULES};

/// The namespace posture a validation runs under (DESIGN sections 5.5,
/// 6.6). The freeze path validates strict; permissive is retained only as
/// the exploratory execution posture and is never freezable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamespaceMode {
    Strict,
    Permissive,
}

/// A validation verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Valid {
        /// Notes the census attaches (PARAM-INVISIBLE, GN-UNVERIFIED,
        /// SEGMENT-UNCHECKED, ...), in document order.
        notes: Vec<String>,
        /// Words routed to the external (GPL add-on) posture:
        /// `spiral`, `lathe`.
        external_routes: Vec<String>,
    },
    Invalid(String),
    Uncensusable(String),
}

impl Verdict {
    /// `VALID`, `INVALID`, or `UNCENSUSABLE`.
    pub fn class(&self) -> &'static str {
        match self {
            Verdict::Valid { .. } => "VALID",
            Verdict::Invalid(_) => "INVALID",
            Verdict::Uncensusable(_) => "UNCENSUSABLE",
        }
    }

    /// The named cause of an INVALID / UNCENSUSABLE verdict.
    pub fn cause(&self) -> Option<&str> {
        match self {
            Verdict::Valid { .. } => None,
            Verdict::Invalid(c) | Verdict::Uncensusable(c) => Some(c),
        }
    }

    /// The one-line rendering: `VALID`, `INVALID(<cause>)`,
    /// `UNCENSUSABLE(<cause>)`.
    pub fn render(&self) -> String {
        match self {
            Verdict::Valid { .. } => "VALID".to_string(),
            Verdict::Invalid(c) => format!("INVALID({c})"),
            Verdict::Uncensusable(c) => format!("UNCENSUSABLE({c})"),
        }
    }
}

/// Ordinary Python builtins (DESIGN section 5.5).
const BUILTINS: &[&str] = &[
    "abs", "all", "any", "ascii", "bin", "bool", "bytearray", "bytes", "callable", "chr",
    "classmethod", "compile", "complex", "delattr", "dict", "dir", "divmod", "enumerate", "eval",
    "exec", "filter", "float", "format", "frozenset", "getattr", "globals", "hasattr", "hash",
    "hex", "id", "input", "int", "isinstance", "issubclass", "iter", "len", "list", "locals",
    "map", "max", "memoryview", "min", "next", "object", "oct", "open", "ord", "pow", "print",
    "property", "range", "repr", "reversed", "round", "set", "setattr", "slice", "sorted",
    "staticmethod", "str", "sum", "super", "tuple", "type", "vars", "zip", "__import__",
    "ArithmeticError", "AssertionError", "AttributeError", "Exception", "ImportError",
    "IndexError", "KeyError", "LookupError", "NameError", "OSError", "RuntimeError",
    "StopIteration", "TypeError", "ValueError", "ZeroDivisionError",
];

struct Census<'a> {
    reg: &'a Registry,
    program: &'a Program,
    /// (byte offset, cause) pairs; the earliest in the document wins.
    invalids: Vec<(usize, String)>,
    uncensusables: Vec<(usize, String)>,
    notes: Vec<(usize, String)>,
    external_routes: BTreeSet<String>,
}

impl<'a> Census<'a> {
    fn invalid(&mut self, at: usize, cause: String) {
        self.invalids.push((at, cause));
    }

    fn uncensusable(&mut self, at: usize, cause: String) {
        self.uncensusables.push((at, cause));
    }

    fn note(&mut self, at: usize, note: String) {
        self.notes.push((at, note));
    }

    /// The dotted chain of an attribute node rooted at an identifier:
    /// `gf.sel.tag` -> ["gf", "sel", "tag"]. None when not a plain chain.
    fn chain(&self, node: Node) -> Option<Vec<String>> {
        let mut parts = Vec::new();
        let mut cur = node;
        loop {
            match cur.kind() {
                "attribute" => {
                    let attr = cur.child_by_field_name("attribute")?;
                    parts.push(self.program.text(attr).to_string());
                    cur = cur.child_by_field_name("object")?;
                }
                "identifier" => {
                    parts.push(self.program.text(cur).to_string());
                    parts.reverse();
                    return Some(parts);
                }
                _ => return None,
            }
        }
    }

    fn is_gf_chain(&self, node: Node) -> Option<Vec<String>> {
        let parts = self.chain(node)?;
        if parts.first().map(|s| s.as_str()) == Some("gf") {
            Some(parts)
        } else {
            None
        }
    }
}

/// Validate programme text against the registry under a namespace posture.
pub fn validate(reg: &Registry, text: &str, mode: NamespaceMode) -> Verdict {
    // Section 5.1: an authored seed line is refused by name. The seed
    // belongs to the sample; the host appends the line at execution time.
    for line in text.lines() {
        if line.trim_start().starts_with("# geofunc-seed:") {
            return Verdict::Invalid("AUTHORED-SEED".to_string());
        }
    }

    let program = Program::parse(text);
    if program.has_error() {
        return Verdict::Invalid("PARSE".to_string());
    }

    let mut census = Census {
        reg,
        program: &program,
        invalids: Vec::new(),
        uncensusables: Vec::new(),
        notes: Vec::new(),
        external_routes: BTreeSet::new(),
    };

    census.form();
    census.words();
    if mode == NamespaceMode::Strict {
        census.names();
    }
    census.parameter_notes();

    census.invalids.sort();
    if let Some((_, cause)) = census.invalids.into_iter().next() {
        return Verdict::Invalid(cause);
    }
    census.uncensusables.sort();
    if let Some((_, cause)) = census.uncensusables.into_iter().next() {
        return Verdict::Uncensusable(cause);
    }
    census.notes.sort();
    let mut notes: Vec<String> = Vec::new();
    for (_, n) in census.notes {
        if !notes.contains(&n) {
            notes.push(n);
        }
    }
    Verdict::Valid {
        notes,
        external_routes: census.external_routes.into_iter().collect(),
    }
}

impl Census<'_> {
    /// Section 5.1: programme form.
    fn form(&mut self) {
        let mut geometry_count = 0_usize;
        for stmt in self.program.statements(self.program.root()) {
            match stmt.kind() {
                "comment" => {}
                "function_definition" => {
                    self.check_def(stmt, &mut geometry_count);
                }
                "decorated_definition" => {
                    for child in self.program.children(stmt) {
                        if child.kind() == "function_definition" {
                            self.check_def(child, &mut geometry_count);
                        }
                    }
                }
                "assignment" | "call" | "string" => {
                    if stmt.kind() == "assignment" {
                        // `gf` is never bound at module level.
                        if let Some(left) = stmt.child_by_field_name("left") {
                            for n in self.program.walk(left) {
                                if n.kind() == "identifier" && self.program.text(n) == "gf" {
                                    self.invalid(n.start_byte(), "FORM(gf-bound)".to_string());
                                }
                            }
                        }
                    } else if stmt.kind() == "call" {
                        // A bare call statement is a module-level call.
                        self.invalid(stmt.start_byte(), "FORM(module-level-call)".to_string());
                    }
                    // A bare string statement is a docstring: the corpus shape.
                }
                "import_statement" | "import_from_statement" => {
                    self.invalid(stmt.start_byte(), "FORM(import)".to_string());
                }
                other => {
                    self.uncensusable(stmt.start_byte(), format!("FORM({other})"));
                }
            }
        }
        if geometry_count == 0 {
            self.invalid(0, "FORM(no-geometry)".to_string());
        } else if geometry_count > 1 {
            self.invalid(0, "FORM(duplicate-geometry)".to_string());
        }
    }

    fn check_def(&mut self, def: Node, geometry_count: &mut usize) {
        let Some(name_node) = def.child_by_field_name("name") else { return };
        let name = self.program.text(name_node);
        if name == "gf" {
            self.invalid(name_node.start_byte(), "FORM(gf-bound)".to_string());
        }
        if name != "geometry" {
            return;
        }
        *geometry_count += 1;
        // geometry() returns a value: a return with an expression anywhere
        // in its body, nested function definitions excluded.
        let mut returns_value = false;
        if let Some(body) = def.child_by_field_name("body") {
            for n in self.program.walk(body) {
                if n.kind() == "function_definition" && n.id() != def.id() {
                    continue;
                }
                if n.kind() == "return_statement"
                    && self.program.children(n).into_iter().any(|c| c.kind() != "comment")
                {
                    // A return inside a nested def belongs to that def; the
                    // walk cannot prune, so check the nearest def ancestor.
                    let mut p = n.parent();
                    let mut nested = false;
                    while let Some(a) = p {
                        if a.id() == body.id() {
                            break;
                        }
                        if a.kind() == "function_definition" {
                            nested = true;
                            break;
                        }
                        p = a.parent();
                    }
                    if !nested {
                        returns_value = true;
                    }
                }
            }
        }
        if !returns_value {
            self.invalid(def.start_byte(), "FORM(geometry-returns-nothing)".to_string());
        }
    }

    /// Sections 5.2–5.4: the word census, keyword bans, segment minimums.
    fn words(&mut self) {
        let root = self.program.root();
        // The gf namespace is read-only: assigning to a gf attribute is a
        // designed runtime refusal ("gf is read-only"), visible statically.
        for n in self.program.walk(root) {
            if n.kind() == "assignment" || n.kind() == "augmented_assignment" {
                if let Some(left) = n.child_by_field_name("left") {
                    if left.kind() == "attribute" && self.is_gf_chain(left).is_some() {
                        self.invalid(left.start_byte(), "FORM(gf-readonly)".to_string());
                    }
                }
            }
        }
        // gf reached by subscript is a dynamic access the census cannot
        // resolve.
        for n in self.program.walk(root) {
            if n.kind() == "subscript" {
                if let Some(obj) = n.child_by_field_name("value") {
                    if self.is_gf_chain(obj).is_some() {
                        self.uncensusable(n.start_byte(), "DYNAMIC-ACCESS(gf-subscript)".to_string());
                    }
                }
            }
        }
        // Maximal gf-rooted attribute chains.
        for n in self.program.walk(root) {
            if n.kind() != "attribute" {
                continue;
            }
            if let Some(parent) = n.parent() {
                if parent.kind() == "attribute"
                    && parent.child_by_field_name("object").map(|o| o.id()) == Some(n.id())
                {
                    continue; // not maximal
                }
            }
            let Some(parts) = self.is_gf_chain(n) else { continue };
            self.check_chain(n, &parts);
        }
        // Call-site checks: keyword bans, call shape (unknown keywords,
        // missing required arguments — both are syntactic and determined
        // by the registry signature), segment minimums, GPL routes.
        for n in self.program.walk(root) {
            if n.kind() != "call" {
                continue;
            }
            let Some(func) = n.child_by_field_name("function") else { continue };
            if func.kind() != "attribute" {
                continue;
            }
            let Some(parts) = self.is_gf_chain(func) else { continue };
            let args = n.child_by_field_name("arguments");
            let mut positionals: Vec<Node> = Vec::new();
            let mut keywords: Vec<(String, Node)> = Vec::new();
            let mut has_splat = false;
            if let Some(args) = args {
                for arg in self.program.children(args) {
                    match arg.kind() {
                        "keyword_argument" => {
                            if let Some(kw_name) = arg.child_by_field_name("name") {
                                keywords.push((self.program.text(kw_name).to_string(), arg));
                            }
                        }
                        "list_splat" | "dictionary_splat" => has_splat = true,
                        _ => positionals.push(arg),
                    }
                }
            }
            if parts.len() == 3 && parts[1] == "sel" {
                if let Some(sel) = self.reg.selector(&parts[2]) {
                    let params = sel.params.clone();
                    self.check_call_shape(
                        n, &format!("sel.{}", parts[2]), &params, None, &positionals, &keywords, has_splat,
                    );
                }
                continue;
            }
            if parts.len() != 2 {
                continue;
            }
            let word = parts[1].clone();
            let Some(rec) = self.reg.word(&word) else { continue };
            if !rec.admitted {
                continue; // the chain check already refused it
            }
            for (kw, arg) in &keywords {
                if rec.forbidden_kw.iter().any(|f| f == kw) {
                    self.invalid(arg.start_byte(), format!("KEYWORD-BAN({word}, {kw})"));
                }
            }
            let params = rec.params.clone();
            let deprecated = rec.deprecated_kw.clone();
            self.check_call_shape(
                n, &word, &params, Some(&deprecated), &positionals, &keywords, has_splat,
            );
            // Segment minimum, where the argument is a literal.
            if let Some(min) = rec.segment_min {
                let seg_arg = find_arg(self.program, n, rec, "segments", &positionals);
                if let Some(arg) = seg_arg {
                    match int_literal(self.program, arg) {
                        Some(v) if v < min => {
                            self.invalid(arg.start_byte(), format!("SEGMENT-MIN({word})"));
                        }
                        Some(_) => {}
                        None => self.note(arg.start_byte(), format!("SEGMENT-UNCHECKED({word})")),
                    }
                }
            }
            // The GPL routes (section 5.2, section 11).
            if word == "spiral" {
                self.external_routes.insert("spiral".to_string());
            }
            if word == "lathe" {
                let native = match positionals.first() {
                    Some(arg) => match arg.kind() {
                        "tuple" | "list" => true,
                        "call" => {
                            let f = arg.child_by_field_name("function");
                            match f.and_then(|f| self.is_gf_chain(f)) {
                                Some(p) if p.len() == 2 => self
                                    .reg
                                    .word(&p[1])
                                    .map(|w| w.returns == "Profile")
                                    .unwrap_or(false),
                                _ => false,
                            }
                        }
                        _ => false,
                    },
                    None => false,
                };
                if !native {
                    self.external_routes.insert("lathe".to_string());
                }
            }
        }
    }

    /// Call shape against a registry signature: a keyword the signature
    /// (plus the word's deprecated keywords) does not carry is
    /// UNKNOWN-KEYWORD; a parameter without a default that the call does
    /// not supply is MISSING-ARGUMENT. Both are syntactic — the runtime
    /// raises them as TypeErrors naming the signature. A splat argument
    /// makes the call's shape dynamic; the census then checks the chain
    /// only and stays silent here.
    #[allow(clippy::too_many_arguments)]
    fn check_call_shape(
        &mut self,
        call: Node,
        display: &str,
        params: &[crate::registry::ParamRecord],
        deprecated: Option<&std::collections::BTreeMap<String, crate::registry::DeprecatedKw>>,
        positionals: &[Node],
        keywords: &[(String, Node)],
        has_splat: bool,
    ) {
        if has_splat {
            return;
        }
        let has_varkw = params.iter().any(|p| p.kind == "varkw");
        if !has_varkw {
            for (kw, arg) in keywords {
                let known = params.iter().any(|p| &p.name == kw)
                    || deprecated.map(|d| d.contains_key(kw)).unwrap_or(false);
                if !known {
                    self.invalid(arg.start_byte(), format!("UNKNOWN-KEYWORD({display}, {kw})"));
                }
            }
        }
        let supplied: std::collections::HashSet<&str> =
            keywords.iter().map(|(k, _)| k.as_str()).collect();
        let mut pos_index = 0_usize;
        for p in params {
            match p.kind.as_str() {
                "pos" => {
                    if !p.has_default && pos_index >= positionals.len() && !supplied.contains(p.name.as_str()) {
                        self.invalid(call.start_byte(), format!("MISSING-ARGUMENT({display}, {})", p.name));
                    }
                    pos_index += 1;
                }
                "kw" => {
                    if !p.has_default && !supplied.contains(p.name.as_str()) {
                        self.invalid(call.start_byte(), format!("MISSING-ARGUMENT({display}, {})", p.name));
                    }
                }
                _ => {}
            }
        }
    }

    fn check_chain(&mut self, at: Node, parts: &[String]) {
        if parts.len() < 2 {
            return;
        }
        match parts[1].as_str() {
            "sel" => {
                if parts.len() >= 3 && self.reg.selector(&parts[2]).is_none() {
                    self.invalid(at.start_byte(), format!("UNKNOWN-WORD(sel.{})", parts[2]));
                }
            }
            "tex" => {
                if parts.len() >= 3 && self.reg.tex_kind(&parts[2]).is_none() {
                    self.invalid(at.start_byte(), format!("UNKNOWN-WORD(tex.{})", parts[2]));
                }
            }
            "gn" => {
                if parts.len() >= 3 {
                    if !GN_MODULES.contains(&parts[2].as_str()) {
                        self.invalid(at.start_byte(), format!("UNKNOWN-WORD(gn.{})", parts[2]));
                    } else if parts.len() >= 4 {
                        self.note(
                            at.start_byte(),
                            format!("GN-UNVERIFIED(gn.{}.{})", parts[2], parts[3]),
                        );
                    }
                }
            }
            word => {
                match self.reg.word(word) {
                    None => {
                        self.invalid(at.start_byte(), format!("UNKNOWN-WORD({word})"));
                    }
                    Some(rec) => {
                        if !rec.admitted {
                            self.invalid(at.start_byte(), format!("NOT-ADMITTED({word})"));
                        }
                    }
                }
            }
        }
    }

    /// Section 5.5: strict name discipline.
    fn names(&mut self) {
        let root = self.program.root();
        let mut bound: HashSet<String> = HashSet::new();
        let mut binding_sites: HashSet<usize> = HashSet::new();

        // Binding positions: definition names, parameters, assignment /
        // loop / comprehension targets, with-aliases, exception aliases,
        // walrus targets.
        for n in self.program.walk(root) {
            match n.kind() {
                "function_definition" | "class_definition" => {
                    if let Some(name) = n.child_by_field_name("name") {
                        bound.insert(self.program.text(name).to_string());
                        binding_sites.insert(name.id());
                    }
                    if let Some(params) = n.child_by_field_name("parameters") {
                        for d in self.program.walk(params) {
                            if d.kind() == "identifier" {
                                bound.insert(self.program.text(d).to_string());
                                binding_sites.insert(d.id());
                            }
                        }
                    }
                }
                "lambda" => {
                    if let Some(params) = n.child_by_field_name("parameters") {
                        for d in self.program.walk(params) {
                            if d.kind() == "identifier" {
                                bound.insert(self.program.text(d).to_string());
                                binding_sites.insert(d.id());
                            }
                        }
                    }
                }
                "assignment" | "augmented_assignment" => {
                    if let Some(left) = n.child_by_field_name("left") {
                        for d in self.program.walk(left) {
                            if d.kind() == "identifier" {
                                bound.insert(self.program.text(d).to_string());
                                binding_sites.insert(d.id());
                            }
                        }
                    }
                }
                "for_statement" => {
                    if let Some(left) = n.child_by_field_name("left") {
                        for d in self.program.walk(left) {
                            if d.kind() == "identifier" {
                                bound.insert(self.program.text(d).to_string());
                                binding_sites.insert(d.id());
                            }
                        }
                    }
                }
                "for_in_clause" => {
                    if let Some(left) = n.child_by_field_name("left") {
                        for d in self.program.walk(left) {
                            if d.kind() == "identifier" {
                                bound.insert(self.program.text(d).to_string());
                                binding_sites.insert(d.id());
                            }
                        }
                    }
                }
                "comprehension" => {
                    for child in self.program.children(n) {
                        if child.kind() == "for_in_clause" {
                            if let Some(left) = child.child_by_field_name("left") {
                                for d in self.program.walk(left) {
                                    if d.kind() == "identifier" {
                                        bound.insert(self.program.text(d).to_string());
                                        binding_sites.insert(d.id());
                                    }
                                }
                            }
                        }
                    }
                }
                "with_statement" => {
                    for d in self.program.walk(n) {
                        if d.kind() == "with_item" {
                            if let Some(alias) = d.child_by_field_name("alias") {
                                for x in self.program.walk(alias) {
                                    if x.kind() == "identifier" {
                                        bound.insert(self.program.text(x).to_string());
                                        binding_sites.insert(x.id());
                                    }
                                }
                            }
                        }
                    }
                }
                "except_clause" => {
                    let named = self.program.children(n);
                    for (i, child) in named.iter().enumerate() {
                        if i > 0 && child.kind() == "identifier" {
                            bound.insert(self.program.text(*child).to_string());
                            binding_sites.insert(child.id());
                        }
                    }
                }
                "named_expression" => {
                    if let Some(name) = n.child_by_field_name("name") {
                        bound.insert(self.program.text(name).to_string());
                        binding_sites.insert(name.id());
                    }
                }
                _ => {}
            }
        }

        // bmesh may be named only inside a gf.island callback.
        let mut island_ok: HashSet<usize> = HashSet::new();
        for n in self.program.walk(root) {
            if n.kind() != "call" {
                continue;
            }
            let Some(func) = n.child_by_field_name("function") else { continue };
            if func.kind() != "attribute" {
                continue;
            }
            let Some(parts) = self.is_gf_chain(func) else { continue };
            if parts.len() != 2 || parts[1] != "island" {
                continue;
            }
            let Some(args) = n.child_by_field_name("arguments") else { continue };
            let children = self.program.children(args);
            let mut callback: Option<Node> = None;
            let mut positional = children.iter().filter(|c| c.kind() != "keyword_argument");
            let _ = positional.next(); // x
            if let Some(second) = positional.next() {
                callback = Some(*second);
            }
            for child in &children {
                if child.kind() == "keyword_argument"
                    && child.child_by_field_name("name").map(|x| self.program.text(x)) == Some("fn")
                {
                    callback = child.child_by_field_name("value");
                }
            }
            if let Some(cb) = callback {
                let target = if cb.kind() == "identifier" {
                    // A helper passed by name: mark its definition subtree.
                    let helper = self.program.text(cb).to_string();
                    self.program
                        .top_level()
                        .into_iter()
                        .find(|s| {
                            let def = if s.kind() == "decorated_definition" {
                                self.program
                                    .children(*s)
                                    .into_iter()
                                    .find(|c| c.kind() == "function_definition")
                            } else if s.kind() == "function_definition" {
                                Some(*s)
                            } else {
                                None
                            };
                            def.and_then(|d| d.child_by_field_name("name"))
                                .map(|nm| self.program.text(nm) == helper)
                                .unwrap_or(false)
                        })
                        .and_then(|s| {
                            if s.kind() == "function_definition" {
                                Some(s)
                            } else {
                                self.program
                                    .children(s)
                                    .into_iter()
                                    .find(|c| c.kind() == "function_definition")
                            }
                        })
                } else {
                    Some(cb)
                };
                if let Some(t) = target {
                    for d in self.program.walk(t) {
                        island_ok.insert(d.id());
                    }
                }
            }
        }

        let allowed: HashSet<&str> = self
            .reg
            .program_names()
            .iter()
            .map(|s| s.as_str())
            .filter(|n| *n != "bmesh")
            .chain(BUILTINS.iter().copied())
            .collect();

        for n in self.program.walk(root) {
            if n.kind() != "identifier" {
                continue;
            }
            if binding_sites.contains(&n.id()) {
                continue;
            }
            // Attribute field names and keyword-argument names are not loads.
            if let Some(parent) = n.parent() {
                if parent.kind() == "attribute"
                    && parent.child_by_field_name("attribute").map(|a| a.id()) == Some(n.id())
                {
                    continue;
                }
                if parent.kind() == "keyword_argument"
                    && parent.child_by_field_name("name").map(|a| a.id()) == Some(n.id())
                {
                    continue;
                }
                if parent.kind() == "function_definition" || parent.kind() == "class_definition" {
                    continue;
                }
            }
            let name = self.program.text(n);
            if name == "bmesh" {
                if !island_ok.contains(&n.id()) {
                    self.invalid(n.start_byte(), "NAME(bmesh)".to_string());
                }
                continue;
            }
            if !allowed.contains(name) && !bound.contains(name) {
                self.invalid(n.start_byte(), format!("NAME({name})"));
            }
        }
    }

    /// Section 5.4: the parameter census notes.
    fn parameter_notes(&mut self) {
        let (params, _) = crate::params::find_params(self.program.source(), usize::MAX);
        let mut surfaced: HashSet<String> = HashSet::new();
        for p in &params {
            let base = p.key.split('[').next().unwrap_or(&p.key);
            surfaced.insert(base.to_string());
            if !is_screaming_snake(base) {
                self.note(p.start, format!("PARAM-CASE({base})"));
            }
        }
        for stmt in self.program.statements(self.program.root()) {
            if stmt.kind() != "assignment" {
                continue;
            }
            let (Some(left), Some(_)) = (
                stmt.child_by_field_name("left"),
                stmt.child_by_field_name("right"),
            ) else {
                continue;
            };
            if left.kind() != "identifier" {
                continue;
            }
            let name = self.program.text(left);
            if !surfaced.contains(name) {
                self.note(stmt.start_byte(), format!("PARAM-INVISIBLE({name})"));
            }
        }
    }
}

/// Find the argument bound to parameter `name` of a call: the keyword
/// argument of that name, else the positional argument at the parameter's
/// positional index.
fn find_arg<'a>(
    program: &'a Program,
    call: Node<'a>,
    rec: &crate::registry::WordRecord,
    name: &str,
    positionals: &[Node<'a>],
) -> Option<Node<'a>> {
    let args = call.child_by_field_name("arguments")?;
    for arg in program.children(args) {
        if arg.kind() == "keyword_argument"
            && arg.child_by_field_name("name").map(|x| program.text(x)) == Some(name)
        {
            return arg.child_by_field_name("value");
        }
    }
    let index = rec
        .params
        .iter()
        .filter(|p| p.kind == "pos")
        .position(|p| p.name == name)?;
    positionals.get(index).copied()
}

/// The integer value of a literal node (a unary minus allowed).
fn int_literal(program: &Program, node: Node) -> Option<i64> {
    match node.kind() {
        "integer" => {
            let t: String = program.text(node).chars().filter(|&c| c != '_').collect();
            i64::from_str_radix(&t, 10).ok()
        }
        "unary_operator" => {
            let op = node.child_by_field_name("operator")?;
            let arg = node.child_by_field_name("argument")?;
            let v = int_literal(program, arg)?;
            match program.text(op) {
                "-" => Some(-v),
                "+" => Some(v),
                _ => None,
            }
        }
        _ => None,
    }
}

/// SCREAMING_SNAKE: an upper-case identifier of letters, digits, and
/// underscores, starting with a letter or underscore.
fn is_screaming_snake(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && name.chars().next().map(|c| c.is_ascii_uppercase() || c == '_').unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> Registry {
        Registry::load().expect("registry")
    }

    #[test]
    fn minimal_programme_is_valid() {
        let v = validate(&reg(), "def geometry():\n    return gf.box((1, 1, 1))\n", NamespaceMode::Strict);
        assert_eq!(v.class(), "VALID", "{v:?}");
    }

    #[test]
    fn authored_seed_is_refused() {
        let v = validate(
            &reg(),
            "def geometry():\n    return gf.box((1, 1, 1))\n# geofunc-seed: 42\n",
            NamespaceMode::Strict,
        );
        assert_eq!(v.render(), "INVALID(AUTHORED-SEED)");
    }

    #[test]
    fn not_admitted_word_is_named() {
        let v = validate(&reg(), "def geometry():\n    return gf.align(gf.box((1, 1, 1)))\n", NamespaceMode::Strict);
        assert_eq!(v.render(), "INVALID(NOT-ADMITTED(align))");
    }

    #[test]
    fn keyword_ban_is_named() {
        let code = "def geometry():\n    x = gf.box((1, 1, 1))\n    return gf.fillet(x, gf.sel.all(), .1, pct=2)\n";
        let v = validate(&reg(), code, NamespaceMode::Strict);
        assert_eq!(v.render(), "INVALID(KEYWORD-BAN(fillet, pct))");
    }
}
