use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const ENTRY: &str = r#"from fastapi import FastAPI
from .routers import clinic

app = FastAPI()
app.include_router(clinic.router, prefix="/api")
"#;

const ROUTER: &str = r#"from fastapi import APIRouter

router = APIRouter(prefix="/clinic")

@router.get("/health")
def health():
    return {"ok": True}
"#;

struct Repo(PathBuf);

impl Repo {
    fn new() -> Self {
        static NEXT_REPO: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "seca-fastapi-{}-{}",
            std::process::id(),
            NEXT_REPO.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        let repo = Self(path);
        repo.git(&["init", "--quiet"]);
        repo
    }

    fn git(&self, args: &[&str]) {
        let output = Command::new("git")
            .current_dir(&self.0)
            .args([
                "-c",
                "user.name=Seca Test",
                "-c",
                "user.email=seca@example.test",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=.git/no-hooks",
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn commit(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "-m", "Sample application change"]);
    }

    fn run_seca(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        let output = Command::new(env!("CARGO_BIN_EXE_seca"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        if !output.status.success() {
            return Err(String::from_utf8(output.stderr).unwrap());
        }
        Ok(output.stdout)
    }

    fn seca(&self, args: &[&str]) -> Result<Value, String> {
        self.run_seca(args)
            .map(|stdout| serde_json::from_slice(&stdout).unwrap())
    }

    fn read_json(&self, path: &str) -> Value {
        serde_json::from_slice(&fs::read(self.0.join(path)).unwrap()).unwrap()
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let root = std::env::temp_dir().canonicalize().ok();
        if self
            .0
            .canonicalize()
            .ok()
            .as_deref()
            .and_then(|path| path.parent())
            == root.as_deref()
            && root.is_some()
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[test]
fn exports_both_revisions_and_reports_a_missing_rule_on_the_added_route() {
    let repo = Repo::new();
    repo.write("service/main.py", ENTRY);
    repo.write("service/routers/clinic.py", ROUTER);
    repo.commit();
    repo.write(
        "service/routers/clinic.py",
        &format!(
            "{ROUTER}\n@router.get('/status')\nasync def status():\n    return {{'ready': True}}\n"
        ),
    );
    repo.commit();

    let base_args = [
        "fastapi-manifest",
        "HEAD^",
        "service/main.py",
        "--output",
        "base.json",
    ];
    repo.run_seca(&base_args).unwrap();
    let base = repo.read_json("base.json");
    assert!(repo
        .run_seca(&base_args)
        .unwrap_err()
        .contains("new writable file"));
    assert_eq!(repo.read_json("base.json"), base);
    // Export from committed blobs even when the working tree has invalid Python.
    repo.write("service/main.py", "not valid Python!");
    repo.run_seca(&[
        "fastapi-manifest",
        "HEAD",
        "service/main.py",
        "--output",
        "head.json",
    ])
    .unwrap();
    let head = repo.read_json("head.json");
    assert_eq!(base["routes"].as_array().unwrap().len(), 1);
    assert_eq!(head["routes"].as_array().unwrap().len(), 2);
    assert_eq!(base["routes"][0], head["routes"][0]);
    assert_eq!(head["routes"][1]["path"], "/api/clinic/status");

    let health_rule = json!({
        "id": "health-public", "method": "GET", "path": "/api/clinic/health",
        "role": "anonymous", "relationship": "public", "action": "read",
        "decision": "allow", "review": "approved", "rule_source": "Sample public health route"
    });
    repo.write(
        "matrix.json",
        &json!({"schema_version": 1, "rules": [health_rule.clone()]}).to_string(),
    );
    repo.write(
        "test-results.json",
        &json!({
            "schema_version": 1, "revision": head["revision"],
            "tests": [{"test_ref": "sample::status_is_public", "status": "passed"}]
        })
        .to_string(),
    );

    let args = [
        "coverage-check",
        "base.json",
        "head.json",
        "matrix.json",
        "test-results.json",
    ];
    let report = repo.seca(&args).unwrap();
    assert_eq!(report["routes_with_gaps"], 1);
    assert_eq!(
        report["routes"][0]["gaps"],
        json!([{"kind": "missing_approved_rule"}])
    );

    let status_rule = json!({
        "id": "status-public", "method": "GET", "path": "/api/clinic/status",
        "role": "anonymous", "relationship": "public", "action": "read",
        "decision": "allow", "review": "approved", "rule_source": "Sample public status route",
        "test_ref": "sample::status_is_public"
    });
    repo.write(
        "matrix.json",
        &json!({"schema_version": 1, "rules": [health_rule, status_rule]}).to_string(),
    );
    let report = repo.seca(&args).unwrap();
    assert_eq!(report["routes_checked"], 1);
    assert_eq!(report["routes_with_gaps"], 0);
}

#[test]
fn fingerprints_watched_policy_changes_and_rejects_dynamic_registrations() {
    let repo = Repo::new();
    repo.write("service/main.py", ENTRY);
    repo.write("service/routers/clinic.py", ROUTER);
    repo.write("service/policy.py", "REQUIRE_LOGIN = True\n");
    repo.commit();
    repo.write("service/policy.py", "REQUIRE_LOGIN = False\n");
    repo.commit();
    let base = repo
        .seca(&[
            "fastapi-manifest",
            "HEAD^",
            "service/main.py",
            "--watch",
            "service/policy.py",
        ])
        .unwrap();
    let head = repo
        .seca(&[
            "fastapi-manifest",
            "HEAD",
            "service/main.py",
            "--watch",
            "service/policy.py",
        ])
        .unwrap();
    assert_ne!(
        base["routes"][0]["fingerprint"],
        head["routes"][0]["fingerprint"]
    );

    repo.write(
        "service/main.py",
        &format!("{ENTRY}\nif enabled:\n    app.include_router(clinic.router)\n"),
    );
    repo.commit();
    let error = repo
        .seca(&["fastapi-manifest", "HEAD", "service/main.py"])
        .unwrap_err();
    assert!(error.contains("unsupported app.include_router registration"));
}
