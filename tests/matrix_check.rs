use serde_json::{json, Value};
use std::process::Command;

#[test]
fn reports_draft_rules_and_missing_test_links_in_the_example() {
    let output = Command::new(env!("CARGO_BIN_EXE_seca"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["matrix-check", "examples/authorization-matrix.json"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report,
        json!({
            "schema_version": 1,
            "rule_count": 3,
            "approved_rule_count": 2,
            "unresolved_rule_ids": ["orders-admin"],
            "missing_test_link_ids": ["health-anonymous", "orders-admin"]
        })
    );
}
