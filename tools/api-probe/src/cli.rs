use crate::{
    auth::{password, provider, tokens},
    identity, manifest,
    model::{Error, Result},
    runner,
};
use serde_json::Value;
use std::path::Path;
pub async fn run(args: Vec<String>) -> Result<()> {
    match args.as_slice(){[command,path] if command=="check"=>check(Path::new(path)),[command,path] if command=="init-identity"=>identity::extract(Path::new(path)),[command] if command=="logout"=>{tokens::clear()?;println!("local probe credentials cleared");Ok(())},[command] if command=="whoami"=>whoami().await,[command,provider_name] if command=="login"&&provider_name=="--provider=google"=>provider::login_google().await,[command,flag,value] if command=="login"&&flag=="--provider"&&value=="google"=>provider::login_google().await,[command,provider_name] if command=="login"&&provider_name=="--provider=password"=>password::login().await,[command,flag,value] if command=="login"&&flag=="--provider"&&value=="password"=>password::login().await,[command] if command=="login"=>provider::login_google().await,[command,path] if command=="run"=>runner::run(Path::new(path)).await,_=>Err(Error("usage: mypikpak-probe <init-identity ARCHIVE|login --provider google|login --provider password|logout|whoami|check MANIFEST|run MANIFEST>".into()))}
}
/// Offline validation: reads the manifest, enforces the read-only caps, prints the request plan.
/// No session, no captcha, no network.
fn check(path: &Path) -> Result<()> {
    let manifest = manifest::load(path)?;
    let mut shapes = std::collections::BTreeSet::new();
    let mut actions = std::collections::BTreeSet::new();
    let mut placeholders = std::collections::BTreeSet::new();
    for op in &manifest.operations {
        shapes.insert(format!("{} {}", op.method, op.path));
        actions.insert(crate::auth::captcha::action(&op.method, &op.path));
        for text in [&op.path, op.query.as_deref().unwrap_or_default()] {
            for (_, _, name) in crate::model::spans(text) {
                placeholders.insert(name);
            }
        }
        if let Some(body) = &op.body {
            for (_, _, name) in crate::model::spans(&body.to_string()) {
                placeholders.insert(name);
            }
        }
    }
    println!(
        "{}: {} operations, {} request shapes, up to {} captcha tokens, budget {} requests.",
        manifest.source_version,
        manifest.operations.len(),
        shapes.len(),
        actions.len(),
        manifest.budgets.max_requests
    );
    for action in actions {
        println!("  action: {action}");
    }
    for line in shapes {
        println!("  shape: {line}");
    }
    for name in placeholders {
        println!("  placeholder: {name}");
    }
    Ok(())
}
async fn whoami() -> Result<()> {
    let (identity, tokens, device, client) = tokens::session(20).await?;
    let response = client
        .get(format!("https://{}/v1/user/me", identity.user_host))
        .bearer_auth(tokens.access_token)
        .header("x-device-id", device)
        .send()
        .await
        .map_err(|_| Error("whoami network request failed".into()))?;
    let value = response
        .json::<Value>()
        .await
        .map_err(|_| Error("whoami response invalid".into()))?;
    let region = value
        .get("region")
        .or_else(|| value.get("country"))
        .and_then(Value::as_str)
        .unwrap_or("unavailable");
    let tier = value
        .pointer("/vip/level")
        .or_else(|| value.get("tier"))
        .and_then(Value::as_str)
        .unwrap_or("unavailable");
    println!("account tier: {tier}\nregion: {region}");
    Ok(())
}
