use crate::Result;
use reqwest::{
    blocking::Client,
    header::{HeaderValue, AUTHORIZATION},
    redirect::Policy,
    Url,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::Read,
    net::IpAddr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    scope_origin: String,
    url: String,
    safe_to_read: bool,
    accounts: Vec<Account>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Account {
    label: String,
    token_env: Option<String>,
    expected_status: u16,
    expect_json: Option<Expectation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expectation {
    pointer: String,
    value: Value,
}

const CREDENTIAL_ORIGIN_ENV: &str = "SECA_REPLAY_ORIGIN";

fn parse_web_url(input: &str) -> Result<Url> {
    let url = Url::parse(input).map_err(|_| "Invalid URL")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err("URLs must be HTTP(S) without user information or fragments".into());
    }
    Ok(url)
}

fn parse_origin(input: &str) -> Result<Url> {
    let origin = parse_web_url(input)?;
    if origin.path() != "/" || origin.query().is_some() {
        return Err("An origin must contain only a scheme, host and optional port".into());
    }
    Ok(origin)
}

fn validate_url(config: &Config, remote: bool) -> Result<Url> {
    let scope = parse_origin(&config.scope_origin)?;
    let url = parse_web_url(&config.url)?;
    if scope.origin() != url.origin() {
        return Err("Target must match the exact configured scheme, host and port".into());
    }
    // Only literal loopback IPs qualify. DNS names cannot bypass the remote gate.
    let local = url
        .host_str()
        .unwrap()
        .trim_matches(['[', ']'])
        .parse::<IpAddr>()
        .is_ok_and(|ip| ip.is_loopback());
    if !local && (!remote || url.scheme() != "https") {
        return Err("Non-loopback targets require HTTPS and --allow-remote".into());
    }
    if !config.safe_to_read {
        return Err(
            "Confirm this endpoint has no state-changing behavior with safe_to_read".into(),
        );
    }
    Ok(url)
}

fn validate_credential_origin(url: &Url, trusted_origin: Option<&str>) -> Result<()> {
    let trusted_origin = trusted_origin.ok_or("Set SECA_REPLAY_ORIGIN for authenticated replay")?;
    let origin = parse_origin(trusted_origin).map_err(|_| "Invalid SECA_REPLAY_ORIGIN")?;
    if origin.origin() != url.origin() {
        return Err("Target must match the trusted origin in SECA_REPLAY_ORIGIN".into());
    }
    Ok(())
}

fn validate_token_name(name: &str) -> Result<()> {
    let valid_name = name.strip_prefix("SECA_").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    });
    if !valid_name || name == CREDENTIAL_ORIGIN_ENV {
        return Err("Use a dedicated SECA_ token environment variable with uppercase ASCII letters, digits or underscores".into());
    }
    Ok(())
}

pub fn execute(value: Value, remote: bool) -> Result<Value> {
    let config: Config =
        serde_json::from_value(value).map_err(|_| "Invalid replay configuration")?;
    let url = validate_url(&config, remote)?;
    if !(1..=8).contains(&config.accounts.len()) {
        return Err("Use 1 to 8 accounts".into());
    }
    if config
        .accounts
        .iter()
        .any(|account| account.token_env.is_some())
    {
        let trusted_origin = std::env::var(CREDENTIAL_ORIGIN_ENV).ok();
        validate_credential_origin(&url, trusted_origin.as_deref())?;
    }
    let mut labels = HashSet::new();
    let mut tokens = Vec::new();
    // Validate all inputs and credentials before the first request.
    for account in &config.accounts {
        if account.label.is_empty()
            || account.label.len() > 64
            || !account
                .label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
            || !labels.insert(&account.label)
            || !(100..=599).contains(&account.expected_status)
        {
            return Err(
                "Account labels must be unique simple identifiers; status must be 100–599".into(),
            );
        }
        if let Some(expected) = &account.expect_json {
            if !expected.pointer.is_empty() && !expected.pointer.starts_with('/') {
                return Err("Expected JSON pointer must be empty or begin with /".into());
            }
        }
        tokens.push(match &account.token_env {
            Some(name) => {
                validate_token_name(name)?;
                let token = std::env::var(name)
                    .map_err(|_| "A configured token environment variable is missing")?;
                if token.trim().is_empty() {
                    return Err("A configured token is empty".into());
                }
                let mut header = HeaderValue::from_str(&format!("Bearer {token}"))
                    .map_err(|_| "Invalid bearer token header")?;
                header.set_sensitive(true);
                Some(header)
            }
            None => None,
        });
    }
    let client = Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(3))
        .user_agent("Seca/0.1 authorized-review")
        .build()
        .map_err(|_| "Cannot initialize HTTP client")?;
    let mut observations = Vec::new();
    for (account, token) in config.accounts.iter().zip(tokens) {
        let mut request = client.get(url.clone());
        if let Some(token) = token {
            request = request.header(AUTHORIZATION, token);
        }
        let mut observation =
            json!({"account": account.label, "expected_status": account.expected_status});
        match request.send() {
            Err(_) => observation["error"] = json!("Request failed (transport, TLS, or timeout); details withheld to avoid credential leakage"),
            Ok(response) => {
                let status = response.status().as_u16();
                observation["status"] = json!(status);
                observation["status_matches"] = json!(status == account.expected_status);
                let mut bytes = Vec::new();
                match response.take(65537).read_to_end(&mut bytes) {
                    Err(_) => observation["error"] = json!("Response read failed"),
                    Ok(_) => {
                        let truncated = bytes.len() > 65536;
                        observation["body_truncated"] = json!(truncated);
                        observation["bytes_read"] = json!(bytes.len());
                        if let Some(expected) = &account.expect_json {
                            let body = if truncated { None } else { serde_json::from_slice::<Value>(&bytes).ok() };
                            observation["json_check_evaluated"] = json!(body.is_some());
                            observation["json_matches"] = match body {
                                Some(body) => json!(body.pointer(&expected.pointer) == Some(&expected.value)),
                                None => Value::Null,
                            };
                        }
                    }
                }
            }
        }
        let failed = observation.get("error").is_some();
        observations.push(observation);
        if failed {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(
        json!({"schema_version": 1, "tool": "seca", "version": env!("CARGO_PKG_VERSION"),
        "observed_at_unix": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
        "method": "GET", "accounts_planned": config.accounts.len(), "accounts_attempted": observations.len(),
        "note": "Observations only, not vulnerability verdicts. URL, credentials, headers, and response bodies are deliberately omitted. Keep a redacted reproduction separately.",
        "observations": observations}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config(url: &str, scope: &str) -> Config {
        Config {
            url: url.into(),
            scope_origin: scope.into(),
            safe_to_read: true,
            accounts: vec![],
        }
    }
    #[test]
    fn gates_scope_and_remote_transport() {
        assert!(validate_url(
            &config("http://127.0.0.1:8765/me", "http://127.0.0.1:8765"),
            false
        )
        .is_ok());
        assert!(validate_url(
            &config("http://127.0.0.1:8766/me", "http://127.0.0.1:8765"),
            false
        )
        .is_err());
        assert!(validate_url(
            &config("http://example.test/me", "http://example.test"),
            true
        )
        .is_err());
        assert!(validate_url(
            &config("https://example.test/me", "https://example.test"),
            false
        )
        .is_err());
        assert!(validate_url(
            &config("https://example.test/me", "https://example.test"),
            true
        )
        .is_ok());
        assert!(validate_url(
            &config("http://token@127.0.0.1/me", "http://127.0.0.1"),
            false
        )
        .is_err());
        assert!(validate_url(&config("file:///tmp/file", "file:///"), false).is_err());
    }

    #[test]
    fn requires_a_dedicated_token_variable() {
        assert!(validate_token_name("SECA_TEST_1").is_ok());
        for name in [
            "CI_TOKEN",
            "seca_TEST",
            "SECA_",
            "SECA_bad",
            "SECA_A=B",
            CREDENTIAL_ORIGIN_ENV,
        ] {
            assert!(validate_token_name(name).is_err(), "accepted {name}");
        }
    }

    #[test]
    fn credential_origin_must_match_scheme_host_and_port() {
        let url = Url::parse("https://fixture.test/items").unwrap();
        assert!(validate_credential_origin(&url, Some("https://fixture.test:443")).is_ok());
        for origin in [
            "http://fixture.test",
            "https://other.test",
            "https://fixture.test:8443",
            "https://fixture.test/path",
            "https://fixture.test/?query",
            "https://fixture.test/#fragment",
            "https://user@fixture.test",
        ] {
            assert!(
                validate_credential_origin(&url, Some(origin)).is_err(),
                "accepted {origin}"
            );
        }
        assert!(validate_credential_origin(&url, None).is_err());
    }
}
