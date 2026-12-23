//! `PORTING_MANIFEST.json` builder.

use crate::frameworks::FrameworkInfo;
use crate::json;
use crate::scanner::ProjectScan;

use super::PortReport;

pub(super) fn build_porting_manifest(
    scan: &ProjectScan,
    fw: &FrameworkInfo,
    report: &PortReport,
) -> String {
    format!(
        concat!(
            "{{\n",
            "  \"schema_version\": 1,\n",
            "  \"tool\": \"rustport\",\n",
            "  \"source_root\": {},\n",
            "  \"framework\": {},\n",
            "  \"detected_stacks\": {},\n",
            "  \"html_files\": {},\n",
            "  \"jsx_files\": {},\n",
            "  \"sfc_files\": {},\n",
            "  \"css_files\": {},\n",
            "  \"asset_files\": {},\n",
            "  \"code_files_pending_port\": {},\n",
            "  \"excluded_files\": {},\n",
            "  \"warnings\": {}\n",
            "}}\n"
        ),
        json::escape(&crate::paths::normalize_display(
            &scan.root.display().to_string(),
        )),
        fw.to_json(),
        json::string_array(&scan.detected_stacks),
        json::string_array(&scan.html_files),
        json::string_array(&scan.jsx_files),
        json::string_array(&scan.sfc_files),
        json::string_array(&scan.css_files),
        json::string_array(&scan.asset_files),
        json::string_array(&scan.code_files),
        json::string_array(&scan.excluded_files),
        json::string_array(&report.warnings),
    )
}
