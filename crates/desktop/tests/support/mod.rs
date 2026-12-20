#![allow(dead_code)]

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_rust_files(dir, &mut files);
    files.sort();
    files
}

fn collect_rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            collect_rust_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

pub fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

// Resolve external module declarations. A filename alone never grants exclusion.
// Mixed-production imports win, and orphans remain scanned.
pub fn exclude_test_modules(files: &mut Vec<(String, String)>) {
    let names: BTreeSet<_> = files.iter().map(|(name, _)| name.clone()).collect();
    let mut parents = BTreeMap::<String, Vec<(&str, bool)>>::new();
    for (name, source) in files.iter() {
        if !source.contains("mod ") && !source.contains("mod\n") {
            continue;
        }
        let path = Path::new(name);
        let folder = path.parent().unwrap();
        let ast = syn::parse_file(source).unwrap();
        for item in ast.items {
            let syn::Item::Mod(module) = item else {
                continue;
            };
            if module.content.is_some() {
                continue;
            }
            let test = module.attrs.iter().any(is_cfg_test);
            let explicit = module.attrs.iter().find_map(|a| {
                if a.path().is_ident("path")
                    && let syn::Meta::NameValue(v) = &a.meta
                    && let syn::Expr::Lit(value) = &v.value
                    && let syn::Lit::Str(s) = &value.lit
                {
                    return Some(s.value());
                }
                None
            });
            let stem = path.file_stem().unwrap().to_str().unwrap();
            let dir = if matches!(stem, "lib" | "main" | "mod") {
                folder.to_owned()
            } else {
                folder.join(stem)
            };
            let targets = if let Some(rel) = explicit {
                vec![folder.join(rel)]
            } else {
                vec![
                    dir.join(format!("{}.rs", module.ident)),
                    dir.join(format!("{}/mod.rs", module.ident)),
                ]
            };
            for target in targets {
                let key = target.to_str().unwrap().replace('\\', "/");
                if names.contains(&key) {
                    parents.entry(key).or_default().push((name, test));
                }
            }
        }
    }
    let mut excluded = BTreeSet::new();
    loop {
        let before = excluded.len();
        for (file, edges) in &parents {
            if edges
                .iter()
                .all(|(parent, test)| *test || excluded.contains(*parent))
            {
                excluded.insert(file.clone());
            }
        }
        if before == excluded.len() {
            break;
        }
    }
    files.retain(|(name, _)| !excluded.contains(name));
}

pub fn has_inner_cfg_test(file: &syn::File) -> bool {
    file.attrs.iter().any(is_cfg_test)
}

/// Evaluate with test=false. Unknown features may be either true or false.
/// Only a predicate that cannot hold in production exempts an item.
pub fn production_cfg(meta: &syn::Meta) -> Option<bool> {
    use syn::{Meta, Token, punctuated::Punctuated};
    if let Meta::Path(path) = meta {
        return path.is_ident("test").then_some(false);
    }
    let Meta::List(list) = meta else { return None };
    let nested = list
        .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
        .ok()?;
    if list.path.is_ident("not") && nested.len() == 1 {
        return production_cfg(nested.first()?).map(|value| !value);
    }
    let all = list.path.is_ident("all");
    if !all && !list.path.is_ident("any") {
        return None;
    }
    let mut result = Some(all);
    for item in nested {
        match production_cfg(&item) {
            Some(value) if value != all => return Some(value),
            None => result = None,
            _ => {}
        }
    }
    result
}

/// `#[tauri::command]`, an imported `#[command]`, or either behind a `cfg_attr`
/// that can hold in production.
pub fn attr_is_command(attrs: &[syn::Attribute]) -> bool {
    fn names_command(meta: &syn::Meta) -> bool {
        meta.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "command")
            || conditional_names_command(meta)
    }
    fn conditional_names_command(meta: &syn::Meta) -> bool {
        use syn::{Meta, Token, punctuated::Punctuated};
        let Meta::List(list) = meta else { return false };
        if !list.path.is_ident("cfg_attr") {
            return false;
        }
        let Ok(args) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) else {
            return false;
        };
        args.first().and_then(production_cfg) != Some(false)
            && args.iter().skip(1).any(names_command)
    }
    attrs.iter().any(|attr| names_command(&attr.meta))
}

pub fn is_cfg_test(attr: &syn::Attribute) -> bool {
    attr.path().is_ident("cfg")
        && attr
            .parse_args::<syn::Meta>()
            .ok()
            .as_ref()
            .and_then(production_cfg)
            == Some(false)
}
