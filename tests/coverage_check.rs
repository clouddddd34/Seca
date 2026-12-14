use serde_json::{json, Value};
use std::process::Command;

#[test]
fn sample_pr_gap_clears_with_an_approved_rule_and_passing_result() {
    for (matrix, expected) in [
        (
            "examples/authorization-matrix.json",
            json!([{"kind": "missing_approved_rule"}]),
        ),
        ("examples/coverage/reviewed-matrix.json", json!([])),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_seca"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args([
                "coverage-check",
                "examples/coverage/base.json",
                "examples/coverage/proposed.json",
                matrix,
                "examples/coverage/test-results.json",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["routes_checked"], 1);
        assert_eq!(
            report["routes_with_gaps"],
            usize::from(expected != json!([]))
        );
        assert_eq!(
            report["routes"],
            json!([{
                "method": "GET",
                "path": "/status",
                "change": "added",
                "gaps": expected,
            }])
        );
    }
}
