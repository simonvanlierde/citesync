mod crosswalk;
mod hosted_lint;
mod metadata;
mod project;

pub use hosted_lint::{hosted_explain, hosted_lint_report, hosted_rules, hosted_validate};
pub use project::{
    CONFIG_PATH, Edit, EditKind, Finding, Input, Options, Plan, Snapshot, discover_paths,
    managed_paths, plan, plan_with_workspaces, project_path,
};

pub const MAX_BYTES: usize = 1_000_000;

pub fn lint(path: &str, bytes: &[u8]) -> Vec<Finding> {
    metadata::read(path, bytes, None, None)
        .err()
        .map(|message| Finding::new(path, "unreadable", None, message))
        .into_iter()
        .collect()
}
