use crate::{matrix, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

type RouteKey<'a> = (&'a str, &'a str);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    schema_version: u32,
    revision: String,
    routes: Vec<Route>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    method: String,
    path: String,
    fingerprint: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestResults {
    schema_version: u32,
    revision: String,
    tests: Vec<TestResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestResult {
    test_ref: String,
    status: TestStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum TestStatus {
    Passed,
    Failed,
    Skipped,
}

fn is_lower_hex(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

impl Manifest {
    fn index(&self) -> Result<BTreeMap<RouteKey<'_>, &str>> {
        if self.schema_version != 1 {
            return Err("Unsupported route manifest version".into());
        }
        if !matches!(self.revision.len(), 40 | 64) || !is_lower_hex(&self.revision) {
            return Err("Manifest revision must be a full lowercase Git commit hash".into());
        }
        let mut routes = BTreeMap::new();
        for (index, route) in self.routes.iter().enumerate() {
            let row = index + 1;
            matrix::validate_route(&route.method, &route.path)
                .map_err(|error| format!("Route {row}: {error}"))?;
            if route.fingerprint.len() != 64 || !is_lower_hex(&route.fingerprint) {
                return Err(format!(
                    "Route {row}: fingerprint must be lowercase SHA-256 hex"
                ));
            }
            if routes
                .insert(
                    (route.method.as_str(), route.path.as_str()),
                    route.fingerprint.as_str(),
                )
                .is_some()
            {
                return Err(format!("Route {row}: duplicate method and path"));
            }
        }
        Ok(routes)
    }
}

impl TestResults {
    fn index(&self, head_revision: &str) -> Result<HashMap<&str, &TestStatus>> {
        if self.schema_version != 1 {
            return Err("Unsupported test results version".into());
        }
        if self.revision != head_revision {
            return Err("Test results revision must match the proposed route manifest".into());
        }
        let mut statuses = HashMap::new();
        for (index, test) in self.tests.iter().enumerate() {
            if !matrix::valid_reference(&test.test_ref) {
                return Err(format!("Test {}: invalid test reference", index + 1));
            }
            if statuses
                .insert(test.test_ref.as_str(), &test.status)
                .is_some()
            {
                return Err(format!(
                    "Test {}: duplicate test result reference",
                    index + 1
                ));
            }
        }
        Ok(statuses)
    }
}

pub fn check(
    base: &Manifest,
    head: &Manifest,
    matrix: &matrix::Matrix,
    results: &TestResults,
) -> Result<Value> {
    let base_routes = base
        .index()
        .map_err(|error| format!("Base manifest: {error}"))?;
    let head_routes = head
        .index()
        .map_err(|error| format!("Proposed manifest: {error}"))?;
    matrix::validate(matrix)?;
    let test_statuses = results.index(&head.revision)?;

    let mut rules_by_route: HashMap<RouteKey<'_>, Vec<&matrix::Rule>> = HashMap::new();
    for rule in &matrix.rules {
        rules_by_route
            .entry((&rule.method, &rule.path))
            .or_default()
            .push(rule);
    }

    let mut routes = Vec::new();
    let mut routes_with_gaps = 0;
    for (key @ (method, path), fingerprint) in head_routes {
        let change = match base_routes.get(&key) {
            Some(previous) if *previous == fingerprint => continue,
            Some(_) => "modified",
            None => "added",
        };
        let rules = rules_by_route.get(&key).map_or(&[][..], Vec::as_slice);
        let mut gaps = Vec::new();
        if !rules.iter().any(|rule| rule.is_approved()) {
            gaps.push(json!({"kind": "missing_approved_rule"}));
        }
        for rule in rules {
            let gap = match (rule.is_approved(), rule.test_ref.as_deref()) {
                (false, _) => "draft_rule",
                (true, None) => "missing_test_link",
                (true, Some(test_ref)) => match test_statuses.get(test_ref) {
                    Some(TestStatus::Passed) => continue,
                    Some(TestStatus::Failed) => "failed_test",
                    Some(TestStatus::Skipped) => "skipped_test",
                    None => "missing_test_result",
                },
            };
            gaps.push(json!({"kind": gap, "rule_id": rule.id, "test_ref": rule.test_ref}));
        }
        if !gaps.is_empty() {
            routes_with_gaps += 1;
        }
        routes.push(json!({"method": method, "path": path, "change": change, "gaps": gaps}));
    }

    Ok(json!({
        "schema_version": 1,
        "base_revision": base.revision,
        "proposed_revision": head.revision,
        "routes_checked": routes.len(),
        "routes_with_gaps": routes_with_gaps,
        "routes": routes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> (Manifest, Manifest, matrix::Matrix, TestResults) {
        (
            serde_json::from_str(include_str!("../../examples/coverage/base.json")).unwrap(),
            serde_json::from_str(include_str!("../../examples/coverage/proposed.json")).unwrap(),
            serde_json::from_str(include_str!("../../examples/coverage/reviewed-matrix.json"))
                .unwrap(),
            serde_json::from_str(include_str!("../../examples/coverage/test-results.json"))
                .unwrap(),
        )
    }

    #[test]
    fn checks_modified_routes_and_ignores_removed_routes() {
        let (mut base, mut head, matrix, results) = example();
        base.routes[0].path = "/retired".into();
        base.routes.push(Route {
            method: "GET".into(),
            path: "/status".into(),
            fingerprint: base.routes[0].fingerprint.clone(),
        });
        head.routes.remove(0);
        let report = check(&base, &head, &matrix, &results).unwrap();
        assert_eq!(
            report["routes"],
            json!([{
                "method": "GET", "path": "/status", "change": "modified", "gaps": []
            }])
        );
    }

    #[test]
    fn distinguishes_failed_skipped_and_missing_test_results() {
        let (base, head, matrix, mut results) = example();
        for (status, expected) in [
            (TestStatus::Failed, "failed_test"),
            (TestStatus::Skipped, "skipped_test"),
        ] {
            results.tests[0].status = status;
            let report = check(&base, &head, &matrix, &results).unwrap();
            assert_eq!(report["routes"][0]["gaps"][0]["kind"], expected);
        }
        results.tests.clear();
        let report = check(&base, &head, &matrix, &results).unwrap();
        assert_eq!(
            report["routes"][0]["gaps"][0]["kind"],
            "missing_test_result"
        );
    }

    #[test]
    fn reports_drafts_and_missing_links_on_changed_routes() {
        let (base, mut head, _, results) = example();
        let matrix =
            serde_json::from_str(include_str!("../../examples/authorization-matrix.json")).unwrap();
        head.routes[0].fingerprint = head.routes[1].fingerprint.clone();
        head.routes[1].path = "/orders".into();
        let report = check(&base, &head, &matrix, &results).unwrap();
        assert_eq!(report["routes"][0]["gaps"][0]["kind"], "missing_test_link");
        assert_eq!(report["routes"][1]["gaps"][1]["kind"], "draft_rule");
    }

    #[test]
    fn rejects_stale_test_results_and_duplicate_routes() {
        let (base, mut head, matrix, mut results) = example();
        results.revision = base.revision.clone();
        assert!(check(&base, &head, &matrix, &results)
            .unwrap_err()
            .contains("revision must match"));
        head.routes[1].path = head.routes[0].path.clone();
        assert!(check(&base, &head, &matrix, &results)
            .unwrap_err()
            .contains("duplicate method and path"));
    }
}
