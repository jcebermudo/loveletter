//! The tree a program is parsed into.

use crate::diagnostic::Span;
use std::fmt;

#[derive(Default)]
pub struct Program {
    pub records: Vec<Record>,
    pub agents: Vec<Agent>,
}

impl Program {
    pub fn record(&self, name: &str) -> Option<&Record> {
        self.records.iter().find(|r| r.name.text == name)
    }

    pub fn agent(&self, name: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.name.text == name)
    }
}

#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

pub struct Record {
    pub name: Name,
    pub fields: Vec<Field>,
}

/// A name with a type: a record's field or an agent's input.
pub struct Field {
    pub name: Name,
    pub ty: TypeName,
}

/// A type as written in the program.
#[derive(Clone, Debug)]
pub struct TypeName {
    pub ty: Type,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    Text,
    Number,
    Bool,
    List(Box<Type>),
    Record(String),
    /// What an agent without `->` returns.
    Nothing,
    /// Not worked out yet, as in `[]`, or already reported as a problem.
    Unknown,
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Type::Text => write!(f, "Text"),
            Type::Number => write!(f, "Number"),
            Type::Bool => write!(f, "Bool"),
            Type::List(item) => write!(f, "List[{item}]"),
            Type::Record(name) => write!(f, "{name}"),
            Type::Nothing => write!(f, "nothing"),
            Type::Unknown => write!(f, "unknown"),
        }
    }
}

pub struct Agent {
    pub name: Name,
    pub inputs: Vec<Field>,
    pub output: Option<TypeName>,
    pub allow: Vec<Tool>,
    pub body: Vec<Statement>,
}

#[derive(Clone, Debug)]
pub struct Tool {
    pub server: String,
    pub name: String,
    pub span: Span,
}

impl PartialEq for Tool {
    fn eq(&self, other: &Tool) -> bool {
        self.server == other.server && self.name == other.name
    }
}

impl fmt::Display for Tool {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}", self.server, self.name)
    }
}

pub enum Statement {
    Assign {
        name: Name,
        value: Expr,
    },
    Call(Expr),
    If {
        condition: Expr,
        then: Vec<Statement>,
        otherwise: Vec<Statement>,
    },
    For {
        item: Name,
        list: Expr,
        body: Vec<Statement>,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Text(Vec<TextPart>),
    Number(f64),
    Bool(bool),
    List(Vec<Expr>),
    Name(String),
    Field(Box<Expr>, Name),
    Not(Box<Expr>),
    Negate(Box<Expr>),
    Binary(Operator, Box<Expr>, Box<Expr>),
    CallTool {
        tool: Tool,
        inputs: Vec<ToolInput>,
        approval: bool,
    },
    CallAgent {
        agent: Name,
        inputs: Vec<Expr>,
    },
    Ask(Box<Ask>),
}

/// A named input to a tool, as in `to: address`.
#[derive(Debug, Clone)]
pub struct ToolInput {
    pub name: Name,
    pub value: Expr,
}

/// A piece of text: `"Hi {name}"` is the literal `Hi ` and the value `name`.
#[derive(Debug, Clone)]
pub enum TextPart {
    Literal(String),
    Value(Expr),
}

#[derive(Debug, Clone)]
pub struct Ask {
    pub prompt: Expr,
    /// The file the prompt comes from, as in `ask file "research.md"`.
    pub file: Option<Name>,
    pub output: Option<TypeName>,
    pub tools: Vec<Tool>,
    pub max_steps: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operator {
    Or,
    And,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Expr {
    /// The expressions directly inside this one.
    pub fn children(&self) -> Vec<&Expr> {
        match &self.kind {
            ExprKind::Number(_) | ExprKind::Bool(_) | ExprKind::Name(_) => vec![],
            ExprKind::Text(parts) => parts
                .iter()
                .filter_map(|part| match part {
                    TextPart::Literal(_) => None,
                    TextPart::Value(value) => Some(value),
                })
                .collect(),
            ExprKind::Field(inner, _) | ExprKind::Not(inner) | ExprKind::Negate(inner) => {
                vec![inner]
            }
            ExprKind::Binary(_, left, right) => vec![left, right],
            ExprKind::List(items) => items.iter().collect(),
            ExprKind::CallTool { inputs, .. } => inputs.iter().map(|i| &i.value).collect(),
            ExprKind::CallAgent { inputs, .. } => inputs.iter().collect(),
            ExprKind::Ask(ask) => vec![&ask.prompt],
        }
    }
}

/// Every expression in a block, including those nested inside others.
pub fn expressions(block: &[Statement]) -> Vec<&Expr> {
    fn add<'a>(expr: &'a Expr, found: &mut Vec<&'a Expr>) {
        found.push(expr);
        for child in expr.children() {
            add(child, found);
        }
    }

    let mut found = Vec::new();
    for statement in block {
        match statement {
            Statement::Assign { value, .. } => add(value, &mut found),
            Statement::Call(call) => add(call, &mut found),
            Statement::If {
                condition,
                then,
                otherwise,
            } => {
                add(condition, &mut found);
                found.extend(expressions(then));
                found.extend(expressions(otherwise));
            }
            Statement::For { list, body, .. } => {
                add(list, &mut found);
                found.extend(expressions(body));
            }
            Statement::Return { value, .. } => {
                if let Some(value) = value {
                    add(value, &mut found);
                }
            }
        }
    }
    found
}
