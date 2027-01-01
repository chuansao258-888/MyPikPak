//! Verify the private desktop scheduler itself. The writer behavior is covered
//! separately by storage-sqlite's library_tags integration tests.
use syn::{Expr, Item, Pat, Stmt};

const ENTITIES: &str = include_str!("../src/commands/library/entities.rs");

fn named(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Path(p) if p.path.is_ident(name))
}

/// `let <name> = <init>;`
fn bound<'a>(stmt: &'a Stmt, name: &str) -> Option<&'a Expr> {
    let Stmt::Local(local) = stmt else {
        return None;
    };
    matches!(&local.pat, Pat::Ident(id) if id.ident == name)
        .then(|| local.init.as_ref().map(|init| init.expr.as_ref()))
        .flatten()
}

fn nfo_schedule_is_bounded(source: &str) -> bool {
    let Ok(file) = syn::parse_file(source) else {
        return false;
    };
    let Some(Item::Fn(schedule)) = file
        .items
        .iter()
        .find(|item| matches!(item, Item::Fn(f) if f.sig.ident == "schedule_nfo_writes"))
    else {
        return false;
    };
    let [
        Stmt::Expr(Expr::If(empty), _),
        taken,
        Stmt::Expr(Expr::MethodCall(spawn), _),
    ] = schedule.block.stmts.as_slice()
    else {
        return false;
    };
    if !matches!(empty.cond.as_ref(), Expr::MethodCall(c) if c.method == "is_empty" && named(&c.receiver,"op_ids"))
        || !matches!(
            empty.then_branch.stmts.as_slice(),
            [Stmt::Expr(Expr::Return(_), _)]
        )
        || empty.else_branch.is_some()
        || !named(&spawn.receiver, "tasks")
        || spawn.method != "spawn"
    {
        return false;
    }
    let Some(Expr::Async(task)) = spawn.args.last() else {
        return false;
    };
    let [
        held,
        Stmt::Expr(Expr::Await(delay), _),
        Stmt::Expr(Expr::ForLoop(batch), _),
    ] = task.block.stmts.as_slice()
    else {
        return false;
    };
    // CLI-R5: the app stays open until the last file is written.
    if !matches!(bound(taken, "work"), Some(Expr::MethodCall(c)) if c.method == "enter_request")
        || !bound(held, "_work").is_some_and(|kept| named(kept, "work"))
    {
        return false;
    }
    let Expr::Call(sleep) = delay.base.as_ref() else {
        return false;
    };
    let Expr::Path(helper) = sleep.func.as_ref() else {
        return false;
    };
    if !helper
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .eq(["mypikpak_core", "retry", "sleep_for"])
        || sleep.args.len() != 1
        || !named(&sleep.args[0], "NFO_REWRITE_DELAY")
        || !named(&batch.expr, "op_ids")
        || !matches!(batch.pat.as_ref(), Pat::Ident(id) if id.ident=="op_id")
    {
        return false;
    }
    let [Stmt::Local(write)] = batch.body.stmts.as_slice() else {
        return false;
    };
    let Some(Expr::Await(attempt)) = write.init.as_ref().map(|init| init.expr.as_ref()) else {
        return false;
    };
    let Expr::MethodCall(call) = attempt.base.as_ref() else {
        return false;
    };
    named(&call.receiver, "svc")
        && call.method == "write_retry"
        && call.args.len() == 3
        && call
            .args
            .iter()
            .zip(["session", "op_id", "ports"])
            .all(|(arg, name)| matches!(arg, Expr::Reference(r) if named(&r.expr, name)))
}

#[test]
fn nfo_writes_delay_once_and_retry_each_operation_once() {
    assert!(nfo_schedule_is_bounded(ENTITIES));
    for mutation in [
        ENTITIES.replace("let _work = work;", ""),
        ENTITIES.replace("let _work = work;", "let _ = work;"),
        ENTITIES.replace(
            "sleep_for(NFO_REWRITE_DELAY).await;",
            "sleep_for(NFO_REWRITE_DELAY);",
        ),
        ENTITIES.replace(
            "for op_id in op_ids",
            "for op_id in op_ids.into_iter().cycle()",
        ),
        ENTITIES.replace("&op_id, &ports", "&another_id, &ports"),
    ] {
        assert!(!nfo_schedule_is_bounded(&mutation));
    }
}
