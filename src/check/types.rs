//! Checks that names are defined and values have the right types.

use crate::diagnostic::{Diagnostic, Span};
use crate::syntax::ast::*;
use std::collections::BTreeMap;

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    for agent in &program.agents {
        let mut checker = Checker {
            program,
            agent,
            problems: Vec::new(),
        };
        checker.agent();
        problems.extend(checker.problems);
    }
    problems
}

/// The names defined at one point in an agent.
type Scope = BTreeMap<String, Type>;

struct Checker<'a> {
    program: &'a Program,
    agent: &'a Agent,
    problems: Vec<Diagnostic>,
}

impl Type {
    /// The type that fits both, filling in anything unknown.
    fn unify(&self, other: &Type) -> Option<Type> {
        match (self, other) {
            (Type::Unknown, known) | (known, Type::Unknown) => Some(known.clone()),
            (Type::List(a), Type::List(b)) => Some(Type::List(Box::new(a.unify(b)?))),
            _ => (self == other).then(|| self.clone()),
        }
    }

    fn fits(&self, other: &Type) -> bool {
        self.unify(other).is_some()
    }
}

impl Checker<'_> {
    fn agent(&mut self) {
        let inputs = self.agent.inputs.iter();
        let mut scope = inputs
            .map(|input| (input.name.text.clone(), input.ty.ty.clone()))
            .collect();
        let returns = self.block(&self.agent.body, &mut scope);
        if let Some(output) = &self.agent.output
            && !returns
        {
            self.problem(
                output.span,
                format!("`{}` can finish without returning", self.agent.name.text),
                format!("add a `return` with a {} at the end", output.ty),
            );
        }
    }

    /// Checks a block, and tells whether it always returns.
    fn block(&mut self, block: &[Statement], scope: &mut Scope) -> bool {
        let mut returns = false;
        for statement in block {
            returns |= self.statement(statement, scope);
        }
        returns
    }

    fn statement(&mut self, statement: &Statement, scope: &mut Scope) -> bool {
        match statement {
            Statement::Assign { name, value } => {
                let ty = self.value(value, scope);
                self.assign(name, ty, scope);
                false
            }
            Statement::Call(call) => {
                self.expr(call, scope);
                false
            }
            Statement::If {
                condition,
                then,
                otherwise,
            } => {
                self.expect(condition, &Type::Bool, "a condition", scope);
                let mut other = scope.clone();
                let then_returns = self.block(then, scope);
                let other_returns = self.block(otherwise, &mut other);
                // After the `if`, only paths that didn't return matter.
                if then_returns {
                    *scope = other;
                } else if !other_returns {
                    self.merge(scope, &other, condition.span);
                }
                then_returns && other_returns
            }
            Statement::For { item, list, body } => {
                self.for_loop(item, list, body, scope);
                false
            }
            Statement::Return { value, span } => {
                self.returned(value.as_ref(), *span, scope);
                true
            }
        }
    }

    fn assign(&mut self, name: &Name, ty: Type, scope: &mut Scope) {
        let old = scope.get(&name.text).unwrap_or(&Type::Unknown);
        match old.unify(&ty) {
            Some(ty) => {
                scope.insert(name.text.clone(), ty);
            }
            None => {
                let message = format!("`{}` is {old}, so it can't become {ty}", name.text);
                self.problem(name.span, message, "use a new name");
            }
        }
    }

    /// Keeps the names that both paths define.
    fn merge(&mut self, scope: &mut Scope, other: &Scope, span: Span) {
        scope.retain(|name, ty| {
            let Some(other) = other.get(name) else {
                return false;
            };
            match ty.unify(other) {
                Some(both) => *ty = both,
                None => {
                    let message = format!("`{name}` is {ty} on one path and {other} on the other");
                    self.problem(span, message, "use a different name on each path");
                    *ty = Type::Unknown;
                }
            }
            true
        });
    }

    fn for_loop(&mut self, item: &Name, list: &Expr, body: &[Statement], scope: &mut Scope) {
        let item_type = match self.value(list, scope) {
            Type::List(item) => *item,
            Type::Unknown => Type::Unknown,
            other => {
                let message = format!("`for` needs a list, but this is {other}");
                self.problem(list.span, message, "use a List here");
                Type::Unknown
            }
        };
        if scope.contains_key(&item.text) {
            let message = format!("`{}` is already used", item.text);
            self.problem(item.span, message, "pick another name for each item");
        }

        // The body can fill in an unknown type, as in `found = found + [x]`.
        // When it does, check again and keep only the last pass's problems.
        let problems_before = self.problems.len();
        loop {
            let before = scope.clone();
            let mut pass = scope.clone();
            pass.insert(item.text.clone(), item_type.clone());
            self.block(body, &mut pass);
            for (name, ty) in scope.iter_mut() {
                *ty = ty.unify(&pass[name]).unwrap_or_else(|| ty.clone());
            }
            if *scope == before {
                break;
            }
            self.problems.truncate(problems_before);
        }
    }

    fn returned(&mut self, value: Option<&Expr>, span: Span, scope: &Scope) {
        let name = &self.agent.name.text;
        match (&self.agent.output, value) {
            (Some(output), Some(value)) => {
                self.expect(value, &output.ty, &format!("what `{name}` returns"), scope);
            }
            (Some(output), None) => self.problem(
                span,
                format!("`{name}` has to return a {}", output.ty),
                "add a value after `return`",
            ),
            (None, Some(value)) => {
                self.value(value, scope);
                self.problem(
                    value.span,
                    format!("`{name}` doesn't say it returns anything"),
                    "add `->` and a type to the agent's first line, or remove this value",
                );
            }
            (None, None) => {}
        }
    }

    fn expect(&mut self, expr: &Expr, wanted: &Type, what: &str, scope: &Scope) {
        let found = self.value(expr, scope);
        if !found.fits(wanted) {
            let message = format!("{what} has to be {wanted}, but this is {found}");
            self.problem(expr.span, message, format!("use a {wanted} here"));
        }
    }

    /// The type of an expression that has to produce something.
    fn value(&mut self, expr: &Expr, scope: &Scope) -> Type {
        let ty = self.expr(expr, scope);
        if ty != Type::Nothing {
            return ty;
        }
        let fix = "call it on its own line, or give the agent a `->` type and a `return`";
        self.problem(expr.span, "this agent doesn't return anything", fix);
        Type::Unknown
    }

    fn expr(&mut self, expr: &Expr, scope: &Scope) -> Type {
        match &expr.kind {
            ExprKind::Number(_) => Type::Number,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Text(_) => {
                self.all_values(expr, scope);
                Type::Text
            }
            ExprKind::CallTool { .. } => {
                self.all_values(expr, scope);
                Type::Text
            }
            ExprKind::List(items) => self.list(items, scope),
            ExprKind::Name(name) => match scope.get(name) {
                Some(ty) => ty.clone(),
                None => {
                    let message = format!("`{name}` isn't defined here");
                    let fix = "check the spelling, and set it on every path that leads here";
                    self.problem(expr.span, message, fix);
                    Type::Unknown
                }
            },
            ExprKind::Field(value, field) => self.field(value, field, scope),
            ExprKind::Not(inner) => {
                self.expect(inner, &Type::Bool, "the value after `not`", scope);
                Type::Bool
            }
            ExprKind::Negate(inner) => {
                self.expect(inner, &Type::Number, "the value after `-`", scope);
                Type::Number
            }
            ExprKind::Binary(operator, left, right) => {
                let left = self.value(left, scope);
                let right = self.value(right, scope);
                self.binary(*operator, &left, &right, expr.span)
            }
            ExprKind::CallAgent { agent, inputs } => self.call_agent(agent, inputs, scope),
            ExprKind::Ask(ask) => {
                self.expect(&ask.prompt, &Type::Text, "a prompt", scope);
                ask.output.as_ref().map_or(Type::Text, |ty| ty.ty.clone())
            }
        }
    }

    fn all_values(&mut self, expr: &Expr, scope: &Scope) {
        for child in expr.children() {
            self.value(child, scope);
        }
    }

    fn list(&mut self, items: &[Expr], scope: &Scope) -> Type {
        let mut item_type = Type::Unknown;
        for item in items {
            let ty = self.value(item, scope);
            match item_type.unify(&ty) {
                Some(both) => item_type = both,
                None => {
                    let message = format!("this list holds {item_type}, but this is {ty}");
                    self.problem(item.span, message, "keep one type in each list");
                }
            }
        }
        Type::List(Box::new(item_type))
    }

    fn field(&mut self, value: &Expr, field: &Name, scope: &Scope) -> Type {
        let ty = self.value(value, scope);
        let record = match &ty {
            Type::Unknown => return Type::Unknown,
            Type::Record(name) => self.program.record(name),
            _ => None,
        };
        let fields = record.map_or(&[][..], |record| &record.fields);
        if let Some(found) = fields.iter().find(|f| f.name.text == field.text) {
            return found.ty.ty.clone();
        }
        let names: Vec<_> = fields.iter().map(|f| f.name.text.as_str()).collect();
        let fix = match names.is_empty() {
            true => "only records have fields".to_string(),
            false => format!("use one of its fields: {}", names.join(", ")),
        };
        let message = format!("{ty} has no field called `{}`", field.text);
        self.problem(field.span, message, fix);
        Type::Unknown
    }

    fn binary(&mut self, operator: Operator, left: &Type, right: &Type, span: Span) -> Type {
        use Operator::*;
        let both = |ty: Type| left.fits(&ty) && right.fits(&ty);
        let (fits, result, fix) = match operator {
            And | Or => (
                both(Type::Bool),
                Type::Bool,
                "use Bool values on both sides",
            ),
            Equal | NotEqual => (
                both(Type::Text) || both(Type::Number) || both(Type::Bool),
                Type::Bool,
                "compare two Text, two Number or two Bool values",
            ),
            Less | LessOrEqual | Greater | GreaterOrEqual => (
                both(Type::Number),
                Type::Bool,
                "use Number values on both sides",
            ),
            Add if matches!((left, right), (Type::List(_), Type::List(_))) => (
                left.fits(right),
                left.unify(right).unwrap_or(Type::Unknown),
                "add lists that hold the same type",
            ),
            Add => (
                both(Type::Number),
                Type::Number,
                "add two numbers or two lists. To join text, write \"{a} {b}\"",
            ),
            Subtract | Multiply | Divide => (
                both(Type::Number),
                Type::Number,
                "use Number values on both sides",
            ),
        };
        if !fits {
            let message = format!("{left} and {right} don't work together here");
            self.problem(span, message, fix);
        }
        result
    }

    fn call_agent(&mut self, name: &Name, inputs: &[Expr], scope: &Scope) -> Type {
        let program = self.program;
        let Some(agent) = program.agent(&name.text) else {
            for input in inputs {
                self.value(input, scope);
            }
            let message = format!("there's no agent called `{}`", name.text);
            let fix = "check the spelling. Tools are written with their server, as in `web.search`";
            self.problem(name.span, message, fix);
            return Type::Unknown;
        };
        let names: Vec<_> = agent.inputs.iter().map(|i| i.name.text.as_str()).collect();
        if inputs.len() != names.len() {
            let message = format!(
                "`{}` takes {} inputs, but this gives {}",
                name.text,
                names.len(),
                inputs.len()
            );
            let fix = format!("write `{}({})`", name.text, names.join(", "));
            self.problem(name.span, message, fix);
        }
        for (value, input) in inputs.iter().zip(&agent.inputs) {
            let what = format!("`{}`", input.name.text);
            self.expect(value, &input.ty.ty, &what, scope);
        }
        let output = agent.output.as_ref();
        output.map_or(Type::Nothing, |output| output.ty.clone())
    }

    fn problem(&mut self, span: Span, message: impl Into<String>, fix: impl Into<String>) {
        self.problems.push(Diagnostic::new(span, message, fix));
    }
}
