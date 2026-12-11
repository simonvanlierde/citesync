mod archive;
mod citation_export;
mod core_metadata;
mod crosswalk;
mod format;
mod generation;
mod generation_templates;
mod hosted_cite;
mod hosted_lint;
mod metadata;
mod normalization;
mod project;
mod render;
mod rule;
mod syntax;
mod versions;

pub use generation::{
    NameCorrection, details, details_with_names, draft, export, export_with_workspace, generate,
    generate_with_names,
};

pub use citation_export::{arxiv_id, arxiv_parts, doi};
pub use hosted_cite::{
    arxiv_record_id, citation_identifier, hosted_cite, hosted_cite_arxiv, hosted_cite_enriched,
    openalex_evidence, openalex_id, openalex_target, openalex_work,
};
pub use hosted_lint::{
    ReportFormat, hosted_explain, hosted_lint_report, hosted_rules, hosted_validate,
};
pub use project::{
    CONFIG_PATH, Edit, EditKind, Finding, Input, Options, Plan, Snapshot, discover_paths,
    managed_paths, plan, plan_with_workspaces, project_path, toml_error,
};

pub use rule::Rule;

pub const MAX_BYTES: usize = 1_000_000;
