//! Builds the program tree. Each function reads one piece of the language and
//! stops at the first mistake.

use super::ast::*;
use super::cursor::Cursor;
use super::lexer::Token;
use crate::diagnostic::{Diagnostic, Result, Span};

pub fn parse(source: &str) -> Result<Program> {
    let mut c = Cursor::new(source)?;
    let mut program = Program::default();
    while !c.at_end() {
        if c.eat("record") {
            program.records.push(record(&mut c)?);
        } else if c.eat("agent") {
            program.agents.push(agent(&mut c)?);
        } else {
            return Err(c.unexpected(
                "`agent` or `record`",
                "keep only `agent` and `record` blocks at the top level. Servers go in tools.letter",
            ));
        }
    }
    Ok(program)
}

fn record(c: &mut Cursor) -> Result<Record> {
    let name = c.name("a record name")?;
    let fields = c.block(|c| {
        let field = field(c)?;
        c.end_line()?;
        Ok(field)
    })?;
    Ok(Record { name, fields })
}

fn field(c: &mut Cursor) -> Result<Field> {
    let name = c.name("a name")?;
    c.expect(":")?;
    let ty = type_name(c)?;
    Ok(Field { name, ty })
}

fn type_name(c: &mut Cursor) -> Result<TypeName> {
    let Name { text, mut span } = c.name("a type")?;
    let ty = match text.as_str() {
        "Text" => Type::Text,
        "Number" => Type::Number,
        "Bool" => Type::Bool,
        "List" => {
            c.expect("[")?;
            let item = type_name(c)?;
            span = span.to(c.expect("]")?);
            Type::List(Box::new(item.ty))
        }
        _ => Type::Record(text),
    };
    Ok(TypeName { ty, span })
}

fn agent(c: &mut Cursor) -> Result<Agent> {
    let name = c.name("an agent name")?;
    c.expect("(")?;
    let inputs = c.list_until(")", field)?;
    let output = output_type(c)?;
    c.open_block()?;
    let mut allow = Vec::new();
    if c.eat("allow") {
        allow = c.list(tool)?;
        c.end_line()?;
    }
    let body = c.rest_of_block(statement)?;
    Ok(Agent {
        name,
        inputs,
        output,
        allow,
        body,
    })
}

fn output_type(c: &mut Cursor) -> Result<Option<TypeName>> {
    if c.eat("->") {
        type_name(c).map(Some)
    } else {
        Ok(None)
    }
}

fn tool(c: &mut Cursor) -> Result<Tool> {
    let server = c.name("a tool like `web.search`")?;
    c.expect(".")?;
    let name = c.word("a tool name")?;
    Ok(Tool {
        span: server.span.to(name.span),
        server: server.text,
        name: name.text,
    })
}

fn statement(c: &mut Cursor) -> Result<Statement> {
    let start = c.span();
    if c.at("allow") {
        return Err(Diagnostic::new(
            start,
            "`allow` has to be the first line of an agent",
            "move it to the top of the agent, and list every tool on that one line",
        ));
    }
    if c.eat("if") {
        return if_statement(c);
    }
    if c.eat("for") {
        let item = c.name("a name for each item")?;
        c.expect("in")?;
        let list = expression(c)?;
        let body = c.block(statement)?;
        return Ok(Statement::For { item, list, body });
    }
    if c.eat("return") {
        let value = match c.peek() {
            Token::Newline => {
                c.end_line()?;
                None
            }
            _ => Some(value_line(c)?),
        };
        return Ok(Statement::Return { value, span: start });
    }

    let target = expression(c)?;
    if c.eat("=") {
        let ExprKind::Name(text) = target.kind else {
            return Err(Diagnostic::new(
                target.span,
                "only a plain name can be set with `=`",
                "use a new name on the left side",
            ));
        };
        let name = Name {
            text,
            span: target.span,
        };
        let value = value_line(c)?;
        return Ok(Statement::Assign { name, value });
    }
    match target.kind {
        ExprKind::CallTool { .. } | ExprKind::CallAgent { .. } => {
            c.end_line()?;
            Ok(Statement::Call(target))
        }
        _ => Err(Diagnostic::new(
            target.span,
            "this line doesn't do anything",
            "give the value a name with `=`, or remove the line",
        )),
    }
}

/// Reads the rest of an `if` or `elif`. An `elif` is an `if` inside an `else`.
fn if_statement(c: &mut Cursor) -> Result<Statement> {
    let condition = expression(c)?;
    let then = c.block(statement)?;
    let otherwise = if c.eat("elif") {
        vec![if_statement(c)?]
    } else if c.eat("else") {
        c.block(statement)?
    } else {
        Vec::new()
    };
    Ok(Statement::If {
        condition,
        then,
        otherwise,
    })
}

/// Reads an `ask` or an expression, up to the end of its line or block.
fn value_line(c: &mut Cursor) -> Result<Expr> {
    if c.at("ask") {
        return ask(c);
    }
    let value = expression(c)?;
    c.end_line()?;
    Ok(value)
}

enum AskOption {
    Tools(Vec<Tool>),
    MaxSteps(u32),
}

fn ask(c: &mut Cursor) -> Result<Expr> {
    let start = c.expect("ask")?;
    let file = prompt_file(c)?;
    let prompt = match &file {
        // `prompts` fills this in from the file.
        Some(file) => Expr {
            kind: ExprKind::Text(Vec::new()),
            span: file.span,
        },
        None => expression(c)?,
    };
    let output = output_type(c)?;
    let span = start.to(output.as_ref().map_or(prompt.span, |ty| ty.span));

    let options = if c.at(":") {
        c.block(ask_option)?
    } else {
        c.end_line()?;
        Vec::new()
    };
    let mut ask = Ask {
        prompt,
        file,
        output,
        tools: Vec::new(),
        max_steps: None,
    };
    for option in options {
        match option {
            AskOption::Tools(tools) if ask.tools.is_empty() => ask.tools = tools,
            AskOption::MaxSteps(steps) if ask.max_steps.is_none() => ask.max_steps = Some(steps),
            _ => {
                return Err(Diagnostic::new(
                    span,
                    "this `ask` sets the same option twice",
                    "keep one `tools` line and one `max_steps` line",
                ));
            }
        }
    }
    Ok(Expr {
        kind: ExprKind::Ask(Box::new(ask)),
        span,
    })
}

/// Reads `file "research.md"`. `file` isn't a keyword, so it can still be a name.
fn prompt_file(c: &mut Cursor) -> Result<Option<Name>> {
    if !c.at("file") || !matches!(c.peek_second(), Token::Text(_)) {
        return Ok(None);
    }
    c.advance();
    let text = c.plain_text("a file name")?;
    Ok(Some(text))
}

fn ask_option(c: &mut Cursor) -> Result<AskOption> {
    let option = if c.eat("tools") {
        c.expect(":")?;
        AskOption::Tools(c.list(tool)?)
    } else if c.eat("max_steps") {
        c.expect(":")?;
        AskOption::MaxSteps(whole_number(c)?)
    } else {
        return Err(c.unexpected(
            "`tools` or `max_steps`",
            "use only these options in an `ask`",
        ));
    };
    c.end_line()?;
    Ok(option)
}

fn whole_number(c: &mut Cursor) -> Result<u32> {
    match *c.peek() {
        Token::Number(n) if n >= 1.0 && n.fract() == 0.0 && n <= f64::from(u32::MAX) => {
            c.advance();
            Ok(n as u32)
        }
        _ => Err(c.unexpected("a whole number above 0", "write a number such as `10`")),
    }
}

/// Operators from loosest to tightest. Each row binds tighter than the last.
const OPERATORS: [&[(&str, Operator)]; 5] = [
    &[("or", Operator::Or)],
    &[("and", Operator::And)],
    &[
        ("==", Operator::Equal),
        ("!=", Operator::NotEqual),
        ("<", Operator::Less),
        ("<=", Operator::LessOrEqual),
        (">", Operator::Greater),
        (">=", Operator::GreaterOrEqual),
    ],
    &[("+", Operator::Add), ("-", Operator::Subtract)],
    &[("*", Operator::Multiply), ("/", Operator::Divide)],
];

/// `not` binds looser than comparisons, so `not a == b` means `not (a == b)`.
const NOT_LEVEL: usize = 2;

fn expression(c: &mut Cursor) -> Result<Expr> {
    operation(c, 0)
}

fn operation(c: &mut Cursor, level: usize) -> Result<Expr> {
    let Some(operators) = OPERATORS.get(level) else {
        return negation(c);
    };
    let start = c.span();
    if level == NOT_LEVEL && c.eat("not") {
        let inner = operation(c, NOT_LEVEL)?;
        return Ok(Expr {
            span: start.to(inner.span),
            kind: ExprKind::Not(Box::new(inner)),
        });
    }
    let mut left = operation(c, level + 1)?;
    while let Some((_, operator)) = operators.iter().find(|(symbol, _)| c.at(symbol)) {
        c.advance();
        let right = operation(c, level + 1)?;
        left = Expr {
            span: left.span.to(right.span),
            kind: ExprKind::Binary(*operator, Box::new(left), Box::new(right)),
        };
    }
    Ok(left)
}

fn negation(c: &mut Cursor) -> Result<Expr> {
    let start = c.span();
    if !c.eat("-") {
        return with_fields(c);
    }
    let inner = negation(c)?;
    Ok(Expr {
        span: start.to(inner.span),
        kind: ExprKind::Negate(Box::new(inner)),
    })
}

/// Reads a value and any `.field` after it.
fn with_fields(c: &mut Cursor) -> Result<Expr> {
    let mut value = simple_value(c)?;
    while c.eat(".") {
        let field = c.word("a field name")?;
        value = match value.kind {
            ExprKind::Name(server) if c.at("(") => {
                let tool = Tool {
                    server,
                    span: value.span.to(field.span),
                    name: field.text,
                };
                tool_call(c, tool)?
            }
            _ => Expr {
                span: value.span.to(field.span),
                kind: ExprKind::Field(Box::new(value), field),
            },
        };
    }
    Ok(value)
}

fn simple_value(c: &mut Cursor) -> Result<Expr> {
    let start = c.span();
    let expr = |kind, end: Span| {
        let span = start.to(end);
        Ok(Expr { kind, span })
    };
    if c.at("ask") {
        return Err(Diagnostic::new(
            start,
            "`ask` can't be part of a larger expression",
            "give its answer a name first, as in `answer = ask \"...\"`",
        ));
    }
    if c.eat("true") {
        return expr(ExprKind::Bool(true), start);
    }
    if c.eat("false") {
        return expr(ExprKind::Bool(false), start);
    }
    if c.eat("(") {
        let inner = expression(c)?;
        let end = c.expect(")")?;
        return expr(inner.kind, end);
    }
    if c.eat("[") {
        let (items, end) = items_until(c, "]")?;
        return expr(ExprKind::List(items), end);
    }
    match c.peek().clone() {
        Token::Text(parts) => {
            c.advance();
            expr(ExprKind::Text(parts), start)
        }
        Token::Number(number) => {
            c.advance();
            expr(ExprKind::Number(number), start)
        }
        Token::Word(_) => {
            let name = c.name("a value")?;
            if !c.eat("(") {
                return expr(ExprKind::Name(name.text), start);
            }
            let (inputs, end) = items_until(c, ")")?;
            if c.at("with") {
                return Err(Diagnostic::new(
                    c.span(),
                    "only a tool can be approved, not a whole agent",
                    format!(
                        "move `with approval` to the risky tool inside `{}`",
                        name.text
                    ),
                ));
            }
            expr(
                ExprKind::CallAgent {
                    agent: name,
                    inputs,
                },
                end,
            )
        }
        _ => Err(c.unexpected("a value", "add a name, text, number or list here")),
    }
}

fn tool_call(c: &mut Cursor, tool: Tool) -> Result<Expr> {
    let start = tool.span;
    c.expect("(")?;
    let inputs = c.list_until(")", tool_input)?;
    let mut end = c.previous_span();
    for (index, input) in inputs.iter().enumerate() {
        let name = &input.name.text;
        if inputs[..index].iter().any(|i| i.name.text == *name) {
            return Err(Diagnostic::new(
                input.name.span,
                format!("`{name}` is given twice"),
                "keep one of them",
            ));
        }
    }
    let approval = c.eat("with");
    if approval {
        end = c.expect("approval")?;
    }
    Ok(Expr {
        kind: ExprKind::CallTool {
            tool,
            inputs,
            approval,
        },
        span: start.to(end),
    })
}

fn tool_input(c: &mut Cursor) -> Result<ToolInput> {
    let has_name =
        matches!(c.peek(), Token::Word(_)) && matches!(c.peek_second(), Token::Symbol(":"));
    if !has_name {
        return Err(Diagnostic::new(
            c.span(),
            "each input to a tool needs a name",
            "write it as `name: value`, like `to: address`",
        ));
    }
    let name = c.word("an input name")?;
    c.expect(":")?;
    let value = expression(c)?;
    Ok(ToolInput { name, value })
}

/// Reads expressions up to a closing bracket, and returns where it was.
fn items_until(c: &mut Cursor, close: &str) -> Result<(Vec<Expr>, Span)> {
    let items = c.list_until(close, expression)?;
    Ok((items, c.previous_span()))
}
