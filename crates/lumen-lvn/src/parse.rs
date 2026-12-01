//! The `.lvn` source parser: lines to a typed AST. One
//! statement per line; indentation groups `menu` branches and
//! `if`/`else` bodies. All bounds from spec §11 are enforced
//! here or in the compiler, by name.

use crate::error::{LvnError, LvnResult, refuse};

/// Spec §11: source size per file, bytes.
pub const SOURCE_BYTES_MAX: usize = 1024 * 1024;
/// Spec §11: files per project.
pub const FILES_MAX: usize = 256;
/// Spec §11: statements per project.
pub const STATEMENTS_MAX: usize = 65_536;
/// Spec §11: blocks per project.
pub const BLOCKS_MAX: usize = 4_096;
/// Spec §11: nesting depth for `if`/`menu`.
pub const NESTING_MAX: usize = 32;
/// Spec §11: expression depth.
pub const EXPR_DEPTH_MAX: usize = 64;
/// Spec §11: string literal length, bytes.
pub const STRING_BYTES_MAX: usize = 16 * 1024;
/// Spec §11: alternatives per variation construct.
pub const ALTERNATIVES_MAX: usize = 64;

/// Sentinel for an escaped literal brace inside say text.
pub const ESCAPED_BRACE: char = '\u{E000}';

/// A declared variable's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeName {
    /// `int`
    Int,
    /// `float`
    Float,
    /// `string`
    Str,
    /// `bool`
    Bool,
}

/// A literal value in source form.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    /// Integer literal.
    Int(i64),
    /// Float literal (finite, exactly parsed).
    Float(f64),
    /// String literal (decoded).
    Str(String),
    /// Boolean literal.
    Bool(bool),
}

impl Literal {
    /// The declared type this literal satisfies.
    pub fn type_name(&self) -> TypeName {
        match self {
            Literal::Int(_) => TypeName::Int,
            Literal::Float(_) => TypeName::Float,
            Literal::Str(_) => TypeName::Str,
            Literal::Bool(_) => TypeName::Bool,
        }
    }
}

/// One `@state` declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct Decl {
    /// Fully scoped name, e.g. `f.money`.
    pub name: String,
    /// Declared type.
    pub ty: TypeName,
    /// Default literal (type-checked against `ty`).
    pub default: Literal,
    /// Whether the variable is an ink-visible `shared` var.
    pub shared: bool,
}

/// One `@actor` declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct Actor {
    /// Actor id.
    pub id: String,
    /// Declared expression names.
    pub expressions: Vec<String>,
    /// Display colour string, if declared.
    pub color: Option<String>,
}

/// An expression in the restricted pure sublanguage.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A literal.
    Lit(Literal),
    /// A declared variable reference, e.g. `f.money`.
    Var(String),
    /// Binary operation.
    Bin(Box<Expr>, BinOp, Box<Expr>),
    /// Logical not.
    Not(Box<Expr>),
    /// Numeric negation.
    Neg(Box<Expr>),
    /// A closed-set builtin call.
    Call(&'static str, Vec<Expr>),
}

/// Binary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Mod,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `and`
    And,
    /// `or`
    Or,
}

/// One part of a say line's text.
#[derive(Debug, Clone, PartialEq)]
pub enum TextPart {
    /// Literal text.
    Plain(String),
    /// `{w}` or `{w=ms}`.
    Wait(Option<i64>),
    /// `{nw}`.
    NoWait,
    /// `{p}`.
    Page,
    /// `{ruby="reading"}body{/ruby}`.
    Ruby(String, Vec<TextPart>),
    /// `{expr}` interpolation.
    Interp(Expr),
    /// `{cycle: …}` seeded variation (§7).
    Cycle(Vec<String>),
    /// `{shuffle: …}` seeded variation (§7).
    Shuffle(Vec<String>),
}

/// A transition reference: name plus optional duration (ms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    /// Transition name (built-in or `@transitions` alias).
    pub name: String,
    /// Duration in integer milliseconds, if written.
    pub duration_ms: Option<i64>,
}

/// One menu choice.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// Choice text.
    pub text: String,
    /// Optional offering condition.
    pub cond: Option<Expr>,
    /// Branch body.
    pub body: Vec<Stmt>,
}

/// One statement.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// Say line.
    Say {
        /// Speaker actor id, or None for narration.
        speaker: Option<String>,
        /// Expression carried by the line, if written
        /// (`rin smile "…"`): a staging update committed
        /// with the line.
        expression: Option<String>,
        /// Parsed text parts.
        parts: Vec<TextPart>,
    },
    /// `scene <bg> [with …]`.
    Scene {
        /// Background asset id.
        bg: String,
        /// Optional transition.
        with: Option<Transition>,
    },
    /// `show <actor> <expr> [at <slot>] [with …]`.
    Show {
        /// Actor id.
        actor: String,
        /// Expression name.
        expression: String,
        /// Slot name, if written.
        slot: Option<String>,
        /// Optional transition.
        with: Option<Transition>,
    },
    /// `hide <actor> [with …]`.
    Hide {
        /// Actor id.
        actor: String,
        /// Optional transition.
        with: Option<Transition>,
    },
    /// `play music <asset> [fade ms]`.
    PlayMusic {
        /// Asset id.
        asset: String,
        /// Fade duration ms.
        fade_ms: Option<i64>,
    },
    /// `stop music [fade ms]`.
    StopMusic {
        /// Fade duration ms.
        fade_ms: Option<i64>,
    },
    /// `play sound <asset> [on ch] [fade ms]`.
    PlaySound {
        /// Asset id.
        asset: String,
        /// Channel number.
        channel: i64,
        /// Fade duration ms.
        fade_ms: Option<i64>,
    },
    /// `set <var> = <expr>`.
    Set {
        /// Target variable (f. or sf. scope).
        var: String,
        /// Value expression.
        expr: Expr,
    },
    /// `if <expr>:` with optional else body.
    If {
        /// Condition.
        cond: Expr,
        /// Then body.
        then: Vec<Stmt>,
        /// Else body.
        els: Vec<Stmt>,
    },
    /// `menu:` choice block.
    Menu {
        /// Choices.
        choices: Vec<Choice>,
    },
    /// `jump <label>`.
    Jump(String),
    /// `call <label>`.
    Call(String),
    /// `return`.
    Return,
    /// `commit`.
    Commit,
    /// `nosave`.
    Nosave,
    /// `saveok`.
    Saveok,
    /// `end`.
    End,
}

impl Stmt {
    /// Whether this statement transfers control away and so
    /// can end a block or a choice branch.
    pub fn is_transfer(&self) -> bool {
        matches!(self, Stmt::Jump(_) | Stmt::Return | Stmt::End)
            || matches!(self, Stmt::Menu { choices } if choices.iter().all(|c| body_transfers(&c.body)))
    }
}

/// Whether a statement list ends in a transfer.
pub fn body_transfers(body: &[Stmt]) -> bool {
    body.last().is_some_and(Stmt::is_transfer)
}

/// One labelled block.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// Label name.
    pub label: String,
    /// Anchor heading, if the label carries one.
    pub heading: Option<String>,
    /// Statements in source order.
    pub statements: Vec<Stmt>,
}

/// A parsed project (one or more source files merged).
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// Project title, if declared.
    pub title: Option<String>,
    /// Project seed for seeded variation.
    pub seed: u64,
    /// State declarations, in declaration order.
    pub decls: Vec<Decl>,
    /// Actor declarations.
    pub actors: Vec<Actor>,
    /// Transition aliases: name -> (base name, duration ms).
    pub transition_aliases: Vec<(String, String, i64)>,
    /// Named styles: name -> ordered pairs.
    pub styles: Vec<(String, Vec<(String, String)>)>,
    /// Blocks in source order.
    pub blocks: Vec<Block>,
}

#[derive(Clone)]
struct Line {
    indent: usize,
    text: String,
    number: usize,
}

/// Parse a whole project from `(file name, source)` pairs.
pub fn parse_project(files: &[(&str, &str)]) -> LvnResult<Project> {
    if files.len() > FILES_MAX {
        return refuse("TooManyStatements", "project exceeds file bound");
    }
    let mut project = Project {
        title: None,
        seed: 0,
        decls: Vec::new(),
        actors: Vec::new(),
        transition_aliases: Vec::new(),
        styles: Vec::new(),
        blocks: Vec::new(),
    };
    let mut format_seen = false;
    for (name, source) in files {
        parse_file(name, source, &mut project, &mut format_seen)?;
    }
    if !format_seen {
        return refuse("UnsupportedFormat", "missing @format lvn-script/1");
    }
    if project.blocks.len() > BLOCKS_MAX {
        return refuse("TooManyStatements", "project exceeds block bound");
    }
    Ok(project)
}

fn parse_file(
    name: &str,
    source: &str,
    project: &mut Project,
    format_seen: &mut bool,
) -> LvnResult<()> {
    if source.len() > SOURCE_BYTES_MAX {
        return refuse("SourceTooLarge", format!("file '{name}' exceeds 1 MiB"));
    }
    let mut lines: Vec<Line> = Vec::new();
    for (idx, raw) in source.lines().enumerate() {
        let no_comment = strip_comment(raw);
        let text = no_comment.trim_end();
        if text.trim().is_empty() {
            continue;
        }
        let indent = text.len() - text.trim_start_matches(' ').len();
        if text[..indent].contains('\t') {
            return refuse(
                "MalformedDocument",
                format!("tab indentation, line {}", idx + 1),
            );
        }
        lines.push(Line {
            indent,
            text: text.trim().to_string(),
            number: idx + 1,
        });
    }
    let mut cursor = FileCursor { lines, pos: 0 };
    cursor.parse_into(project, format_seen)
}

fn strip_comment(raw: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in raw.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '#' if !in_string => return &raw[..i],
            _ => {}
        }
    }
    raw
}

struct FileCursor {
    lines: Vec<Line>,
    pos: usize,
}

impl FileCursor {
    fn peek(&self) -> Option<&Line> {
        self.lines.get(self.pos)
    }

    fn parse_into(&mut self, project: &mut Project, format_seen: &mut bool) -> LvnResult<()> {
        while let Some(line) = self.peek() {
            if line.indent == 0 && line.text.starts_with('@') {
                self.parse_directive(project, format_seen)?;
            } else if line.indent == 0 && line.text.starts_with('*') {
                self.parse_block(project)?;
            } else {
                return refuse(
                    "MalformedDocument",
                    format!("unexpected line {}: '{}'", line.number, line.text),
                );
            }
        }
        Ok(())
    }

    fn parse_directive(&mut self, project: &mut Project, format_seen: &mut bool) -> LvnResult<()> {
        let line = self.lines[self.pos].clone_text();
        self.pos += 1;
        let mut words = SplitWords::new(&line);
        match words.next() {
            Some("@format") => {
                let value = words.next().unwrap_or("");
                if value != "lvn-script/1" {
                    return refuse("UnsupportedFormat", format!("@format {value}"));
                }
                *format_seen = true;
                Ok(())
            }
            Some("@title") => {
                project.title = Some(parse_string_literal(words.rest())?);
                Ok(())
            }
            Some("@seed") => {
                let raw = words.next().unwrap_or("");
                project.seed = raw
                    .parse::<u64>()
                    .map_err(|_| LvnError::new("MalformedDocument", format!("@seed {raw}")))?;
                Ok(())
            }
            Some("@state") => self.parse_state(project),
            Some("@actor") => {
                let id = words.next().unwrap_or("").to_string();
                check_ident(&id)?;
                self.parse_actor(project, id)
            }
            Some("@transitions") => self.parse_transitions(project),
            Some("@styles") => self.parse_styles(project),
            Some(other) => refuse("MalformedDocument", format!("unknown directive {other}")),
            None => refuse("MalformedDocument", "empty directive"),
        }
    }

    fn directive_body(&mut self) -> Vec<Line> {
        let mut body = Vec::new();
        while let Some(line) = self.peek() {
            if line.indent == 0 {
                break;
            }
            body.push(Line {
                indent: line.indent,
                text: line.text.clone(),
                number: line.number,
            });
            self.pos += 1;
        }
        body
    }

    fn parse_state(&mut self, project: &mut Project) -> LvnResult<()> {
        for line in self.directive_body() {
            project.decls.push(parse_decl(&line.text)?);
        }
        Ok(())
    }

    fn parse_actor(&mut self, project: &mut Project, id: String) -> LvnResult<()> {
        let mut actor = Actor {
            id,
            expressions: Vec::new(),
            color: None,
        };
        for line in self.directive_body() {
            if let Some(rest) = line.text.strip_prefix("expressions:") {
                for name in rest.split(',') {
                    let name = name.trim();
                    check_ident(name)?;
                    actor.expressions.push(name.to_string());
                }
            } else if let Some(rest) = line.text.strip_prefix("color:") {
                actor.color = Some(parse_string_literal(rest.trim())?);
            } else {
                return refuse(
                    "MalformedDocument",
                    format!("actor property '{}'", line.text),
                );
            }
        }
        project.actors.push(actor);
        Ok(())
    }

    fn parse_transitions(&mut self, project: &mut Project) -> LvnResult<()> {
        for line in self.directive_body() {
            // alias = base(int)
            let Some(eq) = line.text.find('=') else {
                return refuse(
                    "MalformedDocument",
                    format!("transition alias '{}'", line.text),
                );
            };
            let name = line.text[..eq].trim().to_string();
            check_ident(&name)?;
            let rhs = line.text[eq + 1..].trim();
            let trans = parse_transition(rhs)?;
            let duration = trans
                .duration_ms
                .ok_or_else(|| LvnError::new("MalformedDocument", "alias needs a duration"))?;
            project
                .transition_aliases
                .push((name, trans.name, duration));
        }
        Ok(())
    }

    fn parse_styles(&mut self, project: &mut Project) -> LvnResult<()> {
        for line in self.directive_body() {
            let Some(colon) = line.text.find(':') else {
                return refuse("MalformedDocument", format!("style '{}'", line.text));
            };
            let name = line.text[..colon].trim().to_string();
            check_ident(&name)?;
            let mut pairs = Vec::new();
            for pair in line.text[colon + 1..].split(',') {
                let Some(eq) = pair.find('=') else {
                    return refuse("MalformedDocument", format!("style pair '{pair}'"));
                };
                pairs.push((
                    pair[..eq].trim().to_string(),
                    pair[eq + 1..].trim().to_string(),
                ));
            }
            project.styles.push((name, pairs));
        }
        Ok(())
    }

    fn parse_block(&mut self, project: &mut Project) -> LvnResult<()> {
        let line = self.lines[self.pos].clone_text();
        self.pos += 1;
        let rest = line[1..].trim();
        let (label, heading) = match rest.split_once('|') {
            Some((name, heading)) => (
                name.trim().to_string(),
                Some(parse_string_literal(heading.trim())?),
            ),
            None => (rest.to_string(), None),
        };
        check_ident(&label)?;
        let body_lines = self.directive_body();
        let base = body_lines.first().map(|l| l.indent).unwrap_or(1);
        let mut cursor = StmtCursor {
            lines: body_lines,
            pos: 0,
        };
        let statements = cursor.parse_statements(base, 0)?;
        if cursor.pos != cursor.lines.len() {
            return refuse("MalformedDocument", "unparsed block content");
        }
        project.blocks.push(Block {
            label,
            heading,
            statements,
        });
        Ok(())
    }
}

impl Line {
    fn clone_text(&self) -> String {
        self.text.clone()
    }
}

fn parse_decl(text: &str) -> LvnResult<Decl> {
    // scope.name: type = literal [shared]
    let mut rest = text.trim();
    let mut shared = false;
    if let Some(stripped) = rest.strip_suffix(" shared") {
        shared = true;
        rest = stripped.trim_end();
    }
    let (head, default_raw) = match rest.split_once('=') {
        Some((h, d)) => (h.trim(), Some(d.trim())),
        None => (rest, None),
    };
    let Some((var, ty_raw)) = head.split_once(':') else {
        return refuse("MalformedDocument", format!("state declaration '{text}'"));
    };
    let var = var.trim();
    check_var_name(var)?;
    let ty = match ty_raw.trim() {
        "int" => TypeName::Int,
        "float" => TypeName::Float,
        "string" => TypeName::Str,
        "bool" => TypeName::Bool,
        other => return refuse("TypeMismatch", format!("unknown type '{other}'")),
    };
    let default = match default_raw {
        Some(raw) => parse_literal(raw)?,
        None => match ty {
            TypeName::Int => Literal::Int(0),
            TypeName::Float => Literal::Float(0.0),
            TypeName::Str => Literal::Str(String::new()),
            TypeName::Bool => Literal::Bool(false),
        },
    };
    if default.type_name() != ty {
        return refuse("TypeMismatch", format!("default for {var} is not {ty_raw}"));
    }
    Ok(Decl {
        name: var.to_string(),
        ty,
        default,
        shared,
    })
}

/// Validate a source identifier (no compiler-reserved `$`).
pub fn check_ident(name: &str) -> LvnResult<()> {
    let mut chars = name.chars();
    let valid = !name.is_empty()
        && !name.contains('$')
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if valid {
        Ok(())
    } else {
        refuse("MalformedDocument", format!("bad identifier '{name}'"))
    }
}

/// Validate a scoped variable name (`f.x`, `sf.x`, `tf.x`).
pub fn check_var_name(var: &str) -> LvnResult<()> {
    let Some((scope, name)) = var.split_once('.') else {
        return refuse(
            "MalformedDocument",
            format!("variable '{var}' lacks a scope"),
        );
    };
    if !matches!(scope, "f" | "sf" | "tf") {
        return refuse(
            "MalformedDocument",
            format!("variable '{var}' has bad scope"),
        );
    }
    if name.starts_with("__") {
        return refuse(
            "ReservedName",
            format!("variable '{var}' is compiler-reserved"),
        );
    }
    check_ident(name)
}

/// Parse a literal: int, float, string, or bool.
pub fn parse_literal(raw: &str) -> LvnResult<Literal> {
    let raw = raw.trim();
    if raw.starts_with('"') {
        return Ok(Literal::Str(parse_string_literal(raw)?));
    }
    match raw {
        "true" => return Ok(Literal::Bool(true)),
        "false" => return Ok(Literal::Bool(false)),
        _ => {}
    }
    if let Ok(v) = raw.parse::<i64>() {
        return Ok(Literal::Int(v));
    }
    if raw.chars().any(|c| c == '.' || c == 'e' || c == 'E')
        && let Ok(v) = raw.parse::<f64>()
        && v.is_finite()
    {
        return Ok(Literal::Float(v));
    }
    refuse("MalformedDocument", format!("bad literal '{raw}'"))
}

/// Parse a double-quoted string literal, decoding the escapes
/// `\" \\ \n \t \{`. `\{` decodes to the ESCAPED_BRACE sentinel
/// so the text-part parser can keep it literal.
pub fn parse_string_literal(raw: &str) -> LvnResult<String> {
    let raw = raw.trim();
    if raw.len() > STRING_BYTES_MAX {
        return refuse("MalformedDocument", "string literal exceeds bound");
    }
    if !raw.starts_with('"') {
        return refuse("MalformedDocument", format!("expected string, got '{raw}'"));
    }
    let mut out = String::new();
    let mut chars = raw[1..].chars().peekable();
    loop {
        match chars.next() {
            None => return refuse("MalformedDocument", "unterminated string"),
            Some('"') => {
                if chars.peek().is_some() {
                    return refuse("MalformedDocument", "content after string");
                }
                return Ok(out);
            }
            Some('\\') => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('{') => out.push(ESCAPED_BRACE),
                _ => return refuse("MalformedDocument", "bad string escape"),
            },
            Some(ch) => out.push(ch),
        }
    }
}

/// Split a line into whitespace-separated words, keeping
/// quoted strings intact as single words.
pub struct SplitWords<'a> {
    rest: &'a str,
}

impl<'a> SplitWords<'a> {
    /// New splitter over a line.
    pub fn new(text: &'a str) -> Self {
        SplitWords { rest: text.trim() }
    }

    /// The un-split remainder.
    pub fn rest(&self) -> &'a str {
        self.rest
    }
}

impl<'a> Iterator for SplitWords<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        if self.rest.is_empty() {
            return None;
        }
        if self.rest.starts_with('"') {
            let mut escaped = false;
            for (i, ch) in self.rest.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    let word = &self.rest[..=i];
                    self.rest = self.rest[i + 1..].trim_start();
                    return Some(word);
                }
            }
            let word = self.rest;
            self.rest = "";
            return Some(word);
        }
        match self.rest.find(char::is_whitespace) {
            Some(i) => {
                let word = &self.rest[..i];
                self.rest = self.rest[i..].trim_start();
                Some(word)
            }
            None => {
                let word = self.rest;
                self.rest = "";
                Some(word)
            }
        }
    }
}

struct StmtCursor {
    lines: Vec<Line>,
    pos: usize,
}

impl StmtCursor {
    fn parse_statements(&mut self, indent: usize, depth: usize) -> LvnResult<Vec<Stmt>> {
        if depth > NESTING_MAX {
            return refuse("NestingTooDeep", "statement nesting exceeds bound");
        }
        let mut out = Vec::new();
        while self.pos < self.lines.len() {
            let line = &self.lines[self.pos];
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return refuse(
                    "MalformedDocument",
                    format!("unexpected indent, line {}", line.number),
                );
            }
            let text = line.text.clone();
            self.pos += 1;
            out.push(self.parse_statement(&text, indent, depth)?);
        }
        Ok(out)
    }

    fn deeper_lines(&mut self, indent: usize) -> (Vec<Line>, usize) {
        let mut body = Vec::new();
        while self.pos < self.lines.len() && self.lines[self.pos].indent > indent {
            body.push(Line {
                indent: self.lines[self.pos].indent,
                text: self.lines[self.pos].text.clone(),
                number: self.lines[self.pos].number,
            });
            self.pos += 1;
        }
        let base = body.first().map(|l| l.indent).unwrap_or(indent + 1);
        (body, base)
    }

    fn parse_nested(&mut self, indent: usize, depth: usize) -> LvnResult<Vec<Stmt>> {
        let (body, base) = self.deeper_lines(indent);
        let mut cursor = StmtCursor {
            lines: body,
            pos: 0,
        };
        cursor.parse_statements(base, depth + 1)
    }

    fn parse_statement(&mut self, text: &str, indent: usize, depth: usize) -> LvnResult<Stmt> {
        let mut words = SplitWords::new(text);
        let first = words.next().unwrap_or("");
        match first {
            "scene" => {
                let bg = need_ident(&mut words)?;
                let with = parse_with(&mut words)?;
                Ok(Stmt::Scene { bg, with })
            }
            "show" => {
                let actor = need_ident(&mut words)?;
                let expression = need_ident(&mut words)?;
                let mut slot = None;
                let mut with = None;
                loop {
                    match words.next() {
                        None => break,
                        Some("at") => slot = Some(parse_slot(&mut words)?),
                        Some("with") => {
                            with = Some(parse_transition(words.rest())?);
                            break;
                        }
                        Some(other) => {
                            return refuse("MalformedDocument", format!("show: '{other}'"));
                        }
                    }
                }
                Ok(Stmt::Show {
                    actor,
                    expression,
                    slot,
                    with,
                })
            }
            "hide" => {
                let actor = need_ident(&mut words)?;
                let with = parse_with(&mut words)?;
                Ok(Stmt::Hide { actor, with })
            }
            "play" => self.parse_play(&mut words),
            "stop" => {
                match words.next() {
                    Some("music") => {}
                    other => {
                        return refuse("MalformedDocument", format!("stop: '{other:?}'"));
                    }
                }
                let fade_ms = parse_fade(&mut words)?;
                Ok(Stmt::StopMusic { fade_ms })
            }
            "set" => {
                let var = words.next().unwrap_or("").to_string();
                check_var_name(&var)?;
                if words.next() != Some("=") {
                    return refuse("MalformedDocument", "set: missing '='");
                }
                let expr = parse_expr(words.rest())?;
                Ok(Stmt::Set { var, expr })
            }
            "if" => {
                let raw = text.strip_prefix("if ").unwrap_or("");
                let raw = raw.strip_suffix(':').unwrap_or(raw);
                let cond = parse_expr(raw.trim())?;
                let then = self.parse_nested(indent, depth)?;
                let mut els = Vec::new();
                if self.pos < self.lines.len()
                    && self.lines[self.pos].indent == indent
                    && self.lines[self.pos].text == "else:"
                {
                    self.pos += 1;
                    els = self.parse_nested(indent, depth)?;
                }
                Ok(Stmt::If { cond, then, els })
            }
            "menu:" => {
                let choices = self.parse_menu(indent, depth)?;
                Ok(Stmt::Menu { choices })
            }
            "jump" => Ok(Stmt::Jump(need_ident(&mut words)?)),
            "call" => Ok(Stmt::Call(need_ident(&mut words)?)),
            "return" => Ok(Stmt::Return),
            "commit" => Ok(Stmt::Commit),
            "nosave" => Ok(Stmt::Nosave),
            "saveok" => Ok(Stmt::Saveok),
            "end" => Ok(Stmt::End),
            _ if first.starts_with('"') => {
                let parts = parse_text_parts(&parse_string_literal(text)?)?;
                Ok(Stmt::Say {
                    speaker: None,
                    expression: None,
                    parts,
                })
            }
            _ => {
                // speaker say line: <ident> [<expression>] "text"
                check_ident(first)?;
                let second = words.next().unwrap_or("");
                let (expression, literal) = if second.starts_with('"') {
                    (None, parse_string_literal(second)?)
                } else {
                    check_ident(second)?;
                    (
                        Some(second.to_string()),
                        parse_string_literal(words.rest())?,
                    )
                };
                let parts = parse_text_parts(&literal)?;
                Ok(Stmt::Say {
                    speaker: Some(first.to_string()),
                    expression,
                    parts,
                })
            }
        }
    }

    fn parse_play(&mut self, words: &mut SplitWords<'_>) -> LvnResult<Stmt> {
        match words.next() {
            Some("music") => {
                let asset = need_ident(words)?;
                let fade_ms = parse_fade(words)?;
                Ok(Stmt::PlayMusic { asset, fade_ms })
            }
            Some("sound") => {
                let asset = need_ident(words)?;
                let mut channel = 0i64;
                let mut fade_ms = None;
                loop {
                    match words.next() {
                        None => break,
                        Some("on") => {
                            channel = parse_int_word(words, "channel")?;
                        }
                        Some("fade") => {
                            fade_ms = Some(parse_int_word(words, "fade")?);
                        }
                        Some(other) => {
                            return refuse("MalformedDocument", format!("play sound: '{other}'"));
                        }
                    }
                }
                Ok(Stmt::PlaySound {
                    asset,
                    channel,
                    fade_ms,
                })
            }
            other => refuse("MalformedDocument", format!("play: '{other:?}'")),
        }
    }

    fn parse_menu(&mut self, indent: usize, depth: usize) -> LvnResult<Vec<Choice>> {
        if depth + 1 > NESTING_MAX {
            return refuse("NestingTooDeep", "menu nesting exceeds bound");
        }
        let mut choices = Vec::new();
        while self.pos < self.lines.len() && self.lines[self.pos].indent > indent {
            let header = self.lines[self.pos].clone();
            self.pos += 1;
            let (text, cond) = parse_choice_header(&header.text)?;
            // A choice body is everything deeper than the header
            // line itself; the next header sits at header depth.
            let (body_lines, base) = self.deeper_lines(header.indent);
            let mut cursor = StmtCursor {
                lines: body_lines,
                pos: 0,
            };
            let body = cursor.parse_statements(base, depth + 1)?;
            choices.push(Choice { text, cond, body });
        }
        if choices.is_empty() {
            return refuse("MalformedDocument", "menu with no choices");
        }
        Ok(choices)
    }
}

fn need_ident(words: &mut SplitWords<'_>) -> LvnResult<String> {
    let word = words.next().unwrap_or("");
    check_ident(word)?;
    Ok(word.to_string())
}

fn parse_int_word(words: &mut SplitWords<'_>, what: &str) -> LvnResult<i64> {
    let raw = words.next().unwrap_or("");
    raw.parse::<i64>()
        .map_err(|_| LvnError::new("MalformedDocument", format!("{what}: '{raw}'")))
}

fn parse_fade(words: &mut SplitWords<'_>) -> LvnResult<Option<i64>> {
    match words.next() {
        None => Ok(None),
        Some("fade") => Ok(Some(parse_int_word(words, "fade")?)),
        Some(other) => refuse("MalformedDocument", format!("expected fade, got '{other}'")),
    }
}

fn parse_slot(words: &mut SplitWords<'_>) -> LvnResult<String> {
    let word = words.next().unwrap_or("");
    match word {
        "left" | "center" | "right" => Ok(word.to_string()),
        other if other.starts_with('s') && other[1..].parse::<u32>().is_ok_and(|n| n >= 4) => {
            Ok(other.to_string())
        }
        other => refuse("MalformedDocument", format!("bad slot '{other}'")),
    }
}

/// Parse a `with` clause at the tail of a staging statement.
pub fn parse_with(words: &mut SplitWords<'_>) -> LvnResult<Option<Transition>> {
    match words.next() {
        None => Ok(None),
        Some("with") => Ok(Some(parse_transition(words.rest())?)),
        Some(other) => refuse(
            "MalformedDocument",
            format!("expected 'with', got '{other}'"),
        ),
    }
}

/// Parse `name` or `name(int)`.
pub fn parse_transition(raw: &str) -> LvnResult<Transition> {
    let raw = raw.trim();
    match raw.split_once('(') {
        Some((name, rest)) => {
            let name = name.trim();
            check_ident(name)?;
            let digits = rest.strip_suffix(')').unwrap_or("");
            let duration_ms = digits
                .trim()
                .parse::<i64>()
                .map_err(|_| LvnError::new("MalformedDocument", format!("transition '{raw}'")))?;
            Ok(Transition {
                name: name.to_string(),
                duration_ms: Some(duration_ms),
            })
        }
        None => {
            check_ident(raw)?;
            Ok(Transition {
                name: raw.to_string(),
                duration_ms: None,
            })
        }
    }
}

fn parse_choice_header(text: &str) -> LvnResult<(String, Option<Expr>)> {
    // "text" [if <expr>]:
    let trimmed = text.trim().strip_suffix(':').unwrap_or(text.trim());
    let mut words = SplitWords::new(trimmed);
    let literal_word = words.next().unwrap_or("");
    let text = parse_string_literal(literal_word)?;
    let cond = match words.next() {
        None => None,
        Some("if") => Some(parse_expr(words.rest())?),
        Some(other) => {
            return refuse("MalformedDocument", format!("choice header: '{other}'"));
        }
    };
    Ok((text, cond))
}

/// Parse say-text content into text parts: pace marks,
/// interpolation, ruby, and seeded-variation constructs.
pub fn parse_text_parts(content: &str) -> LvnResult<Vec<TextPart>> {
    let mut parts = Vec::new();
    let mut plain = String::new();
    let chars: Vec<char> = content.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == ESCAPED_BRACE {
            plain.push('{');
            i += 1;
            continue;
        }
        if chars[i] != '{' {
            plain.push(chars[i]);
            i += 1;
            continue;
        }
        // Find the matching close brace (constructs don't nest,
        // except ruby bodies, handled by recursion below).
        let start = i;
        let mut j = i + 1;
        let mut inner = String::new();
        while j < chars.len() && chars[j] != '}' {
            inner.push(chars[j]);
            j += 1;
        }
        if j >= chars.len() {
            return refuse("MalformedDocument", "unterminated '{' in say text");
        }
        if !plain.is_empty() {
            parts.push(TextPart::Plain(std::mem::take(&mut plain)));
        }
        i = j + 1;
        if let Some(part) = parse_construct(&inner, &chars, &mut i, start)? {
            parts.push(part)
        }
        let _ = start;
    }
    if !plain.is_empty() {
        parts.push(TextPart::Plain(plain));
    }
    Ok(parts)
}

fn parse_construct(
    inner: &str,
    chars: &[char],
    i: &mut usize,
    _start: usize,
) -> LvnResult<Option<TextPart>> {
    let inner = inner.trim();
    match inner {
        "w" => return Ok(Some(TextPart::Wait(None))),
        "nw" => return Ok(Some(TextPart::NoWait)),
        "p" => return Ok(Some(TextPart::Page)),
        "/ruby" => return refuse("MalformedDocument", "stray {/ruby}"),
        _ => {}
    }
    if let Some(ms) = inner.strip_prefix("w=") {
        let ms = ms
            .trim()
            .parse::<i64>()
            .map_err(|_| LvnError::new("MalformedDocument", format!("{{w={ms}}}")))?;
        return Ok(Some(TextPart::Wait(Some(ms))));
    }
    if let Some(reading) = inner.strip_prefix("ruby=") {
        let reading = parse_string_literal(reading.trim())?;
        // Body runs to the matching {/ruby}.
        let mut body = String::new();
        let mut k = *i;
        let mut found = false;
        while k < chars.len() {
            if chars[k] == '{' {
                let mut m = k + 1;
                let mut tag = String::new();
                while m < chars.len() && chars[m] != '}' {
                    tag.push(chars[m]);
                    m += 1;
                }
                if tag.trim() == "/ruby" {
                    found = true;
                    *i = m + 1;
                    break;
                }
            }
            body.push(chars[k]);
            k += 1;
        }
        if !found {
            return refuse("MalformedDocument", "ruby without {/ruby}");
        }
        return Ok(Some(TextPart::Ruby(reading, parse_text_parts(&body)?)));
    }
    if let Some(rest) = inner.strip_prefix("cycle:") {
        return Ok(Some(TextPart::Cycle(parse_alternatives(rest)?)));
    }
    if let Some(rest) = inner.strip_prefix("shuffle:") {
        return Ok(Some(TextPart::Shuffle(parse_alternatives(rest)?)));
    }
    // Anything else inside braces is an interpolation expr.
    Ok(Some(TextPart::Interp(parse_expr(inner)?)))
}

fn parse_alternatives(rest: &str) -> LvnResult<Vec<String>> {
    let mut out = Vec::new();
    for piece in rest.split('|') {
        out.push(parse_string_literal(piece.trim())?);
    }
    if out.is_empty() || out.len() > ALTERNATIVES_MAX {
        return refuse("MalformedDocument", "variation alternatives out of bounds");
    }
    Ok(out)
}

/// Parse an expression with the grammar's precedence chain.
pub fn parse_expr(raw: &str) -> LvnResult<Expr> {
    let tokens = lex_expr(raw)?;
    let mut parser = ExprParser {
        tokens,
        pos: 0,
        depth: 0,
    };
    let expr = parser.parse_or()?;
    if parser.pos != parser.tokens.len() {
        return refuse(
            "MalformedDocument",
            format!("expression trailing tokens: '{raw}'"),
        );
    }
    Ok(expr)
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Int(i64),
    Float(f64),
    Str(String),
    Ident(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
}

fn lex_expr(raw: &str) -> LvnResult<Vec<Tok>> {
    let chars: Vec<char> = raw.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        match ch {
            '(' => {
                tokens.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Tok::RParen);
                i += 1;
            }
            ',' => {
                tokens.push(Tok::Comma);
                i += 1;
            }
            '"' => {
                let mut j = i + 1;
                let mut raw_lit = String::from("\"");
                while j < chars.len() && chars[j] != '"' {
                    if chars[j] == '\\' && j + 1 < chars.len() {
                        raw_lit.push(chars[j]);
                        j += 1;
                    }
                    raw_lit.push(chars[j]);
                    j += 1;
                }
                if j >= chars.len() {
                    return refuse("MalformedDocument", "unterminated string in expression");
                }
                raw_lit.push('"');
                tokens.push(Tok::Str(parse_string_literal(&raw_lit)?));
                i = j + 1;
            }
            '0'..='9' => {
                let mut j = i;
                let mut text = String::new();
                while j < chars.len()
                    && (chars[j].is_ascii_digit()
                        || matches!(chars[j], '.' | 'e' | 'E' | '+' | '-'))
                {
                    if matches!(chars[j], '+' | '-')
                        && !matches!(text.chars().last(), Some('e' | 'E'))
                    {
                        break;
                    }
                    text.push(chars[j]);
                    j += 1;
                }
                match parse_literal(&text)? {
                    Literal::Int(v) => tokens.push(Tok::Int(v)),
                    Literal::Float(v) => tokens.push(Tok::Float(v)),
                    _ => return refuse("MalformedDocument", "bad numeric literal"),
                }
                i = j;
            }
            _ if ch.is_ascii_alphabetic() || ch == '_' => {
                let mut j = i;
                let mut text = String::new();
                while j < chars.len()
                    && (chars[j].is_ascii_alphanumeric() || matches!(chars[j], '_' | '.'))
                {
                    text.push(chars[j]);
                    j += 1;
                }
                tokens.push(Tok::Ident(text));
                i = j;
            }
            _ => {
                let two: String = chars[i..].iter().take(2).collect();
                let (op, len) = match two.as_str() {
                    "==" => ("==", 2),
                    "!=" => ("!=", 2),
                    "<=" => ("<=", 2),
                    ">=" => (">=", 2),
                    _ => match ch {
                        '+' => ("+", 1),
                        '-' => ("-", 1),
                        '*' => ("*", 1),
                        '/' => ("/", 1),
                        '%' => ("%", 1),
                        '<' => ("<", 1),
                        '>' => (">", 1),
                        _ => {
                            return refuse(
                                "MalformedDocument",
                                format!("bad character '{ch}' in expression"),
                            );
                        }
                    },
                };
                tokens.push(Tok::Op(op));
                i += len;
            }
        }
    }
    Ok(tokens)
}

struct ExprParser {
    tokens: Vec<Tok>,
    pos: usize,
    depth: usize,
}

impl ExprParser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn parse_or(&mut self) -> LvnResult<Expr> {
        let mut lhs = self.parse_and()?;
        while self.peek() == Some(&Tok::Ident("or".into())) {
            self.pos += 1;
            let rhs = self.parse_and()?;
            lhs = Expr::Bin(Box::new(lhs), BinOp::Or, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> LvnResult<Expr> {
        let mut lhs = self.parse_not()?;
        while self.peek() == Some(&Tok::Ident("and".into())) {
            self.pos += 1;
            let rhs = self.parse_not()?;
            lhs = Expr::Bin(Box::new(lhs), BinOp::And, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_not(&mut self) -> LvnResult<Expr> {
        if self.peek() == Some(&Tok::Ident("not".into())) {
            self.pos += 1;
            self.depth += 1;
            if self.depth > EXPR_DEPTH_MAX {
                return refuse("NestingTooDeep", "expression depth exceeds bound");
            }
            let inner = self.parse_not()?;
            self.depth -= 1;
            return Ok(Expr::Not(Box::new(inner)));
        }
        self.parse_cmp()
    }

    fn parse_cmp(&mut self) -> LvnResult<Expr> {
        let lhs = self.parse_add()?;
        let op = match self.peek() {
            Some(Tok::Op("==")) => Some(BinOp::Eq),
            Some(Tok::Op("!=")) => Some(BinOp::Ne),
            Some(Tok::Op("<")) => Some(BinOp::Lt),
            Some(Tok::Op("<=")) => Some(BinOp::Le),
            Some(Tok::Op(">")) => Some(BinOp::Gt),
            Some(Tok::Op(">=")) => Some(BinOp::Ge),
            _ => None,
        };
        match op {
            Some(op) => {
                self.pos += 1;
                let rhs = self.parse_add()?;
                Ok(Expr::Bin(Box::new(lhs), op, Box::new(rhs)))
            }
            None => Ok(lhs),
        }
    }

    fn parse_add(&mut self) -> LvnResult<Expr> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("+")) => BinOp::Add,
                Some(Tok::Op("-")) => BinOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_mul()?;
            lhs = Expr::Bin(Box::new(lhs), op, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> LvnResult<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("*")) => BinOp::Mul,
                Some(Tok::Op("/")) => BinOp::Div,
                Some(Tok::Op("%")) => BinOp::Mod,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_unary()?;
            lhs = Expr::Bin(Box::new(lhs), op, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> LvnResult<Expr> {
        if self.peek() == Some(&Tok::Op("-")) {
            self.pos += 1;
            self.depth += 1;
            if self.depth > EXPR_DEPTH_MAX {
                return refuse("NestingTooDeep", "expression depth exceeds bound");
            }
            let inner = self.parse_unary()?;
            self.depth -= 1;
            return Ok(Expr::Neg(Box::new(inner)));
        }
        self.parse_atom()
    }

    fn parse_atom(&mut self) -> LvnResult<Expr> {
        match self.peek().cloned() {
            Some(Tok::Int(v)) => {
                self.pos += 1;
                Ok(Expr::Lit(Literal::Int(v)))
            }
            Some(Tok::Float(v)) => {
                self.pos += 1;
                Ok(Expr::Lit(Literal::Float(v)))
            }
            Some(Tok::Str(s)) => {
                self.pos += 1;
                Ok(Expr::Lit(Literal::Str(s)))
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                self.depth += 1;
                if self.depth > EXPR_DEPTH_MAX {
                    return refuse("NestingTooDeep", "expression depth exceeds bound");
                }
                let inner = self.parse_or()?;
                self.depth -= 1;
                if self.peek() != Some(&Tok::RParen) {
                    return refuse("MalformedDocument", "expression: missing ')'");
                }
                self.pos += 1;
                Ok(inner)
            }
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                match name.as_str() {
                    "true" => Ok(Expr::Lit(Literal::Bool(true))),
                    "false" => Ok(Expr::Lit(Literal::Bool(false))),
                    "len" | "min" | "max" | "clamp" => self.parse_builtin(&name),
                    _ => {
                        check_var_name(&name)?;
                        Ok(Expr::Var(name))
                    }
                }
            }
            other => refuse("MalformedDocument", format!("expression atom: {other:?}")),
        }
    }

    fn parse_builtin(&mut self, name: &str) -> LvnResult<Expr> {
        if self.peek() != Some(&Tok::LParen) {
            return refuse("MalformedDocument", format!("builtin {name} needs '('"));
        }
        self.pos += 1;
        let mut args = Vec::new();
        if self.peek() != Some(&Tok::RParen) {
            loop {
                args.push(self.parse_or()?);
                match self.peek() {
                    Some(Tok::Comma) => self.pos += 1,
                    _ => break,
                }
            }
        }
        if self.peek() != Some(&Tok::RParen) {
            return refuse("MalformedDocument", "builtin: missing ')'");
        }
        self.pos += 1;
        let name: &'static str = match name {
            "len" => "len",
            "min" => "min",
            "max" => "max",
            _ => "clamp",
        };
        Ok(Expr::Call(name, args))
    }
}
