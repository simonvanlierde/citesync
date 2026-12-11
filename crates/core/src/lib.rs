mod archive;
mod citation_export;
mod core_metadata;
mod crosswalk;
mod format;
mod generation;
mod generation_templates;
mod hosted_cite;
mod hosted_lint;
mod ids;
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

pub use hosted_cite::{
    CITE_FORMATS, CiteRequest, CiteStep, arxiv_record_id, hosted_cite, hosted_cite_arxiv,
    openalex_evidence, openalex_target, openalex_work,
};
pub use hosted_lint::{
    ReportFormat, hosted_explain, hosted_lint_report, hosted_rules, hosted_validate,
};
pub use ids::{arxiv_id, arxiv_parts, citation_identifier, doi, openalex_id};
pub use project::{
    CONFIG_PATH, Edit, EditKind, Finding, Input, Options, Plan, Snapshot, discover_paths,
    managed_paths, plan, plan_with_workspaces, project_path, toml_error,
};

pub use rule::Rule;

pub const MAX_BYTES: usize = 1_000_000;
