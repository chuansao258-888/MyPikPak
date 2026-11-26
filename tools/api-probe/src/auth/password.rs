use crate::{
    auth::tokens,
    identity,
    model::{Error, Result},
    signing,
};
use reqwest::Client;
use serde_json::{Value, json};
use std::io::{self, Write};

pub async fn login() -> Result<()> {
    let identity = identity::load()?;
    print!("Username: ");
    io::stdout().flush()?;
    let mut username = String::new();
    io::stdin().read_line(&mut username)?;
    let username = username.trim().to_string();
    if username.is_empty() {
        return Err(Error("username is required".into()));
    }
    let password = rpassword::prompt_password("Password: ")
        .map_err(|_| Error("password input failed".into()))?;
    let device = tokens::device_id()?;
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|_| Error("network client initialization failed".into()))?;
    let sign = signing::captcha(&identity, &device);
    let key = if username.starts_with('+') {
        "phone_number"
    } else if username.contains('@') {
        "email"
    } else {
        "username"
    };
    let captcha=client.post(format!("https://{}/v1/shield/captcha/init",identity.user_host)).json(&json!({"client_id":identity.client_id,"action":"POST:/v1/auth/signin","device_id":device,"captcha_token":"","meta":{key:username,"captcha_sign":sign,"client_version":identity.client_version,"package_name":identity.package_name,"timestamp":identity.shield_captcha_timestamp}})).send().await.map_err(|_|Error("captcha initialization failed".into()))?;
    let document = captcha
        .json::<Value>()
        .await
        .map_err(|_| Error("captcha initialization response invalid".into()))?;
    let Some(captcha_token) = document.get("captcha_token").and_then(Value::as_str) else {
        if let Some(url) = document
            .get("url")
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("https://"))
        {
            println!(
                "Verification is required. Open this official verification URL:\n{url}\nThen run login again."
            );
            return Ok(());
        }
        return Err(Error(
            "captcha initialization returned unsupported challenge".into(),
        ));
    };
    let response = client
        .post(format!("https://{}/v1/auth/signin", identity.user_host))
        .header("x-device-id", device)
        .header("x-captcha-token", captcha_token)
        .json(&json!({"client_id":identity.client_id,"username":username,"password":password}))
        .send()
        .await
        .map_err(|_| Error("signin network failed".into()))?;
    let status = response.status();
    let value = response
        .json::<Value>()
        .await
        .map_err(|_| Error("signin response invalid".into()))?;
    if !status.is_success() {
        return Err(Error(format!(
            "signin failed ({}xx)",
            status.as_u16() / 100
        )));
    }
    tokens::save(&tokens::from_response(&value, true)?)?;
    println!("login completed; credentials were stored in Windows Credential Manager");
    Ok(())
}
