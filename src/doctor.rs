//! `rustport doctor` self-check: version, framework catalog, and live
//! guardrail checks executed against a temporary directory that is
//! created for the checks and removed afterwards.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::frameworks;
use crate::json;
use crate::porter::{self, PortOptions};
use crate::safety::{self, SafetyLimits};

#[derive(Debug, Clone)]
pub struct DoctorCheck {
    pub name: &'static str,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub version: &'static str,
    pub frameworks: usize,
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn all_passed(&self) -> bool {
        self.checks.iter().all(|c| c.passed)
    }

    pub fn to_json(&self) -> String {
        let checks: Vec<String> = self
            .checks
            .iter()
            .map(|c| {
                format!(
                    "{{\"name\": {}, \"passed\": {}, \"detail\": {}}}",
                    json::escape(c.name),
                    c.passed,
                    json::escape(&c.detail)
                )
            })
            .collect();
        format!(
            "{{\n  \"schema_version\": 1,\n  \"version\": {},\n  \"frameworks\": {},\n  \"ok\": {},\n  \"checks\": [{}]\n}}",
            json::escape(self.version),
            self.frameworks,
            self.all_passed(),
            checks.join(", ")
        )
    }

    pub fn format_human(&self) -> String {
        let mut out = format!(
            "rustport v{} doctor\nFrameworks: {}\n",
            self.version, self.frameworks
        );
        for check in &self.checks {
            let mark = if check.passed { "ok" } else { "FAIL" };
            out.push_str(&format!("[{mark}] {}: {}\n", check.name, check.detail));
        }
        out.push_str(if self.all_passed() {
            "All checks passed.\n"
        } else {
            "Some checks FAILED.\n"
        });
        out
    }
}

fn check(name: &'static str, passed: bool, detail: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        name,
        passed,
        detail: detail.into(),
    }
}

/// Pick a writable base directory whose canonical path is not inside a
/// blocked system prefix (macOS temp dirs live under /var, which the
/// output guardrail intentionally rejects).
fn doctor_base() -> Option<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut candidates = vec![std::env::temp_dir()];
    #[cfg(unix)]
    candidates.push(PathBuf::from("/tmp"));
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd);
    }
    for base in candidates {
        // Exclusive create only: a pre-planted symlink or directory at
        // a predictable temp path must never be adopted (the checks
        // write into it and the tree is removed afterwards).
        for attempt in 0..16u32 {
            let leaf = format!(
                "rustport-doctor-{}-{}-{attempt}",
                std::process::id(),
                nanos
            );
            let dir = base.join(&leaf);
            #[cfg(unix)]
            let create_res = {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new().mode(0o700).create(&dir)
            };
            #[cfg(not(unix))]
            let create_res = fs::create_dir(&dir);
            match create_res {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => break,
            }
            let canon = match fs::canonicalize(&dir) {
                Ok(c) => c,
                Err(_) => {
                    let _ = fs::remove_dir(&dir);
                    break;
                }
            };
            #[cfg(unix)]
            {
                let blocked = [
                    "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/run",
                    "/sbin", "/sys", "/usr", "/var", "/private/etc", "/private/var",
                    "/System", "/Library", "/root",
                ];
                if blocked.iter().any(|p| canon.starts_with(p)) {
                    let _ = fs::remove_dir(&dir);
                    break;
                }
            }
            return Some(canon);
        }
    }
    None
}

pub fn run_doctor() -> DoctorReport {
    let mut checks = Vec::new();
    checks.push(check(
        "framework_catalog",
        !frameworks::FRAMEWORKS.is_empty()
            && frameworks::FRAMEWORKS
                .iter()
                .all(|f| frameworks::find(f.id).is_some()),
        format!("{} frameworks registered", frameworks::FRAMEWORKS.len()),
    ));

    let base = doctor_base();
    match &base {
        Some(base) => run_guardrail_checks(base, &mut checks),
        None => checks.push(check(
            "temp_dir",
            false,
            "could not create a temporary directory outside blocked system prefixes",
        )),
    }
    if let Some(base) = &base {
        let _ = fs::remove_dir_all(base);
    }

    DoctorReport {
        version: env!("CARGO_PKG_VERSION"),
        frameworks: frameworks::FRAMEWORKS.len(),
        checks,
    }
}

fn run_guardrail_checks(base: &Path, checks: &mut Vec<DoctorCheck>) {
    let source = base.join("source");
    let _ = fs::create_dir_all(&source);
    let _ = fs::write(
        source.join("index.html"),
        "<html><body><h1>doctor</h1></body></html>",
    );
    let source_canon = fs::canonicalize(&source).unwrap_or_else(|_| source.clone());

    // Blocked system directory must be rejected.
    #[cfg(unix)]
    let blocked_out = PathBuf::from("/etc/rustport-doctor-out");
    #[cfg(windows)]
    let blocked_out = PathBuf::from(r"C:\Windows\rustport-doctor-out");
    #[cfg(not(any(unix, windows)))]
    let blocked_out = PathBuf::from("/rustport-doctor-out");
    checks.push(check(
        "blocked_system_dir",
        safety::validate_output_dir(&blocked_out, &source_canon).is_err(),
        format!("output {} rejected", blocked_out.display()),
    ));

    // Output equal to / inside / parent of source must be rejected.
    let overlap_ok = safety::validate_output_dir(&source_canon, &source_canon).is_err()
        && safety::validate_output_dir(&source_canon.join("out"), &source_canon).is_err()
        && safety::validate_output_dir(base, &source_canon).is_err();
    checks.push(check(
        "source_overlap",
        overlap_ok,
        "output equal to, inside, or parent of source rejected",
    ));

    // Symlinked parent into the source must be rejected (unix).
    #[cfg(unix)]
    {
        let link = base.join("link-to-source");
        let linked = std::os::unix::fs::symlink(&source, &link).is_ok();
        let rejected = linked
            && safety::validate_output_dir(&link.join("evil-out"), &source_canon).is_err()
            && !source.join("evil-out").exists();
        checks.push(check(
            "symlinked_parent",
            rejected,
            "output through symlinked parent into source rejected",
        ));
    }
    #[cfg(not(unix))]
    checks.push(check(
        "symlinked_parent",
        true,
        "skipped on this platform",
    ));

    // Dry-run port must plan files without writing anything.
    let out = base.join("ported");
    let fw = frameworks::find("dioxus").expect("dioxus framework registered");
    let opts = PortOptions {
        source: source.clone(),
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits {
            dry_run: true,
            ..SafetyLimits::default()
        },
    };
    let dry = porter::run_port(&opts, fw);
    let dry_ok = match &dry {
        Ok(report) => !report.written_files.is_empty() && !out.exists(),
        Err(_) => false,
    };
    checks.push(check(
        "dry_run_no_writes",
        dry_ok,
        "dry-run port planned files and wrote nothing",
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_checks_all_pass() {
        let report = run_doctor();
        assert_eq!(report.frameworks, frameworks::FRAMEWORKS.len());
        assert!(
            report.all_passed(),
            "doctor failures: {:?}",
            report.checks.iter().filter(|c| !c.passed).collect::<Vec<_>>()
        );
        let json = report.to_json();
        assert!(json.contains("\"ok\": true"));
        assert!(json.contains("\"schema_version\": 1"));
    }
}
