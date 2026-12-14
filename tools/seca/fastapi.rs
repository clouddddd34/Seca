mod source;
mod syntax;

use crate::{matrix, Result};
use rustpython_ast::{ExprCall, Ranged, Stmt};
use serde::Serialize;
use sha2::{Digest, Sha256};
use source::Snapshot;
use std::collections::{BTreeMap, HashSet};
use syntax::Module;

#[derive(Serialize)]
pub struct Manifest {
    schema_version: u32,
    revision: String,
    routes: Vec<Route>,
}

#[derive(Serialize)]
struct Route {
    method: String,
    path: String,
    fingerprint: String,
}

struct Collector<'a> {
    snapshot: &'a Snapshot,
    entry_dir: &'a str,
    active: Vec<(String, String)>,
    routes: BTreeMap<(String, String), String>,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

fn join(directory: &str, path: &str) -> String {
    if directory.is_empty() {
        path.to_owned()
    } else {
        format!("{directory}/{path}")
    }
}

fn hash_part(hash: &mut Sha256, text: &str) {
    hash.update((text.len() as u64).to_le_bytes());
    hash.update(text.as_bytes());
}

fn shared_hash(module: &Module, mut hash: Sha256) -> Sha256 {
    let registries: HashSet<_> = module
        .body
        .iter()
        .filter_map(syntax::assignment)
        .filter_map(|(name, constructor)| {
            matches!(
                syntax::constructor(constructor).as_deref(),
                Some("FastAPI" | "APIRouter")
            )
            .then_some(name)
        })
        .collect();
    hash_part(&mut hash, &module.path);
    for statement in &module.body {
        let route = syntax::decorators(statement)
            .iter()
            .filter_map(syntax::member_call)
            .any(|(owner, method, _)| {
                registries.contains(owner.as_str()) && syntax::route_method(method)
            });
        let mount = syntax::expression(statement)
            .and_then(syntax::member_call)
            .is_some_and(|(owner, method, _)| {
                registries.contains(owner.as_str()) && method == "include_router"
            });
        if !route && !mount {
            hash_part(&mut hash, module.statement_source(statement));
        }
    }
    hash
}

fn binding_constructor<'a>(
    module: &'a Module,
    binding: &str,
    kind: &str,
    before: usize,
) -> Result<&'a ExprCall> {
    let mut matches = module
        .body
        .iter()
        .take(before)
        .filter_map(syntax::assignment)
        .filter(|(name, _)| *name == binding);
    match (matches.next(), matches.next()) {
        (Some((_, call)), None) if syntax::constructor(call).as_deref() == Some(kind) => Ok(call),
        _ => Err(format!(
            "{}: expected one top-level {binding} = {kind}(...) declaration before use",
            module.path
        )),
    }
}

struct Import {
    module: String,
    level: usize,
    binding: String,
}

fn imported_router(module: &Module, binding: &str, before: usize) -> Option<Import> {
    for statement in module.body.iter().take(before) {
        match statement {
            Stmt::ImportFrom(import) => {
                let base = import.module.as_ref().map_or("", |name| name.as_str());
                let level = import.level.as_ref().map_or(0, |level| level.to_usize());
                for alias in &import.names {
                    let name = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    if binding == name && !base.is_empty() {
                        return Some(Import {
                            module: base.to_owned(),
                            level,
                            binding: alias.name.to_string(),
                        });
                    }
                    if let Some((owner, target)) = binding.rsplit_once('.') {
                        if owner == name {
                            let module = if base.is_empty() {
                                alias.name.to_string()
                            } else {
                                format!("{base}.{}", alias.name)
                            };
                            return Some(Import {
                                module,
                                level,
                                binding: target.to_owned(),
                            });
                        }
                    }
                }
            }
            Stmt::Import(import) => {
                for alias in &import.names {
                    let name = alias.asname.as_ref().unwrap_or(&alias.name).as_str();
                    if let Some((owner, target)) = binding.rsplit_once('.') {
                        if owner == name {
                            return Some(Import {
                                module: alias.name.to_string(),
                                level: 0,
                                binding: target.to_owned(),
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    None
}

impl Collector<'_> {
    fn imported_module(&self, from: &Module, import: &Import) -> Result<Module> {
        let stem = import.module.replace('.', "/");
        let roots = if import.level == 0 {
            vec![self.entry_dir, ""]
        } else {
            let mut root = parent(&from.path);
            for _ in 1..import.level {
                if root.is_empty() {
                    return Err(format!(
                        "{}: router import goes outside the repository",
                        from.path
                    ));
                }
                root = parent(root);
            }
            vec![root]
        };
        let mut visited = HashSet::new();
        for root in roots {
            for candidate in [
                join(root, &format!("{stem}.py")),
                join(root, &format!("{stem}/__init__.py")),
            ] {
                if visited.insert(candidate.clone()) {
                    if let Some(text) = self.snapshot.read(&candidate)? {
                        return Module::parse(candidate, text);
                    }
                }
            }
        }
        Err(format!(
            "{}: cannot resolve static router module {}",
            from.path, import.module
        ))
    }

    fn scan(
        &mut self,
        module: &Module,
        binding: &str,
        before: usize,
        at_root: bool,
        inherited_prefix: &str,
        inherited_hash: Sha256,
    ) -> Result<()> {
        let key = (module.path.clone(), binding.to_owned());
        if self.active.len() >= 32 || self.active.contains(&key) {
            return Err(format!(
                "{}: cyclic or excessively deep router inclusion",
                module.path
            ));
        }
        self.active.push(key);
        let kind = if at_root { "FastAPI" } else { "APIRouter" };
        let constructor = binding_constructor(module, binding, kind, before)?;
        let prefix = if at_root {
            inherited_prefix.to_owned()
        } else {
            format!("{inherited_prefix}{}", syntax::prefix(constructor)?)
        };
        module.validate_registration(binding)?;
        let shared = shared_hash(module, inherited_hash);

        for (index, statement) in module.body.iter().take(before).enumerate() {
            for (owner, method, call) in syntax::decorators(statement)
                .iter()
                .filter_map(syntax::member_call)
            {
                if owner == binding && syntax::route_method(method) {
                    self.record_route(module, statement, method, call, &prefix, &shared)
                        .map_err(|error| format!("{}: {error}", module.path))?;
                }
            }
            if let Some((owner, "include_router", call)) =
                syntax::expression(statement).and_then(syntax::member_call)
            {
                if owner == binding {
                    let mut hash = shared.clone();
                    hash_part(
                        &mut hash,
                        &module.source[call.start().to_usize()..call.end().to_usize()],
                    );
                    let mounted_prefix = format!("{prefix}{}", syntax::prefix(call)?);
                    self.include(module, call, index, &mounted_prefix, hash)?;
                }
            }
        }
        self.active.pop();
        Ok(())
    }

    fn include(
        &mut self,
        module: &Module,
        call: &ExprCall,
        before: usize,
        prefix: &str,
        hash: Sha256,
    ) -> Result<()> {
        let child = syntax::dotted(syntax::argument(call, "router")?).ok_or_else(|| {
            format!(
                "{}: include_router requires a static router binding",
                module.path
            )
        })?;
        let local = module
            .body
            .iter()
            .take(before)
            .filter_map(syntax::assignment)
            .any(|(name, _)| name == child);
        if local {
            return self.scan(module, &child, before, false, prefix, hash);
        }
        let import = imported_router(module, &child, before).ok_or_else(|| {
            format!(
                "{}: cannot resolve static router binding {child}",
                module.path
            )
        })?;
        let imported = self.imported_module(module, &import)?;
        self.scan(&imported, &import.binding, usize::MAX, false, prefix, hash)
    }

    fn record_route(
        &mut self,
        module: &Module,
        statement: &Stmt,
        method: &str,
        call: &ExprCall,
        prefix: &str,
        shared: &Sha256,
    ) -> Result<()> {
        let suffix = syntax::literal(syntax::argument(call, "path")?)?;
        if !suffix.is_empty() && !suffix.starts_with('/') {
            return Err("A route path must start with / or be an empty router suffix".into());
        }
        let path = format!("{prefix}{suffix}");
        for method in syntax::methods(method, call)? {
            let method = method.to_ascii_uppercase();
            matrix::validate_route(&method, &path)?;
            let mut hash = shared.clone();
            hash_part(&mut hash, &method);
            hash_part(&mut hash, &path);
            hash_part(&mut hash, module.statement_source(statement));
            let fingerprint = format!("{:x}", hash.finalize());
            if self
                .routes
                .insert((method.clone(), path.clone()), fingerprint)
                .is_some()
            {
                return Err(format!("Duplicate route registration: {method} {path}"));
            }
        }
        Ok(())
    }
}

pub fn export<'a>(
    revision: &str,
    entrypoint: &str,
    options: &'a [String],
) -> Result<(Manifest, Option<&'a str>)> {
    if !entrypoint.ends_with(".py") {
        return Err("FastAPI entrypoint must be a tracked .py file".into());
    }
    let snapshot = Snapshot::open(revision)?;
    let mut app = None;
    let mut output = None;
    let mut watched = Vec::new();
    let mut options = options.chunks_exact(2);
    for option in &mut options {
        match option[0].as_str() {
            "--app" if app.is_none() && !option[1].is_empty() => app = Some(option[1].as_str()),
            "--watch" => watched.push(option[1].as_str()),
            "--output" if output.is_none() && !option[1].is_empty() => {
                output = Some(option[1].as_str())
            }
            _ => return Err("Expected --app NAME, --watch PATH, or --output NEW.json".into()),
        }
    }
    if !options.remainder().is_empty() {
        return Err("FastAPI manifest options require a value".into());
    }
    watched.sort_unstable();
    watched.dedup();
    let mut hash = Sha256::new();
    hash_part(&mut hash, "seca-fastapi-fingerprint-v1");
    for path in watched {
        hash_part(&mut hash, path);
        hash_part(&mut hash, &snapshot.require(path)?);
    }
    let module = Module::parse(entrypoint.to_owned(), snapshot.require(entrypoint)?)?;
    let mut collector = Collector {
        snapshot: &snapshot,
        entry_dir: parent(entrypoint),
        active: Vec::new(),
        routes: BTreeMap::new(),
    };
    collector.scan(&module, app.unwrap_or("app"), usize::MAX, true, "", hash)?;
    let routes = collector
        .routes
        .into_iter()
        .map(|((method, path), fingerprint)| Route {
            method,
            path,
            fingerprint,
        })
        .collect();
    let manifest = Manifest {
        schema_version: 1,
        revision: snapshot.revision,
        routes,
    };
    Ok((manifest, output))
}
