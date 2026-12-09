//! Sandboxed expression language for DDU bindings and colour rules (PRD "DDU composer", NFR-22).
//!
//! This is a minimal in-house parser rather than a general-purpose crate so that the sandbox
//! is easy to audit: there is no I/O, no variables, no loops, no user-defined functions and
//! no recursion, and every expression is bounded in size at parse time.
//!
//! # Grammar
//!
//! ```text
//! expr     := binary(0)
//! binary   := unary ( OP binary(prec(OP) + 1) )*      (precedence climbing, left-assoc)
//! unary    := ( "-" | "!" ) unary | primary
//! primary  := NUMBER | "true" | "false" | IDENT | IDENT "(" args? ")" | "(" expr ")"
//! args     := expr ( "," expr )*
//!
//! NUMBER   := [0-9]* "."? [0-9]* ( [eE] [+-]? [0-9]+ )?
//! IDENT    := [A-Za-z_][A-Za-z0-9_]*
//! ```
//!
//! Binary operators from lowest to highest precedence:
//!
//! | Precedence | Operators |
//! | --- | --- |
//! | 1 | `\|\|` |
//! | 2 | `&&` |
//! | 3 | `==` `!=` |
//! | 4 | `<` `<=` `>` `>=` |
//! | 5 | `+` `-` |
//! | 6 | `*` `/` `%` |
//!
//! Functions: `min(a, ...)`, `max(a, ...)` (one or more arguments), `clamp(x, lo, hi)`,
//! `abs(x)`, `round(x)` (half away from zero), `floor(x)`, `ceil(x)`, `if(cond, a, b)`.
//!
//! # Semantics
//!
//! Every value is an `f64`; booleans are `1.0` and `0.0`, and any non-zero value is true.
//! `&&`, `||` and `if` short-circuit, so `if(x != 0, y / x, 0)` never divides by zero.
//! Evaluation yields `None` ("missing") when an identifier is not published by the
//! [`ValueSource`], when any intermediate result is not finite (division by zero, NaN), or
//! when `clamp` gets `lo > hi`. Evaluation never panics.
//!
//! # Limits
//!
//! * [`MAX_SOURCE_LEN`]: source length in bytes.
//! * [`MAX_NODES`]: number of AST nodes (numbers, identifiers, operators and calls).
//! * [`MAX_DEPTH`]: AST depth, and nesting of parentheses, unary operators and calls.
//!
//! Together they bound both parse and evaluation time and stack use.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::BuildHasher;
use std::str::FromStr;

/// Maximum expression source length, in bytes.
pub const MAX_SOURCE_LEN: usize = 1024;
/// Maximum number of AST nodes in one expression.
pub const MAX_NODES: usize = 256;
/// Maximum AST depth and maximum nesting of parentheses, unary operators and calls.
pub const MAX_DEPTH: usize = 32;

/// Supplies identifier values during evaluation.
///
/// The app maps raw SDK variable names (`FuelLevel`, `dcBrakeBias`) and derived metric names
/// (`fuel_per_lap`) onto this trait. Return `None` when the current car does not publish the
/// value; non-finite values are treated as missing too.
pub trait ValueSource {
    /// Returns the current value of `ident`, or `None` if it is not available.
    fn value(&self, ident: &str) -> Option<f64>;
}

impl<T: ValueSource + ?Sized> ValueSource for &T {
    fn value(&self, ident: &str) -> Option<f64> {
        (**self).value(ident)
    }
}

impl<S: BuildHasher> ValueSource for HashMap<String, f64, S> {
    fn value(&self, ident: &str) -> Option<f64> {
        self.get(ident).copied()
    }
}

impl ValueSource for BTreeMap<String, f64> {
    fn value(&self, ident: &str) -> Option<f64> {
        self.get(ident).copied()
    }
}

/// A [`ValueSource`] that publishes nothing: every identifier is missing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoValues;

impl ValueSource for NoValues {
    fn value(&self, _ident: &str) -> Option<f64> {
        None
    }
}

/// Adapts a closure into a [`ValueSource`].
#[derive(Debug, Clone, Copy)]
pub struct FnSource<F>(pub F);

impl<F: Fn(&str) -> Option<f64>> ValueSource for FnSource<F> {
    fn value(&self, ident: &str) -> Option<f64> {
        (self.0)(ident)
    }
}

/// A parse error with the byte offset in the source where it was detected, so the editor can
/// flag it.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{kind} (at byte {position})")]
#[non_exhaustive]
pub struct ParseError {
    /// Byte offset into the source. Equal to the source length for "unexpected end" errors.
    pub position: usize,
    /// What went wrong.
    pub kind: ParseErrorKind,
}

impl ParseError {
    /// Creates a parse error at `position`.
    #[must_use]
    pub fn new(position: usize, kind: ParseErrorKind) -> Self {
        Self { position, kind }
    }
}

/// The kind of a [`ParseError`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ParseErrorKind {
    /// The source is empty or only whitespace.
    #[error("expression is empty")]
    Empty,
    /// The source is longer than [`MAX_SOURCE_LEN`].
    #[error("expression is longer than {max} bytes")]
    TooLong {
        /// The limit.
        max: usize,
    },
    /// A character that is not part of the language.
    #[error("unexpected character '{0}'")]
    UnexpectedChar(char),
    /// A one-character spelling of a two-character operator, such as `=` for `==`.
    #[error("'{found}' is not an operator, did you mean '{suggestion}'?")]
    IncompleteOperator {
        /// What was written.
        found: &'static str,
        /// The operator that was probably meant.
        suggestion: &'static str,
    },
    /// A malformed or non-finite number literal.
    #[error("invalid number")]
    InvalidNumber,
    /// A token in a position where it is not allowed.
    #[error("unexpected {found}, expected {expected}")]
    UnexpectedToken {
        /// Description of the token found.
        found: String,
        /// Description of what was expected.
        expected: &'static str,
    },
    /// The source ended too early.
    #[error("unexpected end of expression, expected {expected}")]
    UnexpectedEnd {
        /// Description of what was expected.
        expected: &'static str,
    },
    /// A call to a function that does not exist.
    #[error("unknown function '{0}'")]
    UnknownFunction(String),
    /// A function called with the wrong number of arguments.
    #[error("'{function}' takes {expected} argument(s), found {found}")]
    WrongArity {
        /// Function name.
        function: &'static str,
        /// Accepted argument count, in words.
        expected: &'static str,
        /// Arguments given.
        found: usize,
    },
    /// A raw or derived binding name that is not a valid identifier.
    #[error("'{0}' is not a valid variable name")]
    InvalidName(String),
    /// More than [`MAX_NODES`] AST nodes.
    #[error("expression has more than {max} parts")]
    TooManyNodes {
        /// The limit.
        max: usize,
    },
    /// Deeper than [`MAX_DEPTH`].
    #[error("expression is nested deeper than {max} levels")]
    TooDeep {
        /// The limit.
        max: usize,
    },
}

/// Returns true if `name` matches `[A-Za-z_][A-Za-z0-9_]*`.
#[must_use]
pub fn is_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinaryOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

impl BinaryOp {
    fn precedence(self) -> u8 {
        match self {
            Self::Or => 1,
            Self::And => 2,
            Self::Eq | Self::Ne => 3,
            Self::Lt | Self::Le | Self::Gt | Self::Ge => 4,
            Self::Add | Self::Sub => 5,
            Self::Mul | Self::Div | Self::Rem => 6,
        }
    }

    fn from_token(tok: Tok<'_>) -> Option<Self> {
        Some(match tok {
            Tok::OrOr => Self::Or,
            Tok::AndAnd => Self::And,
            Tok::EqEq => Self::Eq,
            Tok::Ne => Self::Ne,
            Tok::Lt => Self::Lt,
            Tok::Le => Self::Le,
            Tok::Gt => Self::Gt,
            Tok::Ge => Self::Ge,
            Tok::Plus => Self::Add,
            Tok::Minus => Self::Sub,
            Tok::Star => Self::Mul,
            Tok::Slash => Self::Div,
            Tok::Percent => Self::Rem,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Func {
    Min,
    Max,
    Clamp,
    Abs,
    Round,
    Floor,
    Ceil,
    If,
}

impl Func {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "min" => Self::Min,
            "max" => Self::Max,
            "clamp" => Self::Clamp,
            "abs" => Self::Abs,
            "round" => Self::Round,
            "floor" => Self::Floor,
            "ceil" => Self::Ceil,
            "if" => Self::If,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Min => "min",
            Self::Max => "max",
            Self::Clamp => "clamp",
            Self::Abs => "abs",
            Self::Round => "round",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::If => "if",
        }
    }

    /// Checks the argument count; on failure returns the accepted count in words.
    fn check_arity(self, found: usize) -> Result<(), &'static str> {
        match self {
            Self::Min | Self::Max if found == 0 => Err("at least 1"),
            Self::Min | Self::Max => Ok(()),
            Self::Clamp | Self::If if found != 3 => Err("3"),
            Self::Abs | Self::Round | Self::Floor | Self::Ceil if found != 1 => Err("1"),
            _ => Ok(()),
        }
    }
}

/// AST node. Crate-private: the public surface is [`Expr`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Number(f64),
    Ident(String),
    Unary(UnaryOp, Box<Node>),
    Binary(BinaryOp, Box<Node>, Box<Node>),
    Call(Func, Vec<Node>),
}

/// A parsed, validated expression. Parse once with [`Expr::parse`], evaluate many times with
/// [`Expr::evaluate`].
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    source: String,
    root: Node,
    identifiers: Vec<String>,
    node_count: usize,
}

impl Expr {
    /// Parses `source`, enforcing [`MAX_SOURCE_LEN`], [`MAX_NODES`] and [`MAX_DEPTH`].
    ///
    /// # Errors
    ///
    /// Returns a [`ParseError`] with the byte position of the first problem.
    pub fn parse(source: &str) -> Result<Self, ParseError> {
        if source.len() > MAX_SOURCE_LEN {
            return Err(ParseError::new(
                MAX_SOURCE_LEN,
                ParseErrorKind::TooLong {
                    max: MAX_SOURCE_LEN,
                },
            ));
        }
        let tokens = lex(source)?;
        if tokens.is_empty() {
            return Err(ParseError::new(0, ParseErrorKind::Empty));
        }
        let mut parser = Parser {
            tokens,
            index: 0,
            end: source.len(),
            nodes: 0,
            nesting: 0,
            identifiers: Vec::new(),
        };
        let parsed = parser.expression(0)?;
        if let Some(token) = parser.peek() {
            return Err(unexpected(
                token,
                "an operator or the end of the expression",
            ));
        }
        Ok(Self {
            source: source.to_owned(),
            root: parsed.node,
            identifiers: parser.identifiers,
            node_count: parser.nodes,
        })
    }

    /// The source text this expression was parsed from.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Identifiers referenced by the expression, deduplicated, in order of first appearance.
    /// The UI uses this to check whether the current car publishes every input.
    #[must_use]
    pub fn identifiers(&self) -> &[String] {
        &self.identifiers
    }

    /// Number of AST nodes (at most [`MAX_NODES`]).
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.node_count
    }

    /// Evaluates the expression. Returns `None` ("missing") if an identifier is missing or a
    /// result is not finite. Never panics.
    pub fn evaluate<S: ValueSource + ?Sized>(&self, source: &S) -> Option<f64> {
        eval(&self.root, source)
    }

    /// Evaluates the expression as a condition: `Some(true)` for any non-zero value.
    pub fn evaluate_bool<S: ValueSource + ?Sized>(&self, source: &S) -> Option<bool> {
        self.evaluate(source).map(truthy)
    }

    #[cfg(test)]
    pub(crate) fn from_node_for_tests(root: Node) -> Self {
        Self {
            source: String::new(),
            root,
            identifiers: Vec::new(),
            node_count: 0,
        }
    }
}

impl FromStr for Expr {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

fn truthy(value: f64) -> bool {
    value != 0.0
}

fn from_bool(value: bool) -> f64 {
    if value { 1.0 } else { 0.0 }
}

fn eval<S: ValueSource + ?Sized>(node: &Node, source: &S) -> Option<f64> {
    let value = match node {
        Node::Number(n) => *n,
        Node::Ident(name) => source.value(name)?,
        Node::Unary(UnaryOp::Neg, operand) => -eval(operand, source)?,
        Node::Unary(UnaryOp::Not, operand) => from_bool(!truthy(eval(operand, source)?)),
        Node::Binary(BinaryOp::And, lhs, rhs) => {
            from_bool(truthy(eval(lhs, source)?) && truthy(eval(rhs, source)?))
        }
        Node::Binary(BinaryOp::Or, lhs, rhs) => {
            from_bool(truthy(eval(lhs, source)?) || truthy(eval(rhs, source)?))
        }
        Node::Binary(op, lhs, rhs) => {
            let a = eval(lhs, source)?;
            let b = eval(rhs, source)?;
            match op {
                BinaryOp::Add => a + b,
                BinaryOp::Sub => a - b,
                BinaryOp::Mul => a * b,
                BinaryOp::Div => a / b,
                BinaryOp::Rem => a % b,
                BinaryOp::Eq => from_bool(a == b),
                BinaryOp::Ne => from_bool(a != b),
                BinaryOp::Lt => from_bool(a < b),
                BinaryOp::Le => from_bool(a <= b),
                BinaryOp::Gt => from_bool(a > b),
                BinaryOp::Ge => from_bool(a >= b),
                // Handled above; kept total so a hand-built AST can never panic.
                BinaryOp::And | BinaryOp::Or => return None,
            }
        }
        Node::Call(func, args) => call(*func, args, source)?,
    };
    // Rejects inf and NaN from division by zero, overflow or a non-finite source value.
    value.is_finite().then_some(value)
}

fn call<S: ValueSource + ?Sized>(func: Func, args: &[Node], source: &S) -> Option<f64> {
    match (func, args) {
        (Func::If, [cond, then, otherwise]) => {
            if truthy(eval(cond, source)?) {
                eval(then, source)
            } else {
                eval(otherwise, source)
            }
        }
        (Func::Min | Func::Max, [first, rest @ ..]) => {
            let mut acc = eval(first, source)?;
            for arg in rest {
                let v = eval(arg, source)?;
                acc = if func == Func::Min {
                    acc.min(v)
                } else {
                    acc.max(v)
                };
            }
            Some(acc)
        }
        (Func::Clamp, [x, lo, hi]) => {
            let (x, lo, hi) = (eval(x, source)?, eval(lo, source)?, eval(hi, source)?);
            // f64::clamp panics when lo > hi; treat that as missing instead.
            (lo <= hi).then(|| x.max(lo).min(hi))
        }
        (Func::Abs, [x]) => Some(eval(x, source)?.abs()),
        (Func::Round, [x]) => Some(eval(x, source)?.round()),
        (Func::Floor, [x]) => Some(eval(x, source)?.floor()),
        (Func::Ceil, [x]) => Some(eval(x, source)?.ceil()),
        // Wrong arity is rejected at parse time; a hand-built AST is just "missing".
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok<'a> {
    Num(f64),
    Ident(&'a str),
    LParen,
    RParen,
    Comma,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Bang,
    Lt,
    Le,
    Gt,
    Ge,
    EqEq,
    Ne,
    AndAnd,
    OrOr,
}

#[derive(Debug, Clone, Copy)]
struct Token<'a> {
    tok: Tok<'a>,
    pos: usize,
}

fn describe(tok: Tok<'_>) -> String {
    match tok {
        Tok::Num(_) => "number".to_owned(),
        Tok::Ident(name) => format!("name '{name}'"),
        Tok::LParen => "'('".to_owned(),
        Tok::RParen => "')'".to_owned(),
        Tok::Comma => "','".to_owned(),
        Tok::Plus => "'+'".to_owned(),
        Tok::Minus => "'-'".to_owned(),
        Tok::Star => "'*'".to_owned(),
        Tok::Slash => "'/'".to_owned(),
        Tok::Percent => "'%'".to_owned(),
        Tok::Bang => "'!'".to_owned(),
        Tok::Lt => "'<'".to_owned(),
        Tok::Le => "'<='".to_owned(),
        Tok::Gt => "'>'".to_owned(),
        Tok::Ge => "'>='".to_owned(),
        Tok::EqEq => "'=='".to_owned(),
        Tok::Ne => "'!='".to_owned(),
        Tok::AndAnd => "'&&'".to_owned(),
        Tok::OrOr => "'||'".to_owned(),
    }
}

fn unexpected(token: Token<'_>, expected: &'static str) -> ParseError {
    ParseError::new(
        token.pos,
        ParseErrorKind::UnexpectedToken {
            found: describe(token.tok),
            expected,
        },
    )
}

fn lex(src: &str) -> Result<Vec<Token<'_>>, ParseError> {
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let start = i;
        let next = bytes.get(i + 1).copied();
        let (tok, len) = match b {
            b' ' | b'\t' | b'\n' | b'\r' => {
                i += 1;
                continue;
            }
            b'0'..=b'9' | b'.' => {
                let end = scan_number(bytes, i);
                let value = src
                    .get(start..end)
                    .and_then(|text| text.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| ParseError::new(start, ParseErrorKind::InvalidNumber))?;
                (Tok::Num(value), end - start)
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let mut end = i + 1;
                while bytes
                    .get(end)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                {
                    end += 1;
                }
                // Only ASCII bytes were consumed, so this slice is on char boundaries.
                let name = src
                    .get(start..end)
                    .ok_or_else(|| ParseError::new(start, ParseErrorKind::InvalidNumber))?;
                (Tok::Ident(name), end - start)
            }
            b'(' => (Tok::LParen, 1),
            b')' => (Tok::RParen, 1),
            b',' => (Tok::Comma, 1),
            b'+' => (Tok::Plus, 1),
            b'-' => (Tok::Minus, 1),
            b'*' => (Tok::Star, 1),
            b'/' => (Tok::Slash, 1),
            b'%' => (Tok::Percent, 1),
            b'<' if next == Some(b'=') => (Tok::Le, 2),
            b'<' => (Tok::Lt, 1),
            b'>' if next == Some(b'=') => (Tok::Ge, 2),
            b'>' => (Tok::Gt, 1),
            b'!' if next == Some(b'=') => (Tok::Ne, 2),
            b'!' => (Tok::Bang, 1),
            b'=' if next == Some(b'=') => (Tok::EqEq, 2),
            b'&' if next == Some(b'&') => (Tok::AndAnd, 2),
            b'|' if next == Some(b'|') => (Tok::OrOr, 2),
            b'=' | b'&' | b'|' => {
                let (found, suggestion) = match b {
                    b'=' => ("=", "=="),
                    b'&' => ("&", "&&"),
                    _ => ("|", "||"),
                };
                return Err(ParseError::new(
                    start,
                    ParseErrorKind::IncompleteOperator { found, suggestion },
                ));
            }
            _ => {
                let c = src
                    .get(start..)
                    .and_then(|rest| rest.chars().next())
                    .unwrap_or(char::REPLACEMENT_CHARACTER);
                return Err(ParseError::new(start, ParseErrorKind::UnexpectedChar(c)));
            }
        };
        tokens.push(Token { tok, pos: start });
        i += len;
    }
    Ok(tokens)
}

/// Returns the end offset of the number literal starting at `start`.
fn scan_number(bytes: &[u8], start: usize) -> usize {
    let digits = |mut i: usize| {
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let mut i = digits(start);
    if bytes.get(i) == Some(&b'.') {
        i = digits(i + 1);
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if bytes.get(j).is_some_and(u8::is_ascii_digit) {
            i = digits(j);
        }
    }
    i
}

// ---------------------------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------------------------

struct Parsed {
    node: Node,
    depth: usize,
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    index: usize,
    end: usize,
    nodes: usize,
    nesting: usize,
    identifiers: Vec<String>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<Token<'a>> {
        self.tokens.get(self.index).copied()
    }

    fn bump(&mut self) -> Option<Token<'a>> {
        let token = self.peek();
        if token.is_some() {
            self.index += 1;
        }
        token
    }

    fn end_error(&self, expected: &'static str) -> ParseError {
        ParseError::new(self.end, ParseErrorKind::UnexpectedEnd { expected })
    }

    /// Counts one node and checks the node and depth limits.
    fn make(&mut self, node: Node, depth: usize, pos: usize) -> Result<Parsed, ParseError> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(ParseError::new(
                pos,
                ParseErrorKind::TooManyNodes { max: MAX_NODES },
            ));
        }
        if depth > MAX_DEPTH {
            return Err(too_deep(pos));
        }
        Ok(Parsed { node, depth })
    }

    /// Bounds parser recursion so deeply nested input cannot overflow the stack.
    fn enter(&mut self, pos: usize) -> Result<(), ParseError> {
        self.nesting += 1;
        if self.nesting > MAX_DEPTH {
            return Err(too_deep(pos));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.nesting = self.nesting.saturating_sub(1);
    }

    fn expression(&mut self, min_precedence: u8) -> Result<Parsed, ParseError> {
        let mut lhs = self.unary()?;
        while let Some(token) = self.peek() {
            let Some(op) = BinaryOp::from_token(token.tok) else {
                break;
            };
            let precedence = op.precedence();
            if precedence < min_precedence {
                break;
            }
            self.index += 1;
            let rhs = self.expression(precedence + 1)?;
            let depth = 1 + lhs.depth.max(rhs.depth);
            lhs = self.make(
                Node::Binary(op, Box::new(lhs.node), Box::new(rhs.node)),
                depth,
                token.pos,
            )?;
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Parsed, ParseError> {
        let Some(token) = self.peek() else {
            return Err(self.end_error("a value"));
        };
        let op = match token.tok {
            Tok::Minus => UnaryOp::Neg,
            Tok::Bang => UnaryOp::Not,
            _ => return self.primary(),
        };
        self.index += 1;
        self.enter(token.pos)?;
        let operand = self.unary()?;
        self.leave();
        self.make(
            Node::Unary(op, Box::new(operand.node)),
            operand.depth + 1,
            token.pos,
        )
    }

    fn primary(&mut self) -> Result<Parsed, ParseError> {
        let Some(token) = self.bump() else {
            return Err(self.end_error("a value"));
        };
        match token.tok {
            Tok::Num(value) => self.make(Node::Number(value), 1, token.pos),
            Tok::Ident("true") => self.make(Node::Number(1.0), 1, token.pos),
            Tok::Ident("false") => self.make(Node::Number(0.0), 1, token.pos),
            Tok::Ident(name) => {
                if matches!(
                    self.peek(),
                    Some(Token {
                        tok: Tok::LParen,
                        ..
                    })
                ) {
                    return self.call(name, token.pos);
                }
                if !self.identifiers.iter().any(|known| known == name) {
                    self.identifiers.push(name.to_owned());
                }
                self.make(Node::Ident(name.to_owned()), 1, token.pos)
            }
            Tok::LParen => {
                self.enter(token.pos)?;
                let inner = self.expression(0)?;
                match self.bump() {
                    Some(Token {
                        tok: Tok::RParen, ..
                    }) => {}
                    Some(other) => return Err(unexpected(other, "')'")),
                    None => return Err(self.end_error("')'")),
                }
                self.leave();
                Ok(inner)
            }
            _ => Err(unexpected(token, "a value")),
        }
    }

    fn call(&mut self, name: &str, pos: usize) -> Result<Parsed, ParseError> {
        let func = Func::from_name(name).ok_or_else(|| {
            ParseError::new(pos, ParseErrorKind::UnknownFunction(name.to_owned()))
        })?;
        // Consume '('; the caller checked it is there.
        self.index += 1;
        self.enter(pos)?;
        let mut args = Vec::new();
        let mut depth = 0;
        if matches!(
            self.peek(),
            Some(Token {
                tok: Tok::RParen,
                ..
            })
        ) {
            self.index += 1;
        } else {
            loop {
                let arg = self.expression(0)?;
                depth = depth.max(arg.depth);
                args.push(arg.node);
                match self.bump() {
                    Some(Token {
                        tok: Tok::Comma, ..
                    }) => {}
                    Some(Token {
                        tok: Tok::RParen, ..
                    }) => break,
                    Some(other) => return Err(unexpected(other, "',' or ')'")),
                    None => return Err(self.end_error("',' or ')'")),
                }
            }
        }
        self.leave();
        func.check_arity(args.len()).map_err(|expected| {
            ParseError::new(
                pos,
                ParseErrorKind::WrongArity {
                    function: func.name(),
                    expected,
                    found: args.len(),
                },
            )
        })?;
        self.make(Node::Call(func, args), depth + 1, pos)
    }
}

fn too_deep(pos: usize) -> ParseError {
    ParseError::new(pos, ParseErrorKind::TooDeep { max: MAX_DEPTH })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn source() -> BTreeMap<String, f64> {
        [
            ("x", 4.0),
            ("y", 0.0),
            ("fuel_per_lap", 2.5),
            ("FuelLevel", 10.0),
            ("dcTractionControl", 3.0),
            ("nan_value", f64::NAN),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
    }

    fn eval_str(text: &str) -> Option<f64> {
        Expr::parse(text).unwrap().evaluate(&source())
    }

    fn error_kind(text: &str) -> ParseErrorKind {
        Expr::parse(text).unwrap_err().kind
    }

    #[test]
    fn multiplication_binds_tighter_than_addition() {
        assert_eq!(eval_str("1 + 2 * 3"), Some(7.0));
    }

    #[test]
    fn parentheses_override_precedence() {
        assert_eq!(eval_str("(1 + 2) * 3"), Some(9.0));
    }

    #[test]
    fn subtraction_is_left_associative() {
        assert_eq!(eval_str("10 - 4 - 3"), Some(3.0));
        assert_eq!(eval_str("64 / 4 / 2"), Some(8.0));
    }

    #[test]
    fn comparison_binds_looser_than_arithmetic() {
        assert_eq!(eval_str("1 + 2 * 3 == 7"), Some(1.0));
        assert_eq!(eval_str("x * 2 > 7 && x < 5"), Some(1.0));
    }

    #[test]
    fn and_binds_tighter_than_or() {
        assert_eq!(eval_str("1 || 0 && 0"), Some(1.0));
        assert_eq!(eval_str("(1 || 0) && 0"), Some(0.0));
    }

    #[test]
    fn unary_operators_apply() {
        assert_eq!(eval_str("-x * 2"), Some(-8.0));
        assert_eq!(eval_str("!0"), Some(1.0));
        assert_eq!(eval_str("!!x"), Some(1.0));
        assert_eq!(eval_str("--x"), Some(4.0));
        assert_eq!(eval_str("!x == 0"), Some(1.0));
    }

    #[test]
    fn remainder_and_comparisons() {
        assert_eq!(eval_str("7 % 3"), Some(1.0));
        assert_eq!(eval_str("2 <= 2"), Some(1.0));
        assert_eq!(eval_str("2 >= 3"), Some(0.0));
        assert_eq!(eval_str("2 != 3"), Some(1.0));
    }

    #[test]
    fn booleans_are_one_and_zero() {
        assert_eq!(eval_str("true + true"), Some(2.0));
        assert_eq!(eval_str("false"), Some(0.0));
    }

    #[test]
    fn number_literals_parse() {
        assert_eq!(eval_str("1.5e2"), Some(150.0));
        assert_eq!(eval_str(".5"), Some(0.5));
        assert_eq!(eval_str("2E-1"), Some(0.2));
    }

    #[test]
    fn functions_evaluate() {
        assert_eq!(eval_str("min(3, x, 9)"), Some(3.0));
        assert_eq!(eval_str("max(3, x, 1)"), Some(4.0));
        assert_eq!(eval_str("min(5)"), Some(5.0));
        assert_eq!(eval_str("clamp(x, 0, 2)"), Some(2.0));
        assert_eq!(eval_str("clamp(-x, 0, 2)"), Some(0.0));
        assert_eq!(eval_str("abs(-2.5)"), Some(2.5));
        assert_eq!(eval_str("round(2.5)"), Some(3.0));
        assert_eq!(eval_str("round(-2.5)"), Some(-3.0));
        assert_eq!(eval_str("floor(2.7)"), Some(2.0));
        assert_eq!(eval_str("ceil(2.1)"), Some(3.0));
        assert_eq!(eval_str("if(x > 3, 10, 20)"), Some(10.0));
        assert_eq!(eval_str("if(x > 5, 10, 20)"), Some(20.0));
    }

    #[test]
    fn clamp_with_inverted_bounds_is_missing() {
        assert_eq!(eval_str("clamp(1, 5, 0)"), None);
    }

    #[test]
    fn derived_metric_expression_evaluates() {
        assert_eq!(eval_str("FuelLevel / fuel_per_lap"), Some(4.0));
    }

    #[test]
    fn missing_identifier_is_missing() {
        assert_eq!(eval_str("unknown_var + 1"), None);
    }

    #[test]
    fn non_finite_source_value_is_missing() {
        assert_eq!(eval_str("nan_value"), None);
    }

    #[test]
    fn division_by_zero_is_missing() {
        assert_eq!(eval_str("x / y"), None);
        assert_eq!(eval_str("x % 0"), None);
        assert_eq!(eval_str("0 / 0"), None);
    }

    #[test]
    fn overflow_is_missing() {
        assert_eq!(eval_str("1e308 * 10"), None);
    }

    #[test]
    fn if_short_circuits_the_untaken_branch() {
        assert_eq!(eval_str("if(y != 0, x / y, -1)"), Some(-1.0));
        assert_eq!(eval_str("if(1, 2, unknown_var)"), Some(2.0));
    }

    #[test]
    fn logical_operators_short_circuit() {
        assert_eq!(eval_str("0 && unknown_var"), Some(0.0));
        assert_eq!(eval_str("1 || unknown_var"), Some(1.0));
        assert_eq!(eval_str("1 && unknown_var"), None);
    }

    #[test]
    fn identifiers_are_deduplicated_in_order() {
        let expr = Expr::parse("min(FuelLevel, x) / FuelLevel + if(true, y, x)").unwrap();
        assert_eq!(expr.identifiers(), ["FuelLevel", "x", "y"]);
    }

    #[test]
    fn function_names_without_call_are_identifiers() {
        let expr = Expr::parse("min + 1").unwrap();
        assert_eq!(expr.identifiers(), ["min"]);
    }

    #[test]
    fn empty_source_is_rejected() {
        assert_eq!(error_kind("   "), ParseErrorKind::Empty);
    }

    #[test]
    fn unknown_function_is_rejected_with_position() {
        let err = Expr::parse("1 + sqrt(4)").unwrap_err();
        assert_eq!(err.position, 4);
        assert_eq!(err.kind, ParseErrorKind::UnknownFunction("sqrt".to_owned()));
    }

    #[test]
    fn wrong_arity_is_rejected() {
        assert!(matches!(
            error_kind("clamp(1, 2)"),
            ParseErrorKind::WrongArity {
                function: "clamp",
                found: 2,
                ..
            }
        ));
        assert!(matches!(
            error_kind("max()"),
            ParseErrorKind::WrongArity {
                function: "max",
                ..
            }
        ));
    }

    #[test]
    fn single_equals_suggests_double() {
        let err = Expr::parse("x = 1").unwrap_err();
        assert_eq!(err.position, 2);
        assert!(matches!(
            err.kind,
            ParseErrorKind::IncompleteOperator {
                suggestion: "==",
                ..
            }
        ));
    }

    #[test]
    fn unexpected_character_is_reported() {
        assert_eq!(error_kind("x $ 1"), ParseErrorKind::UnexpectedChar('$'));
        assert_eq!(error_kind("x é"), ParseErrorKind::UnexpectedChar('é'));
    }

    #[test]
    fn unbalanced_parentheses_are_rejected() {
        let err = Expr::parse("(1 + 2").unwrap_err();
        assert_eq!(err.position, 6);
        assert!(matches!(err.kind, ParseErrorKind::UnexpectedEnd { .. }));
        assert!(matches!(
            error_kind("1 + 2)"),
            ParseErrorKind::UnexpectedToken { .. }
        ));
    }

    #[test]
    fn trailing_operator_is_rejected() {
        assert!(matches!(
            error_kind("1 +"),
            ParseErrorKind::UnexpectedEnd { .. }
        ));
    }

    #[test]
    fn invalid_numbers_are_rejected() {
        assert_eq!(error_kind("."), ParseErrorKind::InvalidNumber);
        assert_eq!(error_kind("1e999"), ParseErrorKind::InvalidNumber);
    }

    #[test]
    fn too_long_source_is_rejected() {
        let text = "1".repeat(MAX_SOURCE_LEN + 1);
        assert!(matches!(error_kind(&text), ParseErrorKind::TooLong { .. }));
    }

    #[test]
    fn deep_parentheses_are_rejected_without_overflow() {
        let text = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        assert!(matches!(error_kind(&text), ParseErrorKind::TooDeep { .. }));
    }

    #[test]
    fn deep_unary_chain_is_rejected_without_overflow() {
        let text = format!("{}1", "-".repeat(900));
        assert!(matches!(error_kind(&text), ParseErrorKind::TooDeep { .. }));
    }

    #[test]
    fn long_binary_chain_is_rejected_by_depth_limit() {
        let text = vec!["1"; 100].join("+");
        assert!(matches!(error_kind(&text), ParseErrorKind::TooDeep { .. }));
    }

    #[test]
    fn wide_expression_is_rejected_by_node_limit() {
        let text = format!("max({})", vec!["1"; 300].join(","));
        assert!(matches!(
            error_kind(&text),
            ParseErrorKind::TooManyNodes { .. }
        ));
    }

    #[test]
    fn is_identifier_accepts_sdk_and_derived_names() {
        assert!(is_identifier("dcTractionControl2"));
        assert!(is_identifier("_x"));
        assert!(is_identifier("fuel_per_lap"));
        assert!(!is_identifier("2x"));
        assert!(!is_identifier(""));
        assert!(!is_identifier("a-b"));
    }

    fn token_soup() -> impl Strategy<Value = String> {
        let token = prop_oneof![
            Just("("),
            Just(")"),
            Just(","),
            Just("+"),
            Just("-"),
            Just("*"),
            Just("/"),
            Just("%"),
            Just("!"),
            Just("&&"),
            Just("||"),
            Just("<"),
            Just("<="),
            Just(">"),
            Just(">="),
            Just("=="),
            Just("!="),
            Just("min("),
            Just("max("),
            Just("clamp("),
            Just("abs("),
            Just("round("),
            Just("if("),
            Just("x"),
            Just("y"),
            Just("missing"),
            Just("nan_value"),
            Just("0"),
            Just("1"),
            Just("2.5"),
            Just("1e308"),
            Just("true"),
            Just(" "),
        ];
        prop::collection::vec(token, 0..80).prop_map(|parts| parts.concat())
    }

    fn arb_node() -> impl Strategy<Value = Node> {
        let leaf = prop_oneof![
            any::<f64>().prop_map(Node::Number),
            prop_oneof![Just("x"), Just("y"), Just("missing"), Just("nan_value")]
                .prop_map(|s| Node::Ident(s.to_owned())),
        ];
        leaf.prop_recursive(8, 128, 4, |inner| {
            let unary = prop_oneof![Just(UnaryOp::Neg), Just(UnaryOp::Not)];
            let binary = prop_oneof![
                Just(BinaryOp::Or),
                Just(BinaryOp::And),
                Just(BinaryOp::Eq),
                Just(BinaryOp::Ne),
                Just(BinaryOp::Lt),
                Just(BinaryOp::Le),
                Just(BinaryOp::Gt),
                Just(BinaryOp::Ge),
                Just(BinaryOp::Add),
                Just(BinaryOp::Sub),
                Just(BinaryOp::Mul),
                Just(BinaryOp::Div),
                Just(BinaryOp::Rem),
            ];
            let func = prop_oneof![
                Just(Func::Min),
                Just(Func::Max),
                Just(Func::Clamp),
                Just(Func::Abs),
                Just(Func::Round),
                Just(Func::Floor),
                Just(Func::Ceil),
                Just(Func::If),
            ];
            prop_oneof![
                (unary, inner.clone()).prop_map(|(op, n)| Node::Unary(op, Box::new(n))),
                (binary, inner.clone(), inner.clone()).prop_map(|(op, a, b)| Node::Binary(
                    op,
                    Box::new(a),
                    Box::new(b)
                )),
                // Any argument count, including counts the parser would reject.
                (func, prop::collection::vec(inner, 0..5))
                    .prop_map(|(f, args)| Node::Call(f, args)),
            ]
        })
    }

    proptest! {
        #[test]
        fn parsing_arbitrary_strings_never_panics(text in ".{0,200}") {
            if let Ok(expr) = Expr::parse(&text) {
                let _ = expr.evaluate(&source());
            }
        }

        #[test]
        fn parsing_token_soup_never_panics(text in token_soup()) {
            if let Ok(expr) = Expr::parse(&text) {
                prop_assert!(expr.node_count() <= MAX_NODES);
                let value = expr.evaluate(&source());
                prop_assert!(value.is_none_or(f64::is_finite));
            }
        }

        #[test]
        fn evaluating_arbitrary_asts_never_panics(node in arb_node()) {
            let value = Expr::from_node_for_tests(node).evaluate(&source());
            prop_assert!(value.is_none_or(f64::is_finite));
        }
    }
}
