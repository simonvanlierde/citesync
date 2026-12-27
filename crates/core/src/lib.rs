mod archive;
mod citation_export;
mod cite;
mod core_metadata;
mod crosswalk;
mod format;
mod generation;
mod generation_templates;
mod ids;
mod lint;
mod metadata;
mod normalization;
mod project;
mod render;
mod rule;
mod syntax;
mod versions;

pub use cite::{
    CITE_FORMATS, CiteRequest, CiteStep, arxiv_record_id, cite, cite_arxiv, openalex_evidence,
    openalex_target, openalex_work,
};
pub use generation::{NameCorrection, details, draft, export, generate};
pub use ids::{arxiv_id, arxiv_parts, citation_identifier, doi, openalex_id};
pub use lint::{ReportFormat, rules, validate, validate_within};
pub use project::{
    CONFIG_PATH, Edit, EditKind, Finding, Input, Options, Plan, Snapshot, discover_paths,
    managed_paths, plan, project_path, toml_error,
};

pub use rule::Rule;

pub const MAX_BYTES: usize = 1_000_000;
