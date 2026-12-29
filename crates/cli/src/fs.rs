use citesync_core::{Edit, Input, MAX_BYTES, Snapshot, project_path};
use same_file::Handle;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
mod install;

pub(super) use install::publish_capture;
use install::{Directory, Staged};

#[derive(Debug)]
struct Observed {
    input: Input,
    file: Option<Handle>,
    parent: Option<Handle>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn regular(metadata: &Metadata, directory: bool, path: &Path) -> io::Result<()> {
    if metadata.file_type().is_symlink()
        || if directory {
            !metadata.is_dir()
        } else {
            !metadata.is_file()
        }
    {
        let message = format!(
            "refuse symlink or unexpected file type at {}",
            path.display()
        );
        return Err(if metadata.is_dir() {
            io::Error::new(io::ErrorKind::IsADirectory, message)
        } else {
            invalid(message)
        });
    }
    Ok(())
}

pub fn root(path: &Path) -> io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    for directory in path.ancestors() {
        regular(&fs::symlink_metadata(directory)?, true, directory)?;
    }
    fs::canonicalize(path)
}

fn observe(root: &Path, relative: &str) -> io::Result<Observed> {
    project_path(relative).map_err(invalid)?;
    let mut directory = Directory::open(root)?;
    let missing = || Observed {
        input: Input::Missing,
        file: None,
        parent: None,
    };
    let name = if let Some((parents, name)) = relative.rsplit_once('/') {
        for step in parents.split('/') {
            directory = match directory.subdirectory(OsStr::new(step)) {
                Ok(child) => child,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(missing()),
                Err(error) => return Err(error),
            };
        }
        name
    } else {
        relative
    };
    let parent = Some(directory.identity()?);
    let file = match directory.read(OsStr::new(name)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Observed {
                parent,
                ..missing()
            });
        }
        Err(error) => return Err(error),
    };
    let identity = Handle::from_file(file.try_clone()?)?;
    Ok(Observed {
        input: file_input(file),
        file: Some(identity),
        parent,
    })
}

fn file_input(file: File) -> Input {
    let mut data = Vec::new();
    let result = file.take((MAX_BYTES + 1) as u64).read_to_end(&mut data);
    match result {
        Ok(_) if data.len() > MAX_BYTES => {
            Input::Unreadable(format!("file exceeds {MAX_BYTES} bytes"))
        }
        Ok(_) => Input::Present(data),
        Err(error) => Input::Unreadable(error.to_string()),
    }
}

fn observe_input(root: &Path, path: &str) -> Observed {
    observe(root, path).unwrap_or_else(|error| Observed {
        input: if error.kind() == io::ErrorKind::IsADirectory {
            Input::Directory(error.to_string())
        } else {
            Input::Unreadable(error.to_string())
        },
        file: None,
        parent: None,
    })
}

struct External {
    directory: PathBuf,
    observed: Observed,
}

pub struct ReadSet {
    root: PathBuf,
    observations: BTreeMap<String, Observed>,
    workspaces: BTreeMap<PathBuf, External>,
}

impl ReadSet {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            observations: BTreeMap::new(),
            workspaces: BTreeMap::new(),
        }
    }

    pub fn add(&mut self, path: &str) -> Input {
        self.observations
            .entry(path.into())
            .or_insert_with(|| observe_input(&self.root, path))
            .input
            .clone()
    }

    /// Refuse a project whose only CFF file is `citation.cff`: it would go unread without a word.
    /// Where names ignore case, that file opens as `CITATION.cff` and passes.
    pub fn refuse_unread_cff(&self) -> Result<(), String> {
        let read = matches!(
            self.observations["CITATION.cff"].input,
            Input::Present(_) | Input::Unreadable(_)
        );
        if !read
            && !self.observations.contains_key("citation.cff")
            && self.root.join("citation.cff").is_file()
        {
            return Err("citation.cff is not read under that name; rename it to CITATION.cff, or name it as the source".into());
        }
        Ok(())
    }

    pub fn cargo_workspaces(&mut self) -> io::Result<BTreeMap<String, Vec<u8>>> {
        let members: Vec<_> = self
            .observations
            .iter()
            .filter_map(|(path, observed)| {
                if path.rsplit('/').next() != Some("Cargo.toml") {
                    return None;
                }
                let Input::Present(bytes) = &observed.input else {
                    return None;
                };
                let doc: toml::Table = toml::from_str(
                    std::str::from_utf8(bytes)
                        .ok()?
                        .trim_start_matches('\u{feff}'),
                )
                .ok()?;
                if doc.contains_key("workspace") {
                    return None;
                }
                let package = doc.get("package")?.as_table()?;
                let inherited = package.values().any(|field| {
                    field.get("workspace").and_then(toml::Value::as_bool) == Some(true)
                });
                inherited.then(|| {
                    (
                        path.clone(),
                        package
                            .get("workspace")
                            .and_then(toml::Value::as_str)
                            .map(str::to_owned),
                    )
                })
            })
            .collect();

        let mut result = BTreeMap::new();
        for (member, explicit) in members {
            let manifest = self.root.join(&member);
            let dir = manifest
                .parent()
                .ok_or_else(|| invalid("Cargo member has no directory"))?;
            let found = if let Some(explicit) = explicit {
                let target = Path::new(&explicit);
                if target.is_absolute() {
                    return Err(invalid("Cargo package.workspace must be relative"));
                }
                self.observe_workspace(&root(&dir.join(target))?)?
            } else {
                let mut found = None;
                for ancestor in dir.ancestors().skip(1) {
                    if let Some(bytes) = self.observe_workspace(ancestor)? {
                        found = Some(bytes);
                        break;
                    }
                }
                found
            };
            if let Some(bytes) = found {
                result.insert(member, bytes);
            }
        }
        Ok(result)
    }

    fn observe_workspace(&mut self, directory: &Path) -> io::Result<Option<Vec<u8>>> {
        let path = directory.join("Cargo.toml");
        if !self.workspaces.contains_key(&path) {
            let observed = observe(directory, "Cargo.toml")?;
            self.workspaces.insert(
                path.clone(),
                External {
                    directory: directory.to_path_buf(),
                    observed,
                },
            );
        }
        match &self.workspaces[&path].observed.input {
            Input::Present(bytes) => {
                let doc: toml::Table = toml::from_str(
                    std::str::from_utf8(bytes)
                        .map_err(|error| invalid(format!("{}: {error}", path.display())))?
                        .trim_start_matches('\u{feff}'),
                )
                .map_err(|error| {
                    invalid(format!(
                        "{}: {}",
                        path.display(),
                        citesync_core::toml_error(&error)
                    ))
                })?;
                Ok(doc.contains_key("workspace").then(|| bytes.clone()))
            }
            Input::Unreadable(reason) | Input::Directory(reason) => {
                Err(invalid(format!("{}: {reason}", path.display())))
            }
            Input::Missing => Ok(None),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.observations
            .iter()
            .map(|(path, observed)| (path.clone(), observed.input.clone()))
            .collect()
    }

    pub fn verify_targets<'a>(
        &self,
        paths: impl IntoIterator<Item = &'a str>,
        write: bool,
    ) -> io::Result<()> {
        for path in paths {
            let item = self
                .observations
                .get(path)
                .ok_or_else(|| invalid("target was not observed"))?;
            if write && item.parent.is_none() {
                return Err(invalid(format!(
                    "managed output {path:?} has no parent directory"
                )));
            }
            if let Some(identity) = &item.file {
                if self
                    .workspaces
                    .values()
                    .any(|workspace| workspace.observed.file.as_ref() == Some(identity))
                {
                    return Err(invalid(format!(
                        "managed output {path:?} aliases a Cargo workspace manifest"
                    )));
                }
                for (other, observation) in &self.observations {
                    if other != path && observation.file.as_ref() == Some(identity) {
                        return Err(invalid(format!(
                            "managed output {path:?} aliases {other:?}"
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    fn verify(&self, path: &str) -> io::Result<()> {
        let before = self
            .observations
            .get(path)
            .ok_or_else(|| invalid("path was not observed"))?;
        let after = observe_input(&self.root, path);
        if before.file != after.file || before.parent != after.parent || before.input != after.input
        {
            return Err(invalid(format!("{path:?} changed after planning")));
        }
        Ok(())
    }

    pub fn apply(&mut self, edits: &[Edit]) -> ApplyReport {
        self.apply_with(edits, |_, _| Ok(()))
    }

    fn verify_read_set(&self) -> io::Result<()> {
        for path in self.observations.keys() {
            self.verify(path)?;
        }
        for (path, workspace) in &self.workspaces {
            let before = &workspace.observed;
            let after = observe(&workspace.directory, "Cargo.toml")?;
            if before.file != after.file
                || before.parent != after.parent
                || before.input != after.input
            {
                return Err(invalid(format!(
                    "{} changed after planning",
                    path.display()
                )));
            }
        }
        Ok(())
    }

    fn prepare(&self, edits: &[Edit]) -> io::Result<Vec<Staged>> {
        self.verify_targets(edits.iter().map(|edit| edit.path.as_str()), true)?;
        self.verify_read_set()?;
        let mut staged = Vec::new();
        for edit in edits {
            self.verify(&edit.path)?;
            staged.push(Staged::new(
                &self.root.join(&edit.path),
                &self.observations[&edit.path],
                edit,
            )?);
        }
        self.verify_read_set()?;
        Ok(staged)
    }

    fn apply_with(
        &mut self,
        edits: &[Edit],
        mut before: impl FnMut(usize, &Path) -> io::Result<()>,
    ) -> ApplyReport {
        let mut report = ApplyReport {
            applied: Vec::new(),
            pending: edits.iter().map(|edit| edit.path.clone()).collect(),
            error: None,
        };
        if edits.is_empty() {
            return report;
        }
        let result = self.prepare(edits).and_then(|staged| {
            for (index, (mut file, edit)) in staged.into_iter().zip(edits).enumerate() {
                let target = self.root.join(&edit.path);
                self.verify(&edit.path)?;
                before(index, &target)?;
                let observed = self
                    .observations
                    .get_mut(&edit.path)
                    .ok_or_else(|| invalid("target was not observed"))?;
                let result = file.install(edit, observed);
                // Windows can defer removing the backup until its last handle closes.
                observed.file = None;
                result.map_err(|e| invalid(format!("cannot install {:?}: {e}", edit.path)))?;
                report.applied.push(edit.path.clone());
            }
            Ok(())
        });
        report.pending.drain(..report.applied.len());
        report.error = result.err().map(|e| e.to_string());
        report
    }
}

#[derive(serde::Serialize)]
pub struct ApplyReport {
    pub applied: Vec<String>,
    pub pending: Vec<String>,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use citesync_core::EditKind;

    fn edit(path: &str, kind: EditKind) -> Edit {
        Edit {
            path: path.into(),
            kind,
            bytes: b"new".to_vec(),
        }
    }

    #[test]
    fn stale_authority_or_config_refuses_entire_plan() -> io::Result<()> {
        for stale in ["CITATION.cff", "citesync.toml"] {
            let dir = tempfile::tempdir()?;
            for path in ["CITATION.cff", "citesync.toml", "a.json"] {
                fs::write(dir.path().join(path), b"old")?;
            }
            let mut observed = ReadSet::new(dir.path().canonicalize()?);
            for path in ["CITATION.cff", "citesync.toml", "a.json", "b.json"] {
                observed.add(path);
            }
            fs::write(dir.path().join(stale), b"changed")?;
            let report = observed.apply(&[
                edit("a.json", EditKind::Replace),
                edit("b.json", EditKind::Create),
            ]);
            assert_eq!(report.applied, Vec::<String>::new());
            assert_eq!(report.pending, ["a.json", "b.json"]);
            assert!(report.error.is_some_and(|e| e.contains(stale)));
            assert_eq!(fs::read(dir.path().join("a.json"))?, b"old");
            assert!(!dir.path().join("b.json").exists());
        }
        Ok(())
    }

    #[test]
    fn late_failure_reports_applied_and_pending_without_clobbering_creation() -> io::Result<()> {
        for competing_file in [false, true] {
            let dir = tempfile::tempdir()?;
            fs::write(dir.path().join("a.json"), b"old")?;
            let mut observed = ReadSet::new(dir.path().canonicalize()?);
            for path in ["a.json", "b.json", "c.json"] {
                observed.add(path);
            }
            let report = observed.apply_with(
                &[
                    edit("a.json", EditKind::Replace),
                    edit("b.json", EditKind::Create),
                    edit("c.json", EditKind::Create),
                ],
                |index, path| {
                    if index != 1 {
                        return Ok(());
                    }
                    if competing_file {
                        fs::write(path, b"other")
                    } else {
                        Err(invalid("injected replacement failure"))
                    }
                },
            );
            assert_eq!(report.applied, ["a.json"]);
            assert_eq!(report.pending, ["b.json", "c.json"]);
            assert!(report.error.is_some());
            assert_eq!(fs::read(dir.path().join("a.json"))?, b"new");
            if competing_file {
                assert_eq!(fs::read(dir.path().join("b.json"))?, b"other");
            } else {
                assert!(!dir.path().join("b.json").exists());
            }
            assert!(!dir.path().join("c.json").exists());
        }
        Ok(())
    }

    #[test]
    fn read_only_replacement_does_not_leave_a_backup() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let target = root.join("output.json");
        fs::write(&target, b"old")?;
        let mut permissions = fs::metadata(&target)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&target, permissions)?;

        let mut observed = ReadSet::new(root.clone());
        observed.add("output.json");
        let report = observed.apply(&[edit("output.json", EditKind::Replace)]);
        assert!(report.error.is_none(), "{:?}", report.error);
        assert_eq!(report.applied, ["output.json"]);
        assert_eq!(fs::read(&target)?, b"new");
        assert!(fs::metadata(&target)?.permissions().readonly());
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }

    #[test]
    fn concurrent_save_after_final_check_is_not_overwritten() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let target = root.join("output.json");
        fs::write(&target, b"old")?;
        let mut observed = ReadSet::new(root.clone());
        observed.add("output.json");
        let report = observed.apply_with(&[edit("output.json", EditKind::Replace)], |_, path| {
            fs::write(path, b"saved by an editor")
        });
        assert!(report.applied.is_empty());
        assert_eq!(report.pending, ["output.json"]);
        assert!(
            report
                .error
                .is_some_and(|error| error.contains("changed after planning"))
        );
        assert_eq!(fs::read(&target)?, b"saved by an editor");
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }

    fn hook(run: impl FnMut(&str) -> io::Result<()> + 'static) {
        install::HOOK.set(Some(Box::new(run)));
    }

    const EXCHANGES: bool = cfg!(any(target_os = "linux", target_vendor = "apple"));

    /// Whatever step fails, the target ends up whole, with its permissions, and nothing is left
    /// beside it. `exchange` and `link` failing stand for filesystems without them.
    #[test]
    fn a_failed_install_step_never_loses_the_target() -> io::Result<()> {
        for failing in [
            &[] as &[&str],
            &["moved"],
            &["link"],
            &["exchange"],
            &["exchange", "moved"],
            &["exchange", "link"],
            &["exchange", "link", "moved"],
        ] {
            let dir = tempfile::tempdir()?;
            let root = dir.path().canonicalize()?;
            let target = root.join("output.json");
            fs::write(&target, b"old")?;
            let mut permissions = fs::metadata(&target)?.permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&target, permissions.clone())?;
            let mut observed = ReadSet::new(root.clone());
            observed.add("output.json");
            observed.add("created.json");
            let between = target.clone();
            hook(move |step| {
                // An exchange leaves no moment without a whole file at the target.
                if step == "moved" && EXCHANGES && !failing.contains(&"exchange") {
                    assert_eq!(fs::read(&between)?, b"new");
                    assert!(fs::metadata(&between)?.permissions().readonly());
                }
                if failing.contains(&step) {
                    return Err(invalid(format!("injected {step} failure")));
                }
                Ok(())
            });
            let report = observed.apply(&[
                edit("output.json", EditKind::Replace),
                edit("created.json", EditKind::Create),
            ]);
            let fails = failing.contains(&"moved");
            assert_eq!(
                report.error.is_some(),
                fails,
                "{failing:?} {:?}",
                report.error
            );
            assert_eq!(
                fs::read(&target)?,
                if fails { b"old" } else { b"new" },
                "{failing:?}"
            );
            assert_eq!(
                fs::metadata(&target)?.permissions(),
                permissions,
                "{failing:?}"
            );
            let files = if fails { 1 } else { 2 };
            assert_eq!(fs::read_dir(&root)?.count(), files, "{failing:?}");
        }
        Ok(())
    }

    /// Edits made between the swap and the check that refuses it: neither version may be lost.
    #[test]
    fn an_edit_during_a_refused_swap_is_kept() -> io::Result<()> {
        for (exchange, late) in [
            (true, Some(b"late")),
            (true, None),
            (false, Some(b"late")),
            (false, None),
        ] {
            let dir = tempfile::tempdir()?;
            let root = dir.path().canonicalize()?;
            let target = root.join("output.json");
            fs::write(&target, b"old")?;
            let mut observed = ReadSet::new(root.clone());
            observed.add("output.json");
            let path = target.clone();
            hook(move |step| match step {
                "exchange" if !exchange => Err(invalid("injected exchange failure")),
                "moved" => {
                    match late {
                        Some(bytes) => fs::write(&path, bytes)?,
                        None => _ = fs::remove_file(&path),
                    }
                    Err(invalid("injected refusal"))
                }
                _ => Ok(()),
            });
            let report = observed.apply(&[edit("output.json", EditKind::Replace)]);
            let error = report.error.unwrap_or_default();
            assert!(error.contains("injected refusal"), "{error}");
            let mut kept = vec![fs::read(&target)?];
            for entry in fs::read_dir(&root)? {
                let entry = entry?.path();
                if entry.is_dir() {
                    assert!(error.contains(&entry.display().to_string()), "{error}");
                    for name in ["new", "previous"] {
                        kept.extend(fs::read(entry.join(name)));
                    }
                }
            }
            kept.sort();
            let expected: &[&[u8]] = if late.is_some() {
                &[b"late", b"old"]
            } else {
                &[b"old"]
            };
            assert_eq!(kept, expected, "exchange: {exchange}, late: {late:?}");
        }
        Ok(())
    }

    /// New outputs get the modes `File::create` and `create_dir` give, so the umask decides.
    #[cfg(unix)]
    #[test]
    fn new_outputs_follow_the_umask() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| fs::metadata(path).map(|m| m.permissions().mode() & 0o777);
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::write(root.join("reference.json"), b"")?;
        fs::create_dir(root.join("reference"))?;
        let (file_mode, dir_mode) = (
            mode(&root.join("reference.json"))?,
            mode(&root.join("reference"))?,
        );

        let mut observed = ReadSet::new(root.clone());
        observed.add("created.json");
        let report = observed.apply(&[edit("created.json", EditKind::Create)]);
        assert!(report.error.is_none(), "{:?}", report.error);
        publish_capture(&root.join("capture"), &[("manifest.json", b"{}")])?;

        for (path, expected) in [
            ("created.json", file_mode),
            ("capture", dir_mode),
            ("capture/manifest.json", file_mode),
        ] {
            assert_eq!(mode(&root.join(path))?, expected, "{path}");
        }
        Ok(())
    }

    /// A write stage holds the old file and the new one before it is linked in, so other
    /// users must not reach it, whatever the umask.
    #[cfg(unix)]
    #[test]
    fn write_stages_stay_private() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::write(root.join("old.json"), b"old")?;
        let mut observed = ReadSet::new(root.clone());
        observed.add("old.json");
        observed.add("created.json");
        let mut modes = Vec::new();
        let report = observed.apply_with(
            &[
                edit("old.json", EditKind::Replace),
                edit("created.json", EditKind::Create),
            ],
            |_, _| {
                for entry in fs::read_dir(&root)? {
                    let entry = entry?;
                    if entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".citesync-write-")
                    {
                        modes.push(entry.metadata()?.permissions().mode() & 0o777);
                    }
                }
                Ok(())
            },
        );
        assert!(report.error.is_none(), "{:?}", report.error);
        assert!(!modes.is_empty());
        assert!(modes.iter().all(|&mode| mode == 0o700), "{modes:?}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_recreated_parent_does_not_redirect_a_staged_write() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let parent = root.join("active");
        let moved = root.join("moved");
        fs::create_dir(&parent)?;
        fs::write(parent.join("output.json"), b"old")?;
        let mut observed = ReadSet::new(root.clone());
        observed.add("active/output.json");
        let report =
            observed.apply_with(&[edit("active/output.json", EditKind::Replace)], |_, _| {
                fs::rename(&parent, &moved)?;
                fs::create_dir(&parent)?;
                fs::write(parent.join("output.json"), b"other project file")
            });
        assert!(report.applied.is_empty());
        assert_eq!(report.pending, ["active/output.json"]);
        assert!(
            report
                .error
                .is_some_and(|error| error.contains("changed after planning"))
        );
        assert_eq!(fs::read(parent.join("output.json"))?, b"other project file");
        assert_eq!(fs::read(moved.join("output.json"))?, b"old");
        assert_eq!(fs::read_dir(moved)?.count(), 1);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlink_outputs_and_ancestors_are_not_observed_as_regular_files() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::create_dir(root.join("elsewhere"))?;
        fs::write(root.join("elsewhere/target"), b"untouched")?;
        std::os::unix::fs::symlink("elsewhere/target", root.join("link"))?;
        std::os::unix::fs::symlink("elsewhere", root.join("parent"))?;
        let mut observed = ReadSet::new(root.to_path_buf());
        for path in ["link", "parent/target"] {
            assert!(
                matches!(observed.add(path), Input::Unreadable(reason) if reason.contains("symlink"))
            );
        }
        assert_eq!(fs::read(root.join("elsewhere/target"))?, b"untouched");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn junction_inputs_and_ancestors_are_refused_as_reparse_points() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("elsewhere"))?;
        fs::write(dir.path().join("elsewhere/target.json"), b"untouched")?;
        // Junctions need no privilege, unlike symlinks.
        for link in ["folder.json", "parent"] {
            let status = std::process::Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(dir.path().join(link))
                .arg(dir.path().join("elsewhere"))
                .status()?;
            assert!(status.success(), "mklink /J {link}");
        }
        let mut observed = ReadSet::new(dir.path().canonicalize()?);
        for path in ["folder.json", "parent/target.json"] {
            assert!(
                matches!(observed.add(path), Input::Unreadable(reason) if reason.contains("reparse point")),
                "{path}"
            );
        }
        Ok(())
    }

    #[test]
    fn unexpected_types_are_refused_and_missing_parents_are_missing() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("folder.json"))?;
        fs::write(dir.path().join("plain"), b"file")?;
        let mut observed = ReadSet::new(dir.path().canonicalize()?);
        for path in ["folder.json", "plain/child.json"] {
            assert!(
                matches!(observed.add(path), Input::Unreadable(reason) | Input::Directory(reason) if reason.contains("unexpected file type")),
                "{path}"
            );
        }
        assert_eq!(observed.add("absent/child.json"), Input::Missing);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn errors_other_than_not_found_are_not_read_as_missing() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let long = "x".repeat(300);
        fs::write(dir.path().join("a.json"), b"{}")?;
        let mut observed = ReadSet::new(dir.path().canonicalize()?);
        assert_eq!(observed.add("a.json"), Input::Present(b"{}".to_vec()));
        for path in [long.clone(), format!("{long}/a.json")] {
            assert!(
                matches!(observed.add(&path), Input::Unreadable(_)),
                "{path}"
            );
        }
        Ok(())
    }

    #[test]
    fn inputs_over_the_limit_are_unreadable_not_truncated() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("limit.json"), vec![b' '; MAX_BYTES])?;
        fs::write(dir.path().join("over.json"), vec![b' '; MAX_BYTES + 1])?;
        let mut observed = ReadSet::new(dir.path().canonicalize()?);
        assert!(
            matches!(observed.add("limit.json"), Input::Present(data) if data.len() == MAX_BYTES)
        );
        assert!(
            matches!(observed.add("over.json"), Input::Unreadable(reason) if reason.contains("exceeds"))
        );
        Ok(())
    }

    #[test]
    fn a_member_without_inherited_fields_does_not_read_ancestors() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("Cargo.toml"), b"[[[not toml")?;
        let member = dir.path().join("member");
        fs::create_dir(&member)?;
        fs::write(
            member.join("Cargo.toml"),
            b"[package]\nname = 'ripple'\nversion = '1.0.0'\n",
        )?;
        let mut observed = ReadSet::new(member.canonicalize()?);
        assert!(matches!(observed.add("Cargo.toml"), Input::Present(_)));
        assert!(observed.cargo_workspaces()?.is_empty());
        Ok(())
    }

    #[test]
    fn any_change_to_a_read_input_or_workspace_refuses_the_plan() -> io::Result<()> {
        // Swapping in a new file with the same bytes changes only the file identity.
        for (changed, same_bytes) in [
            (None, false),
            (Some("member/a.json"), false),
            (Some("member/a.json"), true),
            (Some("Cargo.toml"), false),
            (Some("Cargo.toml"), true),
        ] {
            let dir = tempfile::tempdir()?;
            let member = dir.path().join("member");
            fs::create_dir(&member)?;
            fs::write(
                dir.path().join("Cargo.toml"),
                b"[workspace]\n[workspace.package]\nversion = '1.0.0'\n",
            )?;
            fs::write(
                member.join("Cargo.toml"),
                b"[package]\nname = 'ripple'\nversion.workspace = true\n",
            )?;
            fs::write(member.join("a.json"), b"old")?;
            let mut observed = ReadSet::new(member.canonicalize()?);
            observed.add("Cargo.toml");
            observed.add("a.json");
            assert_eq!(observed.cargo_workspaces()?.len(), 1);
            if let Some(path) = changed {
                let target = dir.path().join(path);
                if same_bytes {
                    let staged = dir.path().join("staged");
                    fs::write(&staged, fs::read(&target)?)?;
                    fs::rename(staged, target)?;
                } else {
                    // Writing in place keeps the file identity and changes only the bytes.
                    fs::write(target, b"changed")?;
                }
            }
            let report = observed.apply(&[edit("a.json", EditKind::Replace)]);
            if changed.is_none() {
                assert_eq!(report.applied, ["a.json"], "{:?}", report.error);
                assert_eq!(fs::read(member.join("a.json"))?, b"new");
            } else {
                assert_eq!(report.applied, Vec::<String>::new(), "{changed:?}");
                assert!(
                    report
                        .error
                        .as_ref()
                        .is_some_and(|e| e.contains("changed after planning")),
                    "{changed:?} {same_bytes}: {:?}",
                    report.error
                );
                assert_ne!(fs::read(member.join("a.json"))?, b"new");
            }
        }
        Ok(())
    }
}
