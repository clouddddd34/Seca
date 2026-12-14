use crate::Result;
use std::path::{Component, Path};
use std::process::{Command, Output};

pub(super) struct Snapshot {
    pub(super) revision: String,
}

fn git(args: &[&str]) -> Result<Output> {
    Command::new("git")
        .args(args)
        .env("GIT_NO_LAZY_FETCH", "1")
        .output()
        .map_err(|_| "Could not start Git".into())
}

pub(super) fn repo_path(path: &str) -> Result<()> {
    if path.is_empty()
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        || !Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("Use a repository-relative path with forward slashes".into());
    }
    Ok(())
}

impl Snapshot {
    pub(super) fn open(revision: &str) -> Result<Self> {
        let commit = format!("{revision}^{{commit}}");
        let output = git(&["rev-parse", "--verify", "--end-of-options", &commit])?;
        let revision = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !output.status.success()
            || !matches!(revision.len(), 40 | 64)
            || !revision
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err("Cannot resolve the requested local Git commit".into());
        }
        Ok(Self { revision })
    }

    pub(super) fn read(&self, path: &str) -> Result<Option<String>> {
        repo_path(path)?;
        let object = format!("{}:{path}", self.revision);
        let size = git(&["cat-file", "-s", &object])?;
        if !size.status.success() {
            return Ok(None);
        }
        let size: usize = String::from_utf8_lossy(&size.stdout)
            .trim()
            .parse()
            .map_err(|_| format!("Could not determine source size for {path}"))?;
        if size > 2 * 1024 * 1024 {
            return Err(format!("Git source exceeds 2 MiB: {path}"));
        }
        let output = git(&["cat-file", "blob", &object])?;
        if !output.status.success() {
            return Err(format!("Could not read Git source: {path}"));
        }
        String::from_utf8(output.stdout)
            .map(Some)
            .map_err(|_| format!("Git source is not UTF-8: {path}"))
    }

    pub(super) fn require(&self, path: &str) -> Result<String> {
        self.read(path)?
            .ok_or_else(|| format!("Source file is missing at this revision: {path}"))
    }
}
