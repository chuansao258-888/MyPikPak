#![allow(dead_code)]
//! QR-G1 scanner: a store call that can reach the SQLite writer lane must not
//! run on an async worker (QR-W1) and no store call may run inside a
//! `with_committed_account` / `with_committed_session` closure (QR-W2).
//!
//! Writer-reaching method names come from the lane model in `read_routes.rs`.
//! A call only counts when its receiver is a SQLite store trait object or a
//! field/local bound from one (including `store_ref()`), so a same-named
//! method on another type does not match. A synchronous helper that reaches
//! the writer is itself writer-reaching, so its async callers are found; the
//! helper is matched by its owner type and name so equal method names on
//! other types still do not match.

use crate::support::{has_inner_cfg_test, is_cfg_test, root, rust_files};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use syn::visit::{self, Visit};
use syn::{Expr, Member, Pat, Type};

const BLOCKING_WRAPPERS: &[&str] = &[
    "spawn_blocking",
    "store_call",
    "with_committed_write",
    // Fences the account and runs its closure inside with_committed_write.
    "write_folder_store",
    "ledger_call",
    "run_blocking",
    "run_blocking_or",
    "blocking_future",
    "spawn_os_thread_with_stop",
];

const COMMITTED_SCOPES: &[&str] = &["with_committed_account", "with_committed_session"];

type TypeSet = BTreeSet<String>;
type FieldMap = HashMap<String, HashMap<String, TypeSet>>;
type ReturnMap = HashMap<(Option<String>, String), TypeSet>;
type FnKey = (Option<String>, String);

fn member_name(member: &Member) -> String {
    match member {
        Member::Named(ident) => ident.to_string(),
        Member::Unnamed(index) => index.index.to_string(),
    }
}

fn strip_group(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(paren) => expr = &paren.expr,
            Expr::Group(group) => expr = &group.expr,
            _ => return expr,
        }
    }
}

fn strip_transparent(mut expr: &Expr) -> &Expr {
    loop {
        expr = strip_group(expr);
        match expr {
            Expr::Reference(reference) => expr = &reference.expr,
            Expr::Try(inner) => expr = &inner.expr,
            Expr::Await(inner) => expr = &inner.base,
            Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Deref(_)) => expr = &unary.expr,
            Expr::Cast(cast) => expr = &cast.expr,
            _ => return expr,
        }
    }
}

fn type_has_store(ty: &Type, traits: &BTreeSet<String>) -> bool {
    match ty {
        Type::TraitObject(object) => object.bounds.iter().any(|bound| {
            matches!(
                bound,
                syn::TypeParamBound::Trait(bound)
                    if bound.path.segments.last().is_some_and(|segment| {
                        traits.contains(&segment.ident.to_string())
                    })
            )
        }),
        Type::Path(path) => path.path.segments.iter().any(|segment| {
            match &segment.arguments {
                syn::PathArguments::AngleBracketed(args) => {
                    args.args.iter().any(|argument| {
                        matches!(argument, syn::GenericArgument::Type(inner) if type_has_store(inner, traits))
                    })
                }
                syn::PathArguments::Parenthesized(args) => {
                    args.inputs.iter().any(|input| type_has_store(input, traits))
                        || matches!(
                            &args.output,
                            syn::ReturnType::Type(_, output) if type_has_store(output, traits)
                        )
                }
                _ => false,
            }
        }),
        Type::Reference(reference) => type_has_store(&reference.elem, traits),
        Type::Paren(paren) => type_has_store(&paren.elem, traits),
        Type::Group(group) => type_has_store(&group.elem, traits),
        Type::Ptr(ptr) => type_has_store(&ptr.elem, traits),
        Type::Slice(slice) => type_has_store(&slice.elem, traits),
        Type::Array(array) => type_has_store(&array.elem, traits),
        Type::Tuple(tuple) => tuple.elems.iter().any(|elem| type_has_store(elem, traits)),
        _ => false,
    }
}

fn is_transparent_wrapper(name: &str) -> bool {
    matches!(
        name,
        "Arc"
            | "Rc"
            | "Box"
            | "Option"
            | "Result"
            | "Vec"
            | "HashMap"
            | "HashSet"
            | "BTreeMap"
            | "BTreeSet"
            | "Mutex"
            | "RwLock"
            | "RefCell"
            | "Cell"
            | "Cow"
            | "Pin"
            | "State"
            | "AppHandle"
            | "WebviewWindow"
            | "String"
            | "str"
            | "Self"
    )
}

fn collect_type_heads(ty: &Type, out: &mut TypeSet) {
    match ty {
        Type::Path(path) => {
            if let Some(segment) = path.path.segments.last() {
                let name = segment.ident.to_string();
                if !is_transparent_wrapper(&name) {
                    out.insert(name);
                }
                match &segment.arguments {
                    syn::PathArguments::AngleBracketed(args) => {
                        for arg in &args.args {
                            match arg {
                                syn::GenericArgument::Type(inner) => collect_type_heads(inner, out),
                                syn::GenericArgument::AssocType(assoc) => {
                                    collect_type_heads(&assoc.ty, out)
                                }
                                _ => {}
                            }
                        }
                    }
                    syn::PathArguments::Parenthesized(args) => {
                        for input in &args.inputs {
                            collect_type_heads(input, out);
                        }
                        if let syn::ReturnType::Type(_, output) = &args.output {
                            collect_type_heads(output, out);
                        }
                    }
                    _ => {}
                }
            }
        }
        Type::TraitObject(object) => {
            for bound in &object.bounds {
                if let syn::TypeParamBound::Trait(bound) = bound
                    && let Some(segment) = bound.path.segments.last()
                {
                    let name = segment.ident.to_string();
                    if !is_transparent_wrapper(&name) {
                        out.insert(name);
                    }
                }
            }
        }
        Type::Reference(reference) => collect_type_heads(&reference.elem, out),
        Type::Paren(paren) => collect_type_heads(&paren.elem, out),
        Type::Group(group) => collect_type_heads(&group.elem, out),
        Type::Ptr(ptr) => collect_type_heads(&ptr.elem, out),
        Type::Slice(slice) => collect_type_heads(&slice.elem, out),
        Type::Array(array) => collect_type_heads(&array.elem, out),
        Type::Tuple(tuple) => {
            for elem in &tuple.elems {
                collect_type_heads(elem, out);
            }
        }
        _ => {}
    }
}

fn type_heads(ty: &Type) -> TypeSet {
    let mut out = TypeSet::new();
    collect_type_heads(ty, &mut out);
    out
}

fn pat_idents(pat: &Pat, out: &mut Vec<String>) {
    match pat {
        Pat::Ident(ident) => out.push(ident.ident.to_string()),
        Pat::Type(typed) => pat_idents(&typed.pat, out),
        Pat::Reference(reference) => pat_idents(&reference.pat, out),
        Pat::Paren(paren) => pat_idents(&paren.pat, out),
        Pat::Tuple(tuple) => {
            for elem in &tuple.elems {
                pat_idents(elem, out);
            }
        }
        Pat::TupleStruct(tuple) => {
            for elem in &tuple.elems {
                pat_idents(elem, out);
            }
        }
        Pat::Struct(structure) => {
            for field in &structure.fields {
                pat_idents(&field.pat, out);
            }
        }
        Pat::Slice(slice) => {
            for elem in &slice.elems {
                pat_idents(elem, out);
            }
        }
        Pat::Or(or) => {
            for case in &or.cases {
                pat_idents(case, out);
            }
        }
        _ => {}
    }
}

fn pat_binding_name(pat: &Pat) -> Option<String> {
    match pat {
        Pat::Ident(ident) => Some(ident.ident.to_string()),
        Pat::Type(typed) => pat_binding_name(&typed.pat),
        Pat::Paren(paren) => pat_binding_name(&paren.pat),
        Pat::Reference(reference) => pat_binding_name(&reference.pat),
        _ => None,
    }
}

fn single_ident(expr: &Expr) -> Option<String> {
    let expr = match strip_group(expr) {
        Expr::Reference(reference) => strip_group(&reference.expr),
        other => other,
    };
    if let Expr::Path(path) = expr
        && path.path.segments.len() == 1
    {
        return Some(path.path.segments[0].ident.to_string());
    }
    None
}

fn closure_arg(expr: &Expr) -> Option<&syn::ExprClosure> {
    match strip_group(expr) {
        Expr::Closure(closure) => Some(closure),
        Expr::Reference(reference) => closure_arg(&reference.expr),
        _ => None,
    }
}

fn wrapper_call_name(expr: &Expr) -> bool {
    matches!(
        strip_group(expr),
        Expr::Path(path)
            if path
                .path
                .segments
                .last()
                .is_some_and(|segment| BLOCKING_WRAPPERS.contains(&segment.ident.to_string().as_str()))
    )
}

fn param_store_scope(sig: &syn::Signature, traits: &BTreeSet<String>) -> HashSet<String> {
    let mut scope = HashSet::new();
    for input in &sig.inputs {
        if let syn::FnArg::Typed(typed) = input
            && type_has_store(&typed.ty, traits)
            && let Some(name) = pat_binding_name(&typed.pat)
        {
            scope.insert(name);
        }
    }
    scope
}

fn closure_param_scope(closure: &syn::ExprClosure, traits: &BTreeSet<String>) -> HashSet<String> {
    let mut scope = HashSet::new();
    for input in &closure.inputs {
        let store_like = matches!(input, Pat::Type(typed) if type_has_store(&typed.ty, traits));
        let mut names = Vec::new();
        pat_idents(input, &mut names);
        for name in names {
            if store_like {
                scope.insert(name);
            } else {
                scope.insert(format!("!{name}"));
            }
        }
    }
    scope
}

fn param_type_scope(sig: &syn::Signature) -> HashMap<String, TypeSet> {
    let mut scope = HashMap::new();
    for input in &sig.inputs {
        if let syn::FnArg::Typed(typed) = input
            && let Some(name) = pat_binding_name(&typed.pat)
        {
            let heads = type_heads(&typed.ty);
            if !heads.is_empty() {
                scope.insert(name, heads);
            }
        }
    }
    scope
}

fn closure_param_type_scope(closure: &syn::ExprClosure) -> HashMap<String, TypeSet> {
    let mut scope = HashMap::new();
    for input in &closure.inputs {
        if let Pat::Type(typed) = input
            && let Some(name) = pat_binding_name(&typed.pat)
        {
            let heads = type_heads(&typed.ty);
            if !heads.is_empty() {
                scope.insert(name, heads);
            }
        }
    }
    scope
}

fn bind_type_pat(pat: &Pat, init_types: TypeSet, scopes: &mut [HashMap<String, TypeSet>]) {
    if let Pat::Type(typed) = pat {
        let heads = type_heads(&typed.ty);
        if let Some(name) = pat_binding_name(&typed.pat)
            && !heads.is_empty()
            && let Some(scope) = scopes.last_mut()
        {
            scope.insert(name, heads);
        }
        return;
    }
    if let Some(name) = pat_binding_name(pat)
        && !init_types.is_empty()
        && let Some(scope) = scopes.last_mut()
    {
        scope.insert(name, init_types);
    }
}

fn lookup_type(scopes: &[HashMap<String, TypeSet>], name: &str) -> TypeSet {
    scopes
        .iter()
        .rev()
        .find_map(|scope| scope.get(name))
        .cloned()
        .unwrap_or_default()
}

fn receiver_types(
    expr: &Expr,
    current_owner: Option<&str>,
    scopes: &[HashMap<String, TypeSet>],
    fields: &FieldMap,
    returns: &ReturnMap,
) -> TypeSet {
    let expr = strip_transparent(expr);
    match expr {
        Expr::Path(path) => {
            let Some(segment) = path.path.segments.last() else {
                return TypeSet::new();
            };
            let name = segment.ident.to_string();
            if name == "self" {
                return current_owner
                    .map(|owner| TypeSet::from([owner.to_owned()]))
                    .unwrap_or_default();
            }
            lookup_type(scopes, &name)
        }
        Expr::Field(field) => {
            let base = receiver_types(&field.base, current_owner, scopes, fields, returns);
            let name = member_name(&field.member);
            let mut out = TypeSet::new();
            for base_type in base {
                if let Some(map) = fields.get(&base_type)
                    && let Some(heads) = map.get(&name)
                {
                    out.extend(heads.iter().cloned());
                }
            }
            out
        }
        Expr::MethodCall(call) => {
            let method = call.method.to_string();
            match method.as_str() {
                "clone" | "cloned" | "as_ref" | "as_deref" | "unwrap" | "expect" => {
                    receiver_types(&call.receiver, current_owner, scopes, fields, returns)
                }
                "state" => {
                    let mut out = TypeSet::new();
                    if let Some(turbofish) = &call.turbofish {
                        for arg in &turbofish.args {
                            if let syn::GenericArgument::Type(inner) = arg {
                                collect_type_heads(inner, &mut out);
                            }
                        }
                    }
                    out
                }
                _ => {
                    let recv =
                        receiver_types(&call.receiver, current_owner, scopes, fields, returns);
                    let mut out = TypeSet::new();
                    for owner in recv {
                        if let Some(heads) = returns.get(&(Some(owner), method.clone())) {
                            out.extend(heads.iter().cloned());
                        }
                    }
                    out
                }
            }
        }
        Expr::Call(call) => {
            let Expr::Path(path) = &*call.func else {
                return TypeSet::new();
            };
            let segments: Vec<String> = path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            let Some(last) = segments.last().cloned() else {
                return TypeSet::new();
            };
            if matches!(last.as_str(), "clone" | "cloned")
                && let Some(first) = call.args.first()
            {
                return receiver_types(first, current_owner, scopes, fields, returns);
            }
            let owner = if segments.len() >= 2 {
                let previous = &segments[segments.len() - 2];
                if previous == "Self" {
                    current_owner.map(str::to_owned)
                } else if previous
                    .chars()
                    .next()
                    .is_some_and(|character| character.is_ascii_uppercase())
                {
                    Some(previous.clone())
                } else {
                    None
                }
            } else {
                None
            };
            returns.get(&(owner, last)).cloned().unwrap_or_default()
        }
        _ => TypeSet::new(),
    }
}

fn call_key(path: &syn::Path, current_owner: Option<&str>) -> Option<FnKey> {
    let segments: Vec<String> = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    let last = segments.last()?.clone();
    if segments.len() == 1 {
        return Some((None, last));
    }
    let previous = &segments[segments.len() - 2];
    let owner = if previous == "Self" {
        current_owner.map(str::to_owned)
    } else if previous
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_uppercase())
    {
        Some(previous.clone())
    } else {
        None
    };
    Some((owner, last))
}

fn spawned_closure_names(block: &syn::Block) -> HashSet<String> {
    struct Collector(HashSet<String>);
    impl<'ast> Visit<'ast> for Collector {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if wrapper_call_name(&call.func) {
                for arg in &call.args {
                    if let Some(name) = single_ident(arg) {
                        self.0.insert(name);
                    }
                }
            }
            visit::visit_expr_call(self, call);
        }
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            let method = call.method.to_string();
            if BLOCKING_WRAPPERS.contains(&method.as_str()) {
                for arg in &call.args {
                    if let Some(name) = single_ident(arg) {
                        self.0.insert(name);
                    }
                }
            }
            visit::visit_expr_method_call(self, call);
        }
    }
    let mut collector = Collector(HashSet::new());
    collector.visit_block(block);
    collector.0
}

fn binding_is_store(scopes: &[HashSet<String>], name: &str) -> bool {
    let negative = format!("!{name}");
    for scope in scopes.iter().rev() {
        if scope.contains(name) {
            return true;
        }
        if scope.contains(&negative) {
            return false;
        }
    }
    false
}

fn is_store_like_expr(
    expr: &Expr,
    scopes: &[HashSet<String>],
    store_fields: &BTreeSet<String>,
) -> bool {
    let expr = strip_transparent(expr);
    match expr {
        Expr::Field(field) => store_fields.contains(&member_name(&field.member)),
        Expr::Path(path) => path
            .path
            .segments
            .last()
            .is_some_and(|segment| binding_is_store(scopes, &segment.ident.to_string())),
        Expr::MethodCall(call) => {
            let method = call.method.to_string();
            if method == "store_ref" {
                return true;
            }
            if matches!(
                method.as_str(),
                "as_ref" | "as_deref" | "clone" | "cloned" | "unwrap" | "expect"
            ) {
                return is_store_like_expr(&call.receiver, scopes, store_fields);
            }
            false
        }
        Expr::Call(call) => {
            if let Expr::Path(path) = &*call.func {
                let last = path
                    .path
                    .segments
                    .last()
                    .map(|segment| segment.ident.to_string())
                    .unwrap_or_default();
                if last == "clone"
                    && call
                        .args
                        .first()
                        .is_some_and(|arg| is_store_like_expr(arg, scopes, store_fields))
                {
                    return true;
                }
            }
            false
        }
        Expr::Index(index) => is_store_like_expr(&index.expr, scopes, store_fields),
        _ => false,
    }
}

fn is_store_receiver(
    expr: &Expr,
    scopes: &[HashSet<String>],
    type_scopes: &[HashMap<String, TypeSet>],
    owner: Option<&str>,
    model: &Model,
    store_traits: &BTreeSet<String>,
) -> bool {
    let expr = strip_transparent(expr);
    match expr {
        Expr::Path(path) => {
            let Some(segment) = path.path.segments.last() else {
                return false;
            };
            let name = segment.ident.to_string();
            if binding_is_store(scopes, &name) {
                return true;
            }
            receiver_types(expr, owner, type_scopes, &model.fields, &model.returns)
                .iter()
                .any(|candidate| store_traits.contains(candidate))
        }
        Expr::Field(_) => receiver_types(expr, owner, type_scopes, &model.fields, &model.returns)
            .iter()
            .any(|candidate| store_traits.contains(candidate)),
        Expr::MethodCall(call) => {
            let method = call.method.to_string();
            if method == "store_ref" {
                return true;
            }
            if matches!(
                method.as_str(),
                "as_ref" | "as_deref" | "clone" | "cloned" | "unwrap" | "expect"
            ) {
                return is_store_receiver(
                    &call.receiver,
                    scopes,
                    type_scopes,
                    owner,
                    model,
                    store_traits,
                );
            }
            false
        }
        Expr::Call(call) => {
            if let Expr::Path(path) = &*call.func
                && path.path.segments.last().is_some_and(|segment| {
                    matches!(segment.ident.to_string().as_str(), "clone" | "cloned")
                })
                && let Some(first) = call.args.first()
            {
                return is_store_receiver(first, scopes, type_scopes, owner, model, store_traits);
            }
            false
        }
        Expr::Index(index) => {
            is_store_receiver(&index.expr, scopes, type_scopes, owner, model, store_traits)
        }
        _ => false,
    }
}

fn bind_store_pat(
    pat: &Pat,
    init: &Expr,
    scopes: &mut [HashSet<String>],
    store_fields: &BTreeSet<String>,
) {
    if is_store_like_expr(init, scopes, store_fields) {
        let mut names = Vec::new();
        pat_idents(pat, &mut names);
        if let Some(scope) = scopes.last_mut() {
            scope.extend(names);
        }
    }
}

fn bind_store_pat_typed(
    pat: &Pat,
    init: &Expr,
    scopes: &mut [HashSet<String>],
    type_scopes: &[HashMap<String, TypeSet>],
    owner: Option<&str>,
    model: &Model,
    store_traits: &BTreeSet<String>,
) {
    let store_like = is_store_receiver(init, scopes, type_scopes, owner, model, store_traits);
    let mut names = Vec::new();
    pat_idents(pat, &mut names);
    if let Some(scope) = scopes.last_mut() {
        for name in names {
            if store_like {
                scope.insert(name);
            } else {
                scope.insert(format!("!{name}"));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Type/field model
// ---------------------------------------------------------------------------

struct Model {
    store_fields: BTreeSet<String>,
    fields: FieldMap,
    returns: ReturnMap,
}

struct ModelCollector<'a> {
    store_traits: &'a BTreeSet<String>,
    store_fields: BTreeSet<String>,
    fields: FieldMap,
    returns: ReturnMap,
    current_owner: Option<String>,
}

impl ModelCollector<'_> {
    fn record_fields(&mut self, owner: &str, fields: &syn::Fields) {
        if let syn::Fields::Named(named) = fields {
            for field in &named.named {
                let Some(ident) = &field.ident else {
                    continue;
                };
                let name = ident.to_string();
                if type_has_store(&field.ty, self.store_traits) {
                    self.store_fields.insert(name.clone());
                }
                let heads = type_heads(&field.ty);
                if !heads.is_empty() {
                    self.fields
                        .entry(owner.to_owned())
                        .or_default()
                        .insert(name, heads);
                }
            }
        }
    }

    fn record_return(&mut self, owner: Option<&str>, sig: &syn::Signature) {
        if let syn::ReturnType::Type(_, ty) = &sig.output {
            let heads = type_heads(ty);
            if !heads.is_empty() {
                self.returns
                    .entry((owner.map(str::to_owned), sig.ident.to_string()))
                    .or_default()
                    .extend(heads);
            }
        }
    }
}

impl<'ast> Visit<'ast> for ModelCollector<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        visit::visit_item_mod(self, item);
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let owner = match &*item.self_ty {
            Type::Path(path) => path
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string()),
            _ => None,
        };
        let saved = self.current_owner.replace(owner.unwrap_or_default());
        if self.current_owner.as_deref() == Some("") {
            self.current_owner = None;
        }
        visit::visit_item_impl(self, item);
        self.current_owner = saved;
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let owner = self.current_owner.clone();
        self.record_return(owner.as_deref(), &item.sig);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        self.record_return(None, &item.sig);
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let owner = item.ident.to_string();
        self.record_fields(&owner, &item.fields);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let owner = item.ident.to_string();
        for variant in &item.variants {
            self.record_fields(&owner, &variant.fields);
        }
    }
}

fn build_model(asts: &[(String, syn::File)], store_traits: &BTreeSet<String>) -> Model {
    let mut collector = ModelCollector {
        store_traits,
        store_fields: BTreeSet::new(),
        fields: FieldMap::new(),
        returns: ReturnMap::new(),
        current_owner: None,
    };
    for (_, ast) in asts {
        collector.visit_file(ast);
    }
    Model {
        store_fields: collector.store_fields,
        fields: collector.fields,
        returns: collector.returns,
    }
}

// ---------------------------------------------------------------------------
// Store traits from storage-sqlite impls + core supertraits
// ---------------------------------------------------------------------------

fn collect_store_impl_traits(ast: &syn::File, out: &mut BTreeSet<String>) {
    struct ImplCollector<'a>(&'a mut BTreeSet<String>);
    impl<'ast> Visit<'ast> for ImplCollector<'_> {
        fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
            if item.attrs.iter().any(is_cfg_test) {
                return;
            }
            visit::visit_item_mod(self, item);
        }
        fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
            if item.attrs.iter().any(is_cfg_test) {
                return;
            }
            if let Some((_, path, _)) = &item.trait_
                && let Type::Path(self_ty) = &*item.self_ty
                && self_ty
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "SqliteTransferStore")
                && let Some(trait_name) = path.segments.last()
            {
                self.0.insert(trait_name.ident.to_string());
            }
            visit::visit_item_impl(self, item);
        }
    }
    ImplCollector(out).visit_file(ast);
}

fn collect_trait_supertraits(ast: &syn::File, out: &mut Vec<(String, Vec<String>)>) {
    struct TraitCollector<'a>(&'a mut Vec<(String, Vec<String>)>);
    impl<'ast> Visit<'ast> for TraitCollector<'_> {
        fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
            if item.attrs.iter().any(is_cfg_test) {
                return;
            }
            visit::visit_item_mod(self, item);
        }
        fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
            let supers: Vec<String> = item
                .supertraits
                .iter()
                .filter_map(|bound| match bound {
                    syn::TypeParamBound::Trait(bound) => bound
                        .path
                        .segments
                        .last()
                        .map(|segment| segment.ident.to_string()),
                    _ => None,
                })
                .collect();
            self.0.push((item.ident.to_string(), supers));
            visit::visit_item_trait(self, item);
        }
    }
    TraitCollector(out).visit_file(ast);
}

pub(crate) fn sqlite_store_traits(sources: &[(String, String)]) -> BTreeSet<String> {
    let repo = root();
    let mut traits = BTreeSet::new();
    for file in rust_files(&repo.join("crates/storage-sqlite/src/store")) {
        let source =
            fs::read_to_string(&file).unwrap_or_else(|error| panic!("read {file:?}: {error}"));
        let ast =
            syn::parse_file(&source).unwrap_or_else(|error| panic!("parse {file:?}: {error}"));
        collect_store_impl_traits(&ast, &mut traits);
    }
    let mut supertraits = Vec::new();
    for (path, source) in sources {
        if !path.starts_with("crates/core/src/") {
            continue;
        }
        let ast = match syn::parse_file(source) {
            Ok(ast) => ast,
            Err(_) => continue,
        };
        if has_inner_cfg_test(&ast) {
            continue;
        }
        collect_trait_supertraits(&ast, &mut supertraits);
    }
    loop {
        let before = traits.len();
        for (name, supers) in &supertraits {
            if !traits.contains(name) && supers.iter().any(|sup| traits.contains(sup)) {
                traits.insert(name.clone());
            }
        }
        if traits.len() == before {
            break;
        }
    }
    traits
}

// ---------------------------------------------------------------------------
// Pass 1: synchronous helpers that reach the writer, keyed by owner + name
// ---------------------------------------------------------------------------

#[derive(Default)]
struct KeySummary {
    sync_direct_writer: bool,
    sync_callees: BTreeSet<FnKey>,
}

struct SummaryScan<'a> {
    writer_names: &'a BTreeSet<String>,
    model: &'a Model,
    store_traits: &'a BTreeSet<String>,
    current_owner: Option<String>,
    async_depth: usize,
    blocking_depth: usize,
    scopes: Vec<HashSet<String>>,
    type_scopes: Vec<HashMap<String, TypeSet>>,
    spawned_closures: HashSet<String>,
    direct_writer: bool,
    callees: BTreeSet<FnKey>,
}

impl SummaryScan<'_> {
    fn in_sync_context(&self) -> bool {
        self.async_depth == 0 && self.blocking_depth == 0
    }

    fn is_store_like(&self, expr: &Expr) -> bool {
        is_store_receiver(
            expr,
            &self.scopes,
            &self.type_scopes,
            self.current_owner.as_deref(),
            self.model,
            self.store_traits,
        )
    }

    fn infer_types(&self, expr: &Expr) -> TypeSet {
        receiver_types(
            expr,
            self.current_owner.as_deref(),
            &self.type_scopes,
            &self.model.fields,
            &self.model.returns,
        )
    }

    fn bind_pat(&mut self, pat: &Pat, init: &Expr) {
        let types = self.infer_types(init);
        bind_store_pat_typed(
            pat,
            init,
            &mut self.scopes,
            &self.type_scopes,
            self.current_owner.as_deref(),
            self.model,
            self.store_traits,
        );
        bind_type_pat(pat, types, &mut self.type_scopes);
    }
}

impl<'ast> SummaryScan<'_> {
    fn visit_closure_body(&mut self, closure: &'ast syn::ExprClosure, blocking: bool) {
        if blocking {
            self.blocking_depth += 1;
        }
        let is_async = closure.asyncness.is_some();
        if is_async {
            self.async_depth += 1;
        }
        let scope = closure_param_scope(closure, self.store_traits);
        self.scopes.push(scope);
        self.type_scopes.push(closure_param_type_scope(closure));
        self.visit_expr(&closure.body);
        self.type_scopes.pop();
        self.scopes.pop();
        if is_async {
            self.async_depth -= 1;
        }
        if blocking {
            self.blocking_depth -= 1;
        }
    }

    fn visit_wrapper_args(
        &mut self,
        args: &'ast syn::punctuated::Punctuated<Expr, syn::Token![,]>,
    ) {
        for arg in args {
            self.visit_wrapper_arg(arg);
        }
    }

    fn visit_wrapper_arg(&mut self, arg: &'ast Expr) {
        let stripped = strip_group(arg);
        match stripped {
            Expr::Closure(closure) => self.visit_closure_body(closure, true),
            Expr::Reference(reference) => self.visit_wrapper_arg(&reference.expr),
            Expr::Block(block) => {
                if let Some((last, init)) = block.block.stmts.split_last() {
                    for stmt in init {
                        self.visit_stmt(stmt);
                    }
                    match last {
                        syn::Stmt::Expr(inner, None) => self.visit_wrapper_arg(inner),
                        other => self.visit_stmt(other),
                    }
                }
            }
            _ => self.visit_expr(arg),
        }
    }
}

impl<'ast> Visit<'ast> for SummaryScan<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        visit::visit_item_mod(self, item);
    }

    fn visit_item_fn(&mut self, _item: &'ast syn::ItemFn) {
        // Nested function items are not part of the enclosing helper.
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.scopes.push(HashSet::new());
        self.type_scopes.push(HashMap::new());
        visit::visit_block(self, block);
        self.type_scopes.pop();
        self.scopes.pop();
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Some(init) = &local.init {
            if let (Some(name), Some(closure)) =
                (pat_binding_name(&local.pat), closure_arg(&init.expr))
                && self.spawned_closures.contains(&name)
            {
                self.visit_closure_body(closure, true);
                return;
            }
            self.bind_pat(&local.pat, &init.expr);
        }
        visit::visit_local(self, local);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Expr::Let(let_expr) = expr {
            self.bind_pat(&let_expr.pat, &let_expr.expr);
        }
        visit::visit_expr(self, expr);
    }

    fn visit_expr_async(&mut self, expr: &'ast syn::ExprAsync) {
        self.async_depth += 1;
        self.visit_block(&expr.block);
        self.async_depth -= 1;
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        self.visit_closure_body(closure, false);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if self.in_sync_context() {
            let receiver_store = self.is_store_like(&call.receiver);
            if self.writer_names.contains(&method) && receiver_store {
                self.direct_writer = true;
            } else if !receiver_store {
                for owner in self.infer_types(&call.receiver) {
                    self.callees.insert((Some(owner), method.clone()));
                }
            }
        }
        if BLOCKING_WRAPPERS.contains(&method.as_str()) {
            self.visit_expr(&call.receiver);
            self.visit_wrapper_args(&call.args);
        } else {
            visit::visit_expr_method_call(self, call);
        }
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let name = path
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string())
                .unwrap_or_default();
            if !name.is_empty() && self.in_sync_context() {
                if self.writer_names.contains(&name)
                    && call.args.first().is_some_and(|arg| self.is_store_like(arg))
                {
                    self.direct_writer = true;
                } else if let Some(key) = call_key(&path.path, self.current_owner.as_deref()) {
                    self.callees.insert(key);
                }
            }
            if BLOCKING_WRAPPERS.contains(&name.as_str()) {
                self.visit_wrapper_args(&call.args);
                return;
            }
        }
        visit::visit_expr_call(self, call);
    }
}

struct SummaryCollector<'a> {
    writer_names: &'a BTreeSet<String>,
    model: &'a Model,
    store_traits: &'a BTreeSet<String>,
    summaries: BTreeMap<FnKey, KeySummary>,
    current_owner: Option<String>,
}

impl SummaryCollector<'_> {
    fn record(&mut self, owner: Option<String>, sig: &syn::Signature, block: &syn::Block) {
        if sig.asyncness.is_some() {
            return;
        }
        let key = (owner.clone(), sig.ident.to_string());
        let mut scan = SummaryScan {
            writer_names: self.writer_names,
            model: self.model,
            store_traits: self.store_traits,
            current_owner: owner,
            async_depth: 0,
            blocking_depth: 0,
            scopes: vec![param_store_scope(sig, self.store_traits)],
            type_scopes: vec![param_type_scope(sig)],
            spawned_closures: spawned_closure_names(block),
            direct_writer: false,
            callees: BTreeSet::new(),
        };
        scan.visit_block(block);
        let entry = self.summaries.entry(key).or_default();
        entry.sync_direct_writer |= scan.direct_writer;
        entry.sync_callees.extend(scan.callees);
    }
}

impl<'ast> Visit<'ast> for SummaryCollector<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        visit::visit_item_mod(self, item);
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let owner = match &*item.self_ty {
            Type::Path(path) => path
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string()),
            _ => None,
        };
        let saved = self.current_owner.clone();
        self.current_owner = owner;
        visit::visit_item_impl(self, item);
        self.current_owner = saved;
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        self.record(None, &item.sig, &item.block);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        self.record(self.current_owner.clone(), &item.sig, &item.block);
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        if let Some(block) = &item.default {
            self.record(self.current_owner.clone(), &item.sig, block);
        }
    }
}

fn helper_keys(
    asts: &[(String, syn::File)],
    writer_names: &BTreeSet<String>,
    model: &Model,
    store_traits: &BTreeSet<String>,
) -> BTreeSet<FnKey> {
    let mut collector = SummaryCollector {
        writer_names,
        model,
        store_traits,
        summaries: BTreeMap::new(),
        current_owner: None,
    };
    for (_, ast) in asts {
        collector.visit_file(ast);
    }
    let summaries = collector.summaries;
    let mut helpers = BTreeSet::new();
    loop {
        let mut changed = false;
        for (key, summary) in &summaries {
            if helpers.contains(key) {
                continue;
            }
            if summary.sync_direct_writer
                || summary
                    .sync_callees
                    .iter()
                    .any(|callee| helpers.contains(callee))
            {
                helpers.insert(key.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    helpers
}

fn parse_sources(sources: &[(String, String)]) -> Vec<(String, syn::File)> {
    sources
        .iter()
        .filter_map(|(path, source)| {
            let ast =
                syn::parse_file(source).unwrap_or_else(|error| panic!("parse {path}: {error}"));
            if has_inner_cfg_test(&ast) {
                None
            } else {
                Some((path.clone(), ast))
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Pass 2: QR-W1 violations
// ---------------------------------------------------------------------------

struct W1Scan<'a> {
    path: &'a str,
    writer_names: &'a BTreeSet<String>,
    helpers: &'a BTreeSet<FnKey>,
    model: &'a Model,
    store_traits: &'a BTreeSet<String>,
    excluded: &'a [(String, String)],
    findings: &'a mut Vec<String>,
    fn_names: Vec<String>,
    current_owner: Option<String>,
    async_depth: usize,
    blocking_depth: usize,
    scopes: Vec<HashSet<String>>,
    type_scopes: Vec<HashMap<String, TypeSet>>,
    spawned_closures: HashSet<String>,
}

impl W1Scan<'_> {
    fn fn_name(&self) -> String {
        self.fn_names.last().cloned().unwrap_or_default()
    }

    fn push(&mut self, message: String) {
        let function = self.fn_name();
        self.findings
            .push(format!("QR-W1 {}: {function}: {message}", self.path));
    }

    fn in_async_worker(&self) -> bool {
        self.async_depth > 0 && self.blocking_depth == 0
    }

    fn is_store_like(&self, expr: &Expr) -> bool {
        is_store_receiver(
            expr,
            &self.scopes,
            &self.type_scopes,
            self.current_owner.as_deref(),
            self.model,
            self.store_traits,
        )
    }

    fn infer_types(&self, expr: &Expr) -> TypeSet {
        receiver_types(
            expr,
            self.current_owner.as_deref(),
            &self.type_scopes,
            &self.model.fields,
            &self.model.returns,
        )
    }

    fn bind_pat(&mut self, pat: &Pat, init: &Expr) {
        let types = self.infer_types(init);
        bind_store_pat_typed(
            pat,
            init,
            &mut self.scopes,
            &self.type_scopes,
            self.current_owner.as_deref(),
            self.model,
            self.store_traits,
        );
        bind_type_pat(pat, types, &mut self.type_scopes);
    }
}

impl<'ast> W1Scan<'_> {
    fn visit_closure_body(&mut self, closure: &'ast syn::ExprClosure, blocking: bool) {
        if blocking {
            self.blocking_depth += 1;
        }
        let is_async = closure.asyncness.is_some();
        if is_async {
            self.async_depth += 1;
        }
        let scope = closure_param_scope(closure, self.store_traits);
        self.scopes.push(scope);
        self.type_scopes.push(closure_param_type_scope(closure));
        self.visit_expr(&closure.body);
        self.type_scopes.pop();
        self.scopes.pop();
        if is_async {
            self.async_depth -= 1;
        }
        if blocking {
            self.blocking_depth -= 1;
        }
    }

    fn visit_wrapper_args(
        &mut self,
        args: &'ast syn::punctuated::Punctuated<Expr, syn::Token![,]>,
    ) {
        for arg in args {
            self.visit_wrapper_arg(arg);
        }
    }

    fn visit_wrapper_arg(&mut self, arg: &'ast Expr) {
        let stripped = strip_group(arg);
        match stripped {
            Expr::Closure(closure) => self.visit_closure_body(closure, true),
            Expr::Reference(reference) => self.visit_wrapper_arg(&reference.expr),
            Expr::Block(block) => {
                if let Some((last, init)) = block.block.stmts.split_last() {
                    for stmt in init {
                        self.visit_stmt(stmt);
                    }
                    match last {
                        syn::Stmt::Expr(inner, None) => self.visit_wrapper_arg(inner),
                        other => self.visit_stmt(other),
                    }
                }
            }
            _ => self.visit_expr(arg),
        }
    }

    fn with_fn(
        &mut self,
        owner: Option<String>,
        name: String,
        is_async: bool,
        sig: &syn::Signature,
        block: &'ast syn::Block,
    ) {
        if self
            .excluded
            .iter()
            .any(|(path, excluded)| path == self.path && excluded == &name)
        {
            return;
        }
        let saved_names = std::mem::take(&mut self.fn_names);
        let saved_owner = self.current_owner.clone();
        let saved_async = self.async_depth;
        let saved_blocking = self.blocking_depth;
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_types = std::mem::take(&mut self.type_scopes);
        let saved_spawned = std::mem::take(&mut self.spawned_closures);
        self.fn_names = vec![name];
        self.current_owner = owner;
        self.async_depth = usize::from(is_async);
        self.blocking_depth = 0;
        self.scopes = vec![param_store_scope(sig, self.store_traits)];
        self.type_scopes = vec![param_type_scope(sig)];
        self.spawned_closures = spawned_closure_names(block);
        self.visit_block(block);
        self.spawned_closures = saved_spawned;
        self.type_scopes = saved_types;
        self.scopes = saved_scopes;
        self.blocking_depth = saved_blocking;
        self.async_depth = saved_async;
        self.current_owner = saved_owner;
        self.fn_names = saved_names;
    }
}

impl<'ast> Visit<'ast> for W1Scan<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        visit::visit_item_mod(self, item);
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let owner = match &*item.self_ty {
            Type::Path(path) => path
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string()),
            _ => None,
        };
        let saved = self.current_owner.clone();
        self.current_owner = owner;
        visit::visit_item_impl(self, item);
        self.current_owner = saved;
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        self.with_fn(
            None,
            item.sig.ident.to_string(),
            item.sig.asyncness.is_some(),
            &item.sig,
            &item.block,
        );
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        let owner = self.current_owner.clone();
        self.with_fn(
            owner,
            item.sig.ident.to_string(),
            item.sig.asyncness.is_some(),
            &item.sig,
            &item.block,
        );
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        if let Some(block) = &item.default {
            let owner = self.current_owner.clone();
            self.with_fn(
                owner,
                item.sig.ident.to_string(),
                item.sig.asyncness.is_some(),
                &item.sig,
                block,
            );
        }
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.scopes.push(HashSet::new());
        self.type_scopes.push(HashMap::new());
        visit::visit_block(self, block);
        self.type_scopes.pop();
        self.scopes.pop();
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Some(init) = &local.init {
            if let (Some(name), Some(closure)) =
                (pat_binding_name(&local.pat), closure_arg(&init.expr))
                && self.spawned_closures.contains(&name)
            {
                self.visit_closure_body(closure, true);
                return;
            }
            self.bind_pat(&local.pat, &init.expr);
        }
        visit::visit_local(self, local);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Expr::Let(let_expr) = expr {
            self.bind_pat(&let_expr.pat, &let_expr.expr);
        }
        visit::visit_expr(self, expr);
    }

    fn visit_expr_async(&mut self, expr: &'ast syn::ExprAsync) {
        self.async_depth += 1;
        self.visit_block(&expr.block);
        self.async_depth -= 1;
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        self.visit_closure_body(closure, false);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if self.in_async_worker() {
            if self.writer_names.contains(&method) && self.is_store_like(&call.receiver) {
                self.push(format!("{method} store call on an async worker"));
            } else if !self.is_store_like(&call.receiver)
                && self.infer_types(&call.receiver).iter().any(|owner| {
                    self.helpers
                        .contains(&(Some(owner.clone()), method.clone()))
                })
            {
                self.push(format!(
                    "helper {method} reaches the writer on an async worker"
                ));
            }
        }
        if BLOCKING_WRAPPERS.contains(&method.as_str()) {
            self.visit_expr(&call.receiver);
            self.visit_wrapper_args(&call.args);
        } else {
            visit::visit_expr_method_call(self, call);
        }
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func {
            let name = path
                .path
                .segments
                .last()
                .map(|segment| segment.ident.to_string())
                .unwrap_or_default();
            if self.in_async_worker() && !name.is_empty() {
                if self.writer_names.contains(&name)
                    && call.args.first().is_some_and(|arg| self.is_store_like(arg))
                {
                    self.push(format!("{name} store call on an async worker"));
                } else if let Some(key) = call_key(&path.path, self.current_owner.as_deref())
                    && self.helpers.contains(&key)
                {
                    self.push(format!(
                        "helper {name} reaches the writer on an async worker"
                    ));
                }
            }
            if BLOCKING_WRAPPERS.contains(&name.as_str()) {
                self.visit_wrapper_args(&call.args);
                return;
            }
        }
        visit::visit_expr_call(self, call);
    }
}

/// Files under `unreported` prefixes are read, so a caller elsewhere of a
/// writing helper in them is found, but their own sites are not reported.
pub(crate) fn qr_w1_violations(
    sources: &[(String, String)],
    writer_names: &BTreeSet<String>,
    store_traits: &BTreeSet<String>,
    excluded: &[(String, String)],
    unreported: &[&str],
) -> Vec<String> {
    let asts = parse_sources(sources);
    let model = build_model(&asts, store_traits);
    let helpers = helper_keys(&asts, writer_names, &model, store_traits);
    let mut findings = Vec::new();
    for (path, ast) in &asts {
        if unreported.iter().any(|prefix| path.starts_with(prefix)) {
            continue;
        }
        let mut scan = W1Scan {
            path,
            writer_names,
            helpers: &helpers,
            model: &model,
            store_traits,
            excluded,
            findings: &mut findings,
            fn_names: Vec::new(),
            current_owner: None,
            async_depth: 0,
            blocking_depth: 0,
            scopes: Vec::new(),
            type_scopes: Vec::new(),
            spawned_closures: HashSet::new(),
        };
        scan.visit_file(ast);
    }
    findings.sort();
    findings.dedup();
    findings
}

// ---------------------------------------------------------------------------
// Pass 2: QR-W2 violations
// ---------------------------------------------------------------------------

struct StoreCallFinder<'a> {
    model: &'a Model,
    store_traits: &'a BTreeSet<String>,
    scopes: Vec<HashSet<String>>,
    found: Vec<String>,
}

impl StoreCallFinder<'_> {
    fn is_store_like(&self, expr: &Expr) -> bool {
        is_store_like_expr(expr, &self.scopes, &self.model.store_fields)
    }
}

impl<'ast> Visit<'ast> for StoreCallFinder<'_> {
    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.scopes.push(HashSet::new());
        visit::visit_block(self, block);
        self.scopes.pop();
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Some(init) = &local.init {
            bind_store_pat(
                &local.pat,
                &init.expr,
                &mut self.scopes,
                &self.model.store_fields,
            );
        }
        visit::visit_local(self, local);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Expr::Let(let_expr) = expr {
            bind_store_pat(
                &let_expr.pat,
                &let_expr.expr,
                &mut self.scopes,
                &self.model.store_fields,
            );
        }
        visit::visit_expr(self, expr);
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        self.scopes
            .push(closure_param_scope(closure, self.store_traits));
        self.visit_expr(&closure.body);
        self.scopes.pop();
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if self.is_store_like(&call.receiver) {
            self.found.push(call.method.to_string());
        }
        visit::visit_expr_method_call(self, call);
    }
}

struct W2Scan<'a> {
    path: &'a str,
    model: &'a Model,
    store_traits: &'a BTreeSet<String>,
    excluded: &'a [(String, String)],
    findings: &'a mut Vec<String>,
    fn_names: Vec<String>,
    scopes: Vec<HashSet<String>>,
}

impl W2Scan<'_> {
    fn fn_name(&self) -> String {
        self.fn_names.last().cloned().unwrap_or_default()
    }
}

impl<'ast> W2Scan<'_> {
    fn scan_closure(&mut self, closure: &'ast syn::ExprClosure, scope_name: &str) {
        let mut scopes = self.scopes.clone();
        scopes.push(closure_param_scope(closure, self.store_traits));
        let mut finder = StoreCallFinder {
            model: self.model,
            store_traits: self.store_traits,
            scopes,
            found: Vec::new(),
        };
        finder.visit_expr(&closure.body);
        let function = self.fn_name();
        for method in finder.found {
            self.findings.push(format!(
                "QR-W2 {}: {function}: store call {method} inside {scope_name}",
                self.path
            ));
        }
    }

    fn scan_args(
        &mut self,
        args: &'ast syn::punctuated::Punctuated<Expr, syn::Token![,]>,
        scope_name: &str,
    ) {
        for arg in args {
            if let Some(closure) = closure_arg(arg) {
                self.scan_closure(closure, scope_name);
            }
        }
    }

    fn with_fn(&mut self, name: String, sig: &syn::Signature, block: &'ast syn::Block) {
        if self
            .excluded
            .iter()
            .any(|(path, excluded)| path == self.path && excluded == &name)
        {
            return;
        }
        let saved_names = std::mem::take(&mut self.fn_names);
        let saved_scopes = std::mem::take(&mut self.scopes);
        self.fn_names = vec![name];
        self.scopes = vec![param_store_scope(sig, self.store_traits)];
        self.visit_block(block);
        self.scopes = saved_scopes;
        self.fn_names = saved_names;
    }
}

impl<'ast> Visit<'ast> for W2Scan<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        visit::visit_item_mod(self, item);
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        visit::visit_item_impl(self, item);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        self.with_fn(item.sig.ident.to_string(), &item.sig, &item.block);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        self.with_fn(item.sig.ident.to_string(), &item.sig, &item.block);
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        if item.attrs.iter().any(is_cfg_test) {
            return;
        }
        if let Some(block) = &item.default {
            self.with_fn(item.sig.ident.to_string(), &item.sig, block);
        }
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.scopes.push(HashSet::new());
        visit::visit_block(self, block);
        self.scopes.pop();
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let Some(init) = &local.init {
            bind_store_pat(
                &local.pat,
                &init.expr,
                &mut self.scopes,
                &self.model.store_fields,
            );
        }
        visit::visit_local(self, local);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Expr::Let(let_expr) = expr {
            bind_store_pat(
                &let_expr.pat,
                &let_expr.expr,
                &mut self.scopes,
                &self.model.store_fields,
            );
        }
        visit::visit_expr(self, expr);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        if COMMITTED_SCOPES.contains(&method.as_str()) {
            self.scan_args(&call.args, &format!("{method} closure"));
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = &*call.func
            && let Some(segment) = path.path.segments.last()
        {
            let name = segment.ident.to_string();
            if COMMITTED_SCOPES.contains(&name.as_str()) {
                self.scan_args(&call.args, &format!("{name} closure"));
            }
        }
        visit::visit_expr_call(self, call);
    }
}

pub(crate) fn qr_w2_violations(
    sources: &[(String, String)],
    store_traits: &BTreeSet<String>,
    excluded: &[(String, String)],
) -> Vec<String> {
    let asts = parse_sources(sources);
    let model = build_model(&asts, store_traits);
    let mut findings = Vec::new();
    for (path, ast) in &asts {
        let mut scan = W2Scan {
            path,
            model: &model,
            store_traits,
            excluded,
            findings: &mut findings,
            fn_names: Vec::new(),
            scopes: Vec::new(),
        };
        scan.visit_file(ast);
    }
    findings.sort();
    findings.dedup();
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(values: &[&str]) -> BTreeSet<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn fixture(source: &str) -> Vec<(String, String)> {
        vec![("crates/core/src/fixture.rs".to_owned(), source.to_owned())]
    }

    fn w1(source: &str) -> Vec<String> {
        qr_w1_violations(
            &fixture(source),
            &names(&["upsert_write_op"]),
            &names(&["LibraryStore"]),
            &[],
            &[],
        )
    }

    #[test]
    fn qr_g1_caller_of_a_helper_in_an_unreported_folder_is_found() {
        let sources = vec![
            (
                "crates/core/src/skipped/state.rs".to_owned(),
                r#"
pub struct Service { store: Arc<dyn LibraryStore> }
impl Service {
    pub fn start(&self) { let _ = self.store.upsert_write_op(); }
    pub async fn own_site(&self) { let _ = self.store.upsert_write_op(); }
}
"#
                .to_owned(),
            ),
            (
                "crates/core/src/caller.rs".to_owned(),
                r#"
impl Service {
    pub async fn status(&self) { self.start(); }
}
"#
                .to_owned(),
            ),
        ];
        let findings = qr_w1_violations(
            &sources,
            &names(&["upsert_write_op"]),
            &names(&["LibraryStore"]),
            &[],
            &["crates/core/src/skipped/"],
        );
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(findings[0].contains("caller.rs"), "{findings:?}");
    }

    #[test]
    fn qr_g1_seeded_direct_store_call_on_async_worker_fails() {
        let findings = w1(r#"
use std::sync::Arc;
pub struct Service { pub store: Arc<dyn LibraryStore> }
impl Service {
    async fn run(&self) {
        let _ = self.store.upsert_write_op("account", &op);
    }
}
"#);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].contains("QR-W1")
                && findings[0].contains("run")
                && findings[0].contains("upsert_write_op"),
            "{findings:?}"
        );
    }

    #[test]
    fn qr_g1_seeded_helper_chain_fails() {
        let findings = w1(r#"
use std::sync::Arc;
pub struct Service { store: Arc<dyn LibraryStore> }
impl Service {
    fn save(&self, op: &Op) {
        let _ = self.store.upsert_write_op("account", op);
    }
    async fn run(&self, op: &Op) {
        self.save(op);
    }
}
"#);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].contains("helper save reaches the writer"),
            "{findings:?}"
        );
    }

    #[test]
    fn qr_g1_seeded_store_ref_call_fails() {
        let findings = w1(r#"
use std::sync::Arc;
pub struct Service { store: Option<Arc<dyn LibraryStore>> }
impl Service {
    fn store_ref(&self) -> Result<&Arc<dyn LibraryStore>, E> {
        self.store.as_ref().ok_or(E)
    }
    async fn run(&self) {
        let _ = self.store_ref()?.upsert_write_op("account", &op);
    }
}
"#);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].contains("upsert_write_op store call on an async worker"),
            "{findings:?}"
        );
    }

    #[test]
    fn qr_g1_same_name_method_on_other_type_does_not_match() {
        let findings = w1(r#"
use std::sync::Arc;
pub struct Other;
impl Other { fn upsert_write_op(&self) {} }
pub struct Service { store: Arc<dyn LibraryStore>, other: Other }
impl Service {
    async fn run(&self) {
        self.other.upsert_write_op();
    }
}
"#);
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn qr_g1_same_name_helper_on_other_type_does_not_match() {
        let findings = w1(r#"
use std::sync::Arc;
pub struct Store { store: Arc<dyn LibraryStore> }
impl Store {
    fn save(&self) { let _ = self.store.upsert_write_op("account", &op); }
}
pub struct Other;
impl Other { fn save(&self) {} }
pub struct Service { other: Other }
impl Service {
    async fn run(&self) { self.other.save(); }
}
"#);
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn qr_g1_blocking_closure_is_allowed() {
        let findings = w1(r#"
use std::sync::Arc;
pub struct Service { store: Arc<dyn LibraryStore> }
impl Service {
    async fn run(&self) {
        let store = self.store.clone();
        let _ = spawn_blocking(move || store.upsert_write_op("account", &op)).await;
    }
}
"#);
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn qr_g1_seeded_with_committed_store_call_fails() {
        let sources = fixture(
            r#"
use std::sync::Arc;
pub struct Service { session: Session, store: Arc<dyn LibraryStore> }
impl Service {
    fn save(&self, expected: &str) {
        self.session.with_committed_account(expected, None, |_, account| {
            self.store.upsert_write_op(account, &op)
        })
    }
}
"#,
        );
        let findings = qr_w2_violations(&sources, &names(&["LibraryStore"]), &[]);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings[0].contains("QR-W2")
                && findings[0].contains("save")
                && findings[0].contains("upsert_write_op"),
            "{findings:?}"
        );
    }
}
