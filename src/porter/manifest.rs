//! `PORTING_MANIFEST.json` builder and bounded reader.

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::config::MappingStats;
use crate::frameworks::FrameworkInfo;
use crate::json;
use crate::safety::{self, SafetyError};
use crate::scanner::ProjectScan;

use super::PortReport;

const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

pub(super) fn build_porting_manifest(
    scan: &ProjectScan,
    fw: &FrameworkInfo,
    report: &PortReport,
    losses: &crate::tailwind::LoweringLossCollector,
    mapping_stats: Option<&MappingStats>,
    mappings_fingerprint: Option<&str>,
    slint_callbacks_fingerprint: Option<&str>,
) -> String {
    let target_ver_json = match fw.target_crate_version() {
        Some(v) => json::escape(v),
        None => "null".to_string(),
    };
    let tailwind_ver_json = match scan.tailwind_version.as_deref() {
        Some(v) => json::escape(v),
        None => "null".to_string(),
    };
    let mut extras = String::new();
    if let Some(stats) = mapping_stats {
        if !stats.applied.is_empty() {
            extras.push_str(&format!(
                ",\n  \"custom_mappings_applied\": {{\"components\": {}, \"attributes\": {}, \"gui_tags\": {}, \"total\": {}}}",
                stats.applied.components,
                stats.applied.attributes,
                stats.applied.gui_tags,
                stats.applied.total(),
            ));
        }
        let top_unmapped = stats.top_unmapped();
        if !top_unmapped.is_empty() {
            let items: Vec<String> = top_unmapped
                .iter()
                .map(|u| format!("{{\"tag\": {}, \"count\": {}}}", json::escape(&u.tag), u.count))
                .collect();
            extras.push_str(&format!(",\n  \"unmapped_components\": [{}]", items.join(", ")));
        }
    }
    if let Some(fp) = mappings_fingerprint {
        extras.push_str(&format!(",\n  \"mappings_fingerprint\": {}", json::escape(fp)));
    }
    if let Some(fp) = slint_callbacks_fingerprint {
        extras.push_str(&format!(
            ",\n  \"slint_callbacks_fingerprint\": {}",
            json::escape(fp)
        ));
    }
    format!(
        concat!(
            "{{\n",
            "  \"schema_version\": 1,\n",
            "  \"tool\": \"rustport\",\n",
            "  \"source_root\": {},\n",
            "  \"framework\": {},\n",
            "  \"target_crate_version\": {},\n",
            "  \"tailwind_version\": {},\n",
            "  \"detected_stacks\": {},\n",
            "  \"html_files\": {},\n",
            "  \"jsx_files\": {},\n",
            "  \"sfc_files\": {},\n",
            "  \"css_files\": {},\n",
            "  \"asset_files\": {},\n",
            "  \"code_files_pending_port\": {},\n",
            "  \"excluded_files\": {},\n",
            "  \"lowering_loss_totals\": {},\n",
            "  \"lowering_losses\": {},\n",
            "  \"warnings\": {}{}\n",
            "}}\n"
        ),
        json::escape(&crate::paths::normalize_display(
            &scan.root.display().to_string(),
        )),
        fw.to_json(),
        target_ver_json,
        tailwind_ver_json,
        json::string_array(&scan.detected_stacks),
        json::string_array(&scan.html_files),
        json::string_array(&scan.jsx_files),
        json::string_array(&scan.sfc_files),
        json::string_array(&scan.css_files),
        json::string_array(&scan.asset_files),
        json::string_array(&scan.code_files),
        json::string_array(&scan.excluded_files),
        losses.to_manifest_totals_json(),
        losses.to_manifest_samples_json(),
        json::string_array(&report.warnings),
        extras,
    )
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Safely read the persisted additive `target_crate_version` from `<output>/PORTING_MANIFEST.json`
/// during `--resume` to detect target crate pin drift without failing on older `v0.3.0` manifests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ManifestResumeMeta {
    pub target_crate_version: Option<String>,
    pub mappings_fingerprint: Option<String>,
    pub slint_callbacks_fingerprint: Option<String>,
}

/// Safely read persisted additive resume metadata (`target_crate_version`,
/// `mappings_fingerprint`, `slint_callbacks_fingerprint`) from `<output>/PORTING_MANIFEST.json`
/// without failing on older `v0.3.0`-`v0.3.3` manifests.
pub(super) fn load_manifest_resume_meta(out_root: &Path) -> Result<ManifestResumeMeta, SafetyError> {
    let manifest_path = out_root.join("PORTING_MANIFEST.json");
    let meta = match fs::symlink_metadata(&manifest_path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(ManifestResumeMeta::default()),
        Err(e) => {
            return Err(SafetyError::runtime(format!(
                "cannot inspect PORTING_MANIFEST.json ({}): {e}",
                manifest_path.display()
            )));
        }
    };
    if is_reparse_or_symlink(&meta) || !meta.is_file() {
        return Err(SafetyError::new(
            "safety block: PORTING_MANIFEST.json must be a regular file, not a symlink",
        ));
    }
    if meta.len() > MAX_MANIFEST_BYTES {
        return Err(SafetyError::new(
            "safety block: PORTING_MANIFEST.json exceeds the 16 MiB limit",
        ));
    }
    let mut file = safety::open_file_nofollow(&manifest_path)?;
    let fmeta = file
        .metadata()
        .map_err(|e| SafetyError::runtime(format!("cannot stat opened PORTING_MANIFEST.json: {e}")))?;
    if is_reparse_or_symlink(&fmeta) || !fmeta.is_file() || fmeta.len() > MAX_MANIFEST_BYTES {
        return Err(SafetyError::new(
            "safety block: PORTING_MANIFEST.json is not a regular file within the 16 MiB limit",
        ));
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| SafetyError::runtime(format!("cannot read PORTING_MANIFEST.json: {e}")))?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(SafetyError::new(
            "safety block: PORTING_MANIFEST.json exceeds the 16 MiB limit",
        ));
    }
    let text = String::from_utf8(bytes).map_err(|_| {
        SafetyError::new("safety block: PORTING_MANIFEST.json is not valid UTF-8")
    })?;
    parse_manifest_resume_meta(&text)
}

pub(super) fn parse_manifest_resume_meta(text: &str) -> Result<ManifestResumeMeta, SafetyError> {
    let val = json::parse(text).map_err(|e| {
        SafetyError::new(format!(
            "safety block: invalid PORTING_MANIFEST.json ({e})"
        ))
    })?;
    let json::Value::Object(obj) = &val else {
        return Err(SafetyError::new(
            "safety block: PORTING_MANIFEST.json top level must be a JSON object",
        ));
    };
    let get_str = |key: &str| -> Option<String> {
        match obj.iter().find(|(k, _)| k == key).map(|(_, v)| v) {
            Some(json::Value::String(s)) => Some(s.clone()),
            _ => None,
        }
    };
    Ok(ManifestResumeMeta {
        target_crate_version: get_str("target_crate_version"),
        mappings_fingerprint: get_str("mappings_fingerprint"),
        slint_callbacks_fingerprint: get_str("slint_callbacks_fingerprint"),
    })
}

#[cfg(test)]
pub(super) fn parse_manifest_target_version(text: &str) -> Result<Option<String>, SafetyError> {
    Ok(parse_manifest_resume_meta(text)?.target_crate_version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frameworks;

    #[test]
    fn manifest_persists_pinned_target_crate_version_and_tolerates_unknown_fields() {
        let egui = frameworks::find("egui").unwrap();
        let iced = frameworks::find("iced").unwrap();
        let dioxus = frameworks::find("dioxus").unwrap();
        assert_eq!(egui.target_crate_version(), Some("0.31"));
        assert_eq!(iced.target_crate_version(), Some("0.13"));
        assert_eq!(dioxus.target_crate_version(), None);

        // Additive schema_version: 1 unknown-field tolerance in manifest parser.
        let future_manifest = r#"{
            "schema_version": 1,
            "tool": "rustport",
            "framework": {"id": "iced"},
            "target_crate_version": "0.13",
            "tailwind_version": "v4",
            "future_unknown_field": {"nested": [1, 2, 3]}
        }"#;
        assert_eq!(
            parse_manifest_target_version(future_manifest).unwrap(),
            Some("0.13".to_string())
        );

        // Older v0.3.0 manifest without target_crate_version loads cleanly as None.
        let v030_manifest = r#"{"schema_version": 1, "tool": "rustport", "framework": {"id": "iced"}}"#;
        assert_eq!(parse_manifest_target_version(v030_manifest).unwrap(), None);
    }
}
