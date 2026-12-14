use crate::Result;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Matrix {
    schema_version: u32,
    rules: Vec<Rule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: String,
    method: String,
    path: String,
    role: String,
    relationship: String,
    action: String,
    decision: Decision,
    review: Review,
    rule_source: Option<String>,
    test_ref: Option<String>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Allow,
    Deny,
    Undecided,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Review {
    Draft,
    Approved,
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}

impl Rule {
    fn validate(&self) -> Result<()> {
        for (field, value) in [
            ("id", &self.id),
            ("role", &self.role),
            ("relationship", &self.relationship),
            ("action", &self.action),
        ] {
            if !valid_identifier(value) {
                return Err(format!("{field} needs a lowercase identifier"));
            }
        }
        if Method::from_bytes(self.method.as_bytes()).is_err()
            || self.method.bytes().any(|byte| byte.is_ascii_lowercase())
        {
            return Err("method must be an uppercase HTTP method".into());
        }
        if !self.path.starts_with('/')
            || self.path.starts_with("//")
            || self.path.contains(['?', '#', '\\'])
            || self
                .path
                .chars()
                .any(|ch| ch.is_whitespace() || ch.is_control())
        {
            return Err("path must be a route template without a host, query, or fragment".into());
        }
        for (field, value) in [
            ("rule_source", &self.rule_source),
            ("test_ref", &self.test_ref),
        ] {
            if value.as_ref().is_some_and(|value| {
                value.is_empty() || value.trim() != value || value.chars().any(char::is_control)
            }) {
                return Err(format!(
                    "{field} must be a nonempty single-line reference or omitted"
                ));
            }
        }
        if self.review == Review::Approved
            && (self.decision == Decision::Undecided || self.rule_source.is_none())
        {
            return Err(
                "approved rules require an allow or deny decision and a rule source".into(),
            );
        }
        Ok(())
    }
}

pub fn check(matrix: &Matrix) -> Result<Value> {
    if matrix.schema_version != 1 {
        return Err("Unsupported authorization matrix version".into());
    }
    if matrix.rules.is_empty() {
        return Err("An authorization matrix needs at least one rule".into());
    }

    let mut ids = HashSet::new();
    let mut rule_keys = HashSet::new();
    let mut unresolved = Vec::new();
    let mut missing_tests = Vec::new();
    for (index, rule) in matrix.rules.iter().enumerate() {
        let row = index + 1;
        rule.validate()
            .map_err(|error| format!("Rule {row}: {error}"))?;
        if !ids.insert(rule.id.as_str()) {
            return Err(format!("Rule {row}: duplicate rule ID"));
        }
        if !rule_keys.insert((
            rule.method.as_str(),
            rule.path.as_str(),
            rule.role.as_str(),
            rule.relationship.as_str(),
            rule.action.as_str(),
        )) {
            return Err(format!(
                "Rule {row}: duplicate route, role, relationship, and action"
            ));
        }
        if rule.review == Review::Draft {
            unresolved.push(&rule.id);
        }
        if rule.test_ref.is_none() {
            missing_tests.push(&rule.id);
        }
    }

    Ok(json!({
        "schema_version": 1,
        "rule_count": matrix.rules.len(),
        "approved_rule_count": matrix.rules.len() - unresolved.len(),
        "unresolved_rule_ids": unresolved,
        "missing_test_link_ids": missing_tests,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Value {
        serde_json::from_str(include_str!("../../examples/authorization-matrix.json")).unwrap()
    }

    fn check_json(input: Value) -> Result<Value> {
        let matrix = serde_json::from_value(input).map_err(|error| error.to_string())?;
        check(&matrix)
    }

    #[test]
    fn rejects_invalid_version_and_approval() {
        let mut input = example();
        input["schema_version"] = json!(2);
        assert!(check_json(input).unwrap_err().contains("Unsupported"));

        let mut input = example();
        input["rules"][0]["decision"] = json!("undecided");
        assert!(check_json(input).unwrap_err().contains("approved rules"));

        let mut input = example();
        input["rules"][0]["rule_source"] = Value::Null;
        assert!(check_json(input).unwrap_err().contains("approved rules"));
    }

    #[test]
    fn rejects_duplicate_rule_ids_and_conflicting_decisions() {
        let mut input = example();
        input["rules"][1]["id"] = input["rules"][0]["id"].clone();
        assert!(check_json(input).unwrap_err().contains("duplicate rule ID"));

        let mut input = example();
        let mut conflicting = input["rules"][0].clone();
        conflicting["id"] = json!("conflicting-order-rule");
        conflicting["decision"] = json!("allow");
        input["rules"].as_array_mut().unwrap().push(conflicting);
        assert!(check_json(input).unwrap_err().contains("duplicate route"));
    }

    #[test]
    fn keeps_proposed_decisions_unresolved() {
        let mut input = example();
        input["rules"][2]["decision"] = json!("deny");
        let report = check_json(input).unwrap();
        assert_eq!(report["unresolved_rule_ids"], json!(["orders-admin"]));
    }

    #[test]
    fn checks_route_templates_and_rejects_unknown_fields() {
        let mut input = example();
        input["rules"][0]["path"] = json!("/orders/{order_id}");
        assert!(check_json(input.clone()).is_ok());

        input["rules"][0]["path"] = json!("https://example.test/orders");
        assert!(check_json(input).unwrap_err().contains("route template"));

        let mut input = example();
        input["rules"][0]["test_reference"] = json!("wrong field name");
        assert!(check_json(input).unwrap_err().contains("unknown field"));
    }
}
