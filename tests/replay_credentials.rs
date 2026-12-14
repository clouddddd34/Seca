use serde_json::json;
use std::{fs, io::ErrorKind, net::TcpListener, process::Command};

#[test]
fn rejects_untrusted_credential_configuration_before_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let directory = std::env::temp_dir().join(format!(
        "seca-replay-credentials-{}-{}",
        std::process::id(),
        listener.local_addr().unwrap().port()
    ));
    fs::create_dir(&directory).unwrap();
    let config = directory.join("config.json");
    let report = directory.join("report.json");
    let cases = [
        (None, "SECA_FIXTURE_TOKEN", "Set SECA_REPLAY_ORIGIN"),
        (
            Some("https://example.test"),
            "SECA_FIXTURE_TOKEN",
            "Target must match the trusted origin",
        ),
        (Some(origin.as_str()), "CI_TOKEN", "Use a dedicated SECA_"),
    ];
    let results: Vec<_> = cases
        .into_iter()
        .map(|(trusted_origin, token_env, error)| {
            let value = json!({
                "scope_origin": origin,
                "url": format!("{origin}/fixture"),
                "safe_to_read": true,
                "accounts": [{"label": "fixture", "token_env": token_env, "expected_status": 200}]
            });
            fs::write(&config, value.to_string()).unwrap();
            let mut command = Command::new(env!("CARGO_BIN_EXE_seca"));
            command
                .arg("replay")
                .arg(&config)
                .arg(&report)
                .arg("--authorized")
                .env("SECA_FIXTURE_TOKEN", "synthetic-token")
                .env("CI_TOKEN", "synthetic-token")
                .env_remove("SECA_REPLAY_ORIGIN");
            if let Some(trusted_origin) = trusted_origin {
                command.env("SECA_REPLAY_ORIGIN", trusted_origin);
            }
            (command.output().unwrap(), error)
        })
        .collect();
    let report_exists = report.exists();
    fs::remove_file(&config).unwrap();
    if report_exists {
        fs::remove_file(&report).unwrap();
    }
    fs::remove_dir(directory).unwrap();

    assert!(!report_exists);
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    for (output, expected_error) in results {
        assert!(!output.status.success());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains(expected_error),
            "unexpected error: {stderr}"
        );
        assert!(!stderr.contains("synthetic-token"));
    }
}
