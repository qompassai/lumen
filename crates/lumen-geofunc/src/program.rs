//! The programme text model: a tree-sitter-python parse of a programme,
//! shared by the validator, the parameter mechanism, and the probe.
//!
//! tree-sitter is a concrete-syntax parser: deterministic, bounded, and
//! free of any interpreter dependency (DESIGN section 5). Byte ranges on
//! nodes are UTF-8 byte offsets into the source, which is exactly the
//! span currency the publisher's parameter mechanism uses (DESIGN
//! section 7).

use tree_sitter::{Node, Parser, Tree};

/// A parsed programme text.
pub struct Program {
    source: String,
    tree: Tree,
}

impl Program {
    /// Parse programme text. tree-sitter always produces a tree; a text
    /// with syntax errors yields a tree carrying ERROR nodes, which
    /// [`Program::has_error`] reports — parsing itself never fails here.
    pub fn parse(source: &str) -> Program {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_python::LANGUAGE.into())
            .expect("tree-sitter-python grammar loads");
        let tree = parser
            .parse(source, None)
            .expect("tree-sitter returns a tree for any input");
        Program { source: source.to_string(), tree }
    }

    /// The source text, byte-exact.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The source as bytes (span arithmetic is byte arithmetic).
    pub fn bytes(&self) -> &[u8] {
        self.source.as_bytes()
    }

    /// The parse tree.
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// The root (`module`) node.
    pub fn root(&self) -> Node<'_> {
        self.tree.root_node()
    }

    /// True when the tree carries a syntax error anywhere.
    pub fn has_error(&self) -> bool {
        self.tree.root_node().has_error()
    }

    /// The source text a node spans.
    pub fn text<'a>(&'a self, node: Node<'a>) -> &'a str {
        node.utf8_text(self.bytes()).unwrap_or("")
    }

    /// Every descendant of `node` (including itself), pre-order.
    pub fn walk<'a>(&self, node: Node<'a>) -> Vec<Node<'a>> {
        let mut out = Vec::new();
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            out.push(n);
            let mut cursor = n.walk();
            let children: Vec<Node<'a>> = n.children(&mut cursor).collect();
            for child in children.into_iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    /// The named children of a node.
    pub fn children<'a>(&self, node: Node<'a>) -> Vec<Node<'a>> {
        let mut cursor = node.walk();
        node.named_children(&mut cursor).collect()
    }

    /// The top-level statements of the module.
    pub fn top_level(&self) -> Vec<Node<'_>> {
        self.children(self.root())
    }

    /// The statements directly under a block node (the module root, a
    /// function body), with `expression_statement` wrappers unwrapped:
    /// tree-sitter-python wraps statement-level assignments and calls in
    /// an `expression_statement` node.
    pub fn statements<'a>(&self, block: Node<'a>) -> Vec<Node<'a>> {
        let mut out = Vec::new();
        for child in self.children(block) {
            if child.kind() == "expression_statement" {
                out.extend(self.children(child));
            } else {
                out.push(child);
            }
        }
        out
    }
}

/// The first syntax-error node in the tree, if any (for diagnostics).
pub fn first_error<'a>(program: &'a Program) -> Option<Node<'a>> {
    program
        .walk(program.root())
        .into_iter()
        .find(|n| n.kind() == "ERROR" || n.is_missing())
}
