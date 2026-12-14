use crate::Result;
use rustpython_ast::{self as ast, Expr, ExprCall, Ranged, Stmt, Visitor};
use rustpython_parser::Parse;
use std::collections::HashSet;

pub(super) struct Module {
    pub(super) path: String,
    pub(super) source: String,
    pub(super) body: ast::Suite,
}

pub(super) const HTTP_METHODS: &[&str] = &[
    "get", "post", "put", "patch", "delete", "options", "head", "trace",
];

pub(super) fn route_method(name: &str) -> bool {
    HTTP_METHODS.contains(&name) || name == "api_route"
}

pub(super) fn dotted(expression: &Expr) -> Option<String> {
    match expression {
        Expr::Name(name) => Some(name.id.to_string()),
        Expr::Attribute(attribute) => {
            Some(format!("{}.{}", dotted(&attribute.value)?, attribute.attr))
        }
        _ => None,
    }
}

pub(super) fn member_call(expression: &Expr) -> Option<(String, &str, &ExprCall)> {
    let Expr::Call(call) = expression else {
        return None;
    };
    let Expr::Attribute(attribute) = call.func.as_ref() else {
        return None;
    };
    Some((dotted(&attribute.value)?, attribute.attr.as_str(), call))
}

pub(super) fn decorators(statement: &Stmt) -> &[Expr] {
    match statement {
        Stmt::FunctionDef(function) => &function.decorator_list,
        Stmt::AsyncFunctionDef(function) => &function.decorator_list,
        _ => &[],
    }
}

pub(super) fn expression(statement: &Stmt) -> Option<&Expr> {
    if let Stmt::Expr(statement) = statement {
        Some(&statement.value)
    } else {
        None
    }
}

pub(super) fn assignment(statement: &Stmt) -> Option<(&str, &ExprCall)> {
    let (target, value) = match statement {
        Stmt::Assign(assign) => {
            let [target] = assign.targets.as_slice() else {
                return None;
            };
            (target, assign.value.as_ref())
        }
        Stmt::AnnAssign(assign) => (assign.target.as_ref(), assign.value.as_deref()?),
        _ => return None,
    };
    let (Expr::Name(name), Expr::Call(call)) = (target, value) else {
        return None;
    };
    Some((name.id.as_str(), call))
}

pub(super) fn constructor(call: &ExprCall) -> Option<String> {
    let name = dotted(&call.func)?;
    Some(name.rsplit('.').next()?.to_owned())
}

pub(super) fn keyword<'a>(call: &'a ExprCall, name: &str) -> Result<Option<&'a Expr>> {
    if call.keywords.iter().any(|keyword| keyword.arg.is_none()) {
        return Err("Unpacked route or router arguments are unsupported".into());
    }
    Ok(call
        .keywords
        .iter()
        .find(|keyword| keyword.arg.as_ref().is_some_and(|arg| arg.as_str() == name))
        .map(|keyword| &keyword.value))
}

pub(super) fn argument<'a>(call: &'a ExprCall, name: &str) -> Result<&'a Expr> {
    if call
        .args
        .iter()
        .any(|argument| matches!(argument, Expr::Starred(_)))
    {
        return Err("Unpacked route or router arguments are unsupported".into());
    }
    let named = keyword(call, name)?;
    match (call.args.first(), named) {
        (Some(argument), None) | (None, Some(argument)) => Ok(argument),
        (Some(_), Some(_)) => Err(format!("{name} is specified twice")),
        (None, None) => Err(format!("Missing {name} argument")),
    }
}

pub(super) fn literal(expression: &Expr) -> Result<&str> {
    if let Expr::Constant(constant) = expression {
        if let ast::Constant::Str(string) = &constant.value {
            return Ok(string);
        }
    }
    Err("Route paths, prefixes, and methods must use string literals".into())
}

pub(super) fn prefix(call: &ExprCall) -> Result<&str> {
    let prefix = keyword(call, "prefix")?
        .map(literal)
        .transpose()?
        .unwrap_or("");
    if !prefix.is_empty() && (!prefix.starts_with('/') || prefix.ends_with('/')) {
        return Err("A router prefix must start with / and omit a trailing /".into());
    }
    Ok(prefix)
}

pub(super) fn methods<'a>(name: &'a str, call: &'a ExprCall) -> Result<Vec<&'a str>> {
    if name != "api_route" {
        return Ok(vec![name]);
    }
    let values = match keyword(call, "methods")? {
        None => return Ok(vec!["GET"]),
        Some(Expr::List(values)) => &values.elts,
        Some(Expr::Tuple(values)) => &values.elts,
        _ => return Err("api_route methods must be a literal list or tuple".into()),
    };
    if values.is_empty() {
        return Err("api_route methods cannot be empty".into());
    }
    values.iter().map(literal).collect()
}

impl Module {
    pub(super) fn parse(path: String, source: String) -> Result<Self> {
        let body = ast::Suite::parse(&source, &path)
            .map_err(|error| format!("Cannot parse {path}: {error}"))?;
        Ok(Self { path, source, body })
    }

    pub(super) fn statement_source(&self, statement: &Stmt) -> &str {
        let start = decorators(statement)
            .first()
            .map_or(statement.start(), Ranged::start);
        let start = start.min(statement.start()).to_usize();
        &self.source[start..statement.end().to_usize()]
    }

    pub(super) fn validate_registration(&self, receiver: &str) -> Result<()> {
        let mut allowed = HashSet::new();
        for statement in &self.body {
            for (owner, method, call) in decorators(statement).iter().filter_map(member_call) {
                if owner == receiver && (route_method(method) || method == "websocket") {
                    allowed.insert(call.start());
                }
            }
            if let Some((owner, "include_router", call)) =
                expression(statement).and_then(member_call)
            {
                if owner == receiver {
                    allowed.insert(call.start());
                }
            }
        }
        let mut audit = RegistrationAudit {
            receiver,
            allowed,
            unsupported: None,
        };
        for statement in &self.body {
            audit.visit_stmt(statement.clone());
        }
        match audit.unsupported {
            Some(method) => Err(format!("{}: unsupported {receiver}.{method} registration; use a top-level decorator or include_router", self.path)),
            None => Ok(()),
        }
    }
}

struct RegistrationAudit<'a> {
    receiver: &'a str,
    allowed: HashSet<ast::text_size::TextSize>,
    unsupported: Option<String>,
}

impl Visitor for RegistrationAudit<'_> {
    fn visit_expr_call(&mut self, call: ExprCall) {
        if let Expr::Attribute(attribute) = call.func.as_ref() {
            let method = attribute.attr.as_str();
            let registration = route_method(method)
                || matches!(
                    method,
                    "include_router"
                        | "websocket"
                        | "add_api_route"
                        | "add_route"
                        | "add_websocket_route"
                        | "add_api_websocket_route"
                        | "mount"
                        | "route"
                        | "host"
                );
            let receiver = dotted(&attribute.value);
            if registration
                && receiver.as_deref().is_some_and(|receiver| {
                    receiver == self.receiver
                        || receiver.strip_suffix(".router") == Some(self.receiver)
                })
                && !self.allowed.contains(&call.start())
            {
                self.unsupported.get_or_insert_with(|| method.to_owned());
            }
        }
        self.generic_visit_expr_call(call);
    }
}
