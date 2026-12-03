mod archive;
mod citation_export;
mod core_metadata;
mod crosswalk;
mod generation;
mod generation_templates;
mod hosted_cite;
mod hosted_lint;
mod metadata;
mod normalization;
mod project;
mod render;
mod syntax;
mod versions;

pub use generation::{details, draft, export, export_with_workspace, generate};

pub use hosted_cite::hosted_cite;
pub use hosted_lint::{hosted_explain, hosted_lint_report, hosted_rules, hosted_validate};
pub use project::{
    CONFIG_PATH, Edit, EditKind, Finding, Input, Options, Plan, Snapshot, discover_paths,
    managed_paths, plan, plan_with_workspaces, project_path,
};

pub const MAX_BYTES: usize = 1_000_000;
