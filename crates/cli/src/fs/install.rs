use super::{Observed, invalid};
use citesync_core::{Edit, EditKind, Input};
use same_file::Handle;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Permissions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use rustix::fs::{self, AtFlags, Mode, OFlags};
#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};

/// How directory handles open. Search access is enough for the calls made through one, so an
/// ancestor the user may enter but not list, such as a shared `/home`, still opens.
#[cfg(unix)]
fn directory_flags() -> OFlags {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let access = OFlags::PATH;
    #[cfg(target_vendor = "apple")]
    let access = OFlags::from_bits_retain(libc::O_SEARCH as _);
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    let access = OFlags::RDONLY;
    access | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

#[cfg(test)]
type Hook = Box<dyn FnMut(&str) -> io::Result<()>>;

#[cfg(test)]
thread_local! {
    /// Runs at each named step of an install; an error makes that step fail.
    pub(super) static HOOK: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
}

fn step(name: &str) -> io::Result<()> {
    #[cfg(test)]
    return HOOK.with_borrow_mut(|hook| hook.as_mut().map_or(Ok(()), |hook| hook(name)));
    #[cfg(not(test))]
    {
        let _ = name;
        Ok(())
    }
}

pub(super) struct Directory {
    path: PathBuf,
    #[cfg(unix)]
    file: File,
    #[cfg(windows)]
    guards: Vec<File>,
}

impl Directory {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let mut ancestors: Vec<_> = path.ancestors().collect();
        ancestors.reverse();
        #[cfg(unix)]
        {
            let mut steps = ancestors.into_iter();
            let root = steps
                .next()
                .filter(|root| root.is_absolute())
                .ok_or_else(|| invalid("expected an absolute directory"))?;
            let mut file = File::from(fs::open(root, directory_flags(), Mode::empty())?);
            for step in steps {
                let name = step
                    .file_name()
                    .ok_or_else(|| invalid("expected a directory name"))?;
                file = File::from(fs::openat(&file, name, directory_flags(), Mode::empty())?);
            }
            Ok(Self {
                path: path.into(),
                file,
            })
        }
        #[cfg(windows)]
        {
            const BACKUP_SEMANTICS: u32 = 0x0200_0000;
            const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            const REPARSE_POINT: u32 = 0x0400;
            let guards = ancestors
                .into_iter()
                .map(|directory| {
                    // A handle without delete sharing prevents this path component from moving.
                    let file = fs::OpenOptions::new()
                        .read(true)
                        .share_mode(3)
                        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
                        .open(directory)?;
                    let attrs = file.metadata()?;
                    if !attrs.is_dir() || attrs.file_attributes() & REPARSE_POINT != 0 {
                        return Err(invalid(format!(
                            "refuse reparse point or unexpected file type at {}",
                            directory.display()
                        )));
                    }
                    Ok(file)
                })
                .collect::<io::Result<Vec<_>>>()?;
            Ok(Self {
                path: path.into(),
                guards,
            })
        }
    }

    pub(super) fn identity(&self) -> io::Result<Handle> {
        #[cfg(unix)]
        let file = &self.file;
        #[cfg(windows)]
        let file = self
            .guards
            .last()
            .ok_or_else(|| invalid("expected a directory handle"))?;
        Handle::from_file(file.try_clone()?)
    }

    pub(super) fn subdirectory(&self, name: &OsStr) -> io::Result<Self> {
        let path = self.path.join(name);
        #[cfg(unix)]
        {
            let file = fs::openat(&self.file, name, directory_flags(), Mode::empty()).map_err(
                |error| {
                    if matches!(error, rustix::io::Errno::NOTDIR | rustix::io::Errno::LOOP) {
                        invalid(format!(
                            "refuse symlink or unexpected file type at {}",
                            path.display()
                        ))
                    } else {
                        error.into()
                    }
                },
            )?;
            Ok(Self {
                path,
                file: File::from(file),
            })
        }
        #[cfg(windows)]
        Self::open(&path)
    }

    /// `mode` applies on Unix only, narrowed by the umask.
    fn mkdir(&self, name: &OsStr, mode: u16) -> io::Result<()> {
        #[cfg(unix)]
        fs::mkdirat(&self.file, name, Mode::from_raw_mode(mode.into()))?;
        #[cfg(windows)]
        {
            let _ = mode;
            fs::create_dir(self.path.join(name))?;
        }
        Ok(())
    }

    fn reserve(&self, prefix: &str, mode: u16) -> io::Result<OsString> {
        let reservation = tempfile::Builder::new()
            .prefix(prefix)
            .disable_cleanup(true)
            .make_in(&self.path, |path| {
                let name = path
                    .file_name()
                    .ok_or_else(|| invalid("expected a staging name"))?;
                self.mkdir(name, mode)?;
                Ok(name.to_os_string())
            })
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "cannot create a temporary directory in {}: {error}",
                        self.path.display()
                    ),
                )
            })?;
        let (name, _) = reservation.into_parts();
        Ok(name)
    }

    /// Move a file or directory without replacing anything at the destination.
    fn move_new(&self, name: &OsStr, other: &Self, new: &OsStr) -> io::Result<()> {
        #[cfg(any(
            target_os = "linux",
            target_os = "android",
            target_vendor = "apple",
            target_os = "redox"
        ))]
        {
            fs::renameat_with(
                &self.file,
                name,
                &other.file,
                new,
                fs::RenameFlags::NOREPLACE,
            )?;
            Ok(())
        }
        #[cfg(windows)]
        {
            let source = self.path.join(name);
            let permissions = fs::symlink_metadata(&source)?.permissions();
            let mut path = tempfile::TempPath::try_from_path(source)?;
            path.disable_cleanup(true);
            let destination = other.path.join(new);
            path.persist_noclobber(&destination).map_err(|error| {
                if fs::symlink_metadata(&destination).is_ok() {
                    io::ErrorKind::AlreadyExists.into()
                } else {
                    error.error
                }
            })?;
            // `persist_noclobber` clears the read-only attribute.
            if permissions.readonly() {
                fs::set_permissions(destination, permissions)?;
            }
            Ok(())
        }
        #[cfg(not(any(
            windows,
            target_os = "linux",
            target_os = "android",
            target_vendor = "apple",
            target_os = "redox"
        )))]
        {
            let _ = (name, other, new);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this platform has no supported no-replace move",
            ))
        }
    }

    pub(super) fn read(&self, name: &OsStr) -> io::Result<File> {
        let path = self.path.join(name);
        #[cfg(unix)]
        let file = File::from(
            fs::openat(
                &self.file,
                name,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|error| {
                if error == rustix::io::Errno::LOOP {
                    invalid(format!("refuse symlink at {}", path.display()))
                } else {
                    error.into()
                }
            })?,
        );
        #[cfg(windows)]
        let file = {
            const BACKUP_SEMANTICS: u32 = 0x0200_0000;
            const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            const REPARSE_POINT: u32 = 0x0400;
            // Backup semantics let a directory open, so the type check below refuses it.
            let file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
                .open(&path)?;
            if file.metadata()?.file_attributes() & REPARSE_POINT != 0 {
                return Err(invalid(format!(
                    "refuse reparse point at {}",
                    path.display()
                )));
            }
            file
        };
        super::regular(&file.metadata()?, false, &path)?;
        Ok(file)
    }

    fn create(&self, name: &OsStr) -> io::Result<File> {
        #[cfg(unix)]
        let file = File::from(fs::openat(
            &self.file,
            name,
            OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
            // The umask narrows this, as for `File::create`.
            Mode::from_raw_mode(0o666),
        )?);
        #[cfg(windows)]
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.path.join(name))?;
        Ok(file)
    }

    fn move_to(&self, name: &OsStr, other: &Self, new: &OsStr) -> io::Result<()> {
        #[cfg(unix)]
        fs::renameat(&self.file, name, &other.file, new)?;
        #[cfg(windows)]
        fs::rename(self.path.join(name), other.path.join(new))?;
        Ok(())
    }

    /// Swap two files in one step, so that neither name is ever missing. After an error, both
    /// are where they were.
    fn exchange(&self, name: &OsStr, other: &Self, new: &OsStr) -> io::Result<()> {
        step("exchange")?;
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        {
            fs::renameat_with(
                &self.file,
                name,
                &other.file,
                new,
                fs::RenameFlags::EXCHANGE,
            )?;
            Ok(())
        }
        #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
        {
            let _ = (name, other, new);
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    /// Put a file at a free name, also on a filesystem without hard links.
    fn place(&self, name: &OsStr, other: &Self, new: &OsStr) -> io::Result<()> {
        match self.link_to(name, other, new) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                self.move_new(name, other, new)
            }
            result => result,
        }
    }

    fn link_to(&self, name: &OsStr, other: &Self, new: &OsStr) -> io::Result<()> {
        step("link")?;
        #[cfg(unix)]
        fs::linkat(&self.file, name, &other.file, new, AtFlags::empty())?;
        #[cfg(windows)]
        fs::hard_link(self.path.join(name), other.path.join(new))?;
        Ok(())
    }

    fn remove(&self, name: &OsStr, directory: bool) -> io::Result<()> {
        #[cfg(unix)]
        fs::unlinkat(
            &self.file,
            name,
            if directory {
                AtFlags::REMOVEDIR
            } else {
                AtFlags::empty()
            },
        )?;
        #[cfg(windows)]
        if directory {
            fs::remove_dir(self.path.join(name))?;
        } else {
            fs::remove_file(self.path.join(name))?;
        }
        Ok(())
    }
}

pub(crate) fn publish_capture(destination: &Path, files: &[(&str, &[u8])]) -> io::Result<()> {
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    let parent = Directory::open(&parent)?;
    let name = destination
        .file_name()
        .ok_or_else(|| invalid("expected a capture directory name"))?;
    // The stage becomes the output, so it gets the mode `create_dir` gives.
    let stage_name = parent.reserve(".citesync-capture-", 0o777)?;
    let result = (|| {
        let stage = parent.subdirectory(&stage_name)?;
        for (name, bytes) in files {
            let mut file = stage.create(OsStr::new(name))?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        // Windows holds directory names in place while their guards are open.
        drop(stage);
        parent.move_new(&stage_name, &parent, name)
    })();
    if result.is_err() {
        if let Ok(stage) = parent.subdirectory(&stage_name) {
            for (name, _) in files {
                let _ = stage.remove(OsStr::new(name), false);
            }
        }
        let _ = parent.remove(&stage_name, true);
    }
    result
}

pub(super) struct Staged {
    parent: Directory,
    directory: Option<Directory>,
    temporary: OsString,
    name: OsString,
    /// The staged name of the file that was at the target, while it must outlive this stage.
    retained: Option<&'static str>,
}

impl Staged {
    pub(super) fn new(target: &Path, observed: &Observed, edit: &Edit) -> io::Result<Self> {
        let path = target
            .parent()
            .ok_or_else(|| invalid("expected a target directory"))?;
        let name = target
            .file_name()
            .ok_or_else(|| invalid("expected a target name"))?;
        let parent = Directory::open(path)?;
        if Some(&parent.identity()?) != observed.parent.as_ref() {
            return Err(invalid(format!("{:?} changed after planning", edit.path)));
        }
        // Private: it holds the new file and the previous one while they are swapped.
        let temporary = parent.reserve(".citesync-write-", 0o700)?;
        // Keep cleanup relative to the parent handle, even if its path moves.
        let directory = parent.subdirectory(&temporary);
        let mut stage = Self {
            parent,
            directory: None,
            temporary,
            name: name.into(),
            retained: None,
        };
        stage.directory = Some(directory?);
        let directory = stage.dir()?;
        let mut file = directory.create(OsStr::new("new"))?;
        if edit.kind == EditKind::Replace {
            let permissions: Permissions =
                stage.parent.read(&stage.name)?.metadata()?.permissions();
            file.set_permissions(permissions)?;
            let mut label = directory.create(OsStr::new("destination"))?;
            writeln!(label, "{}", target.display())?;
            label.sync_all()?;
        }
        file.write_all(&edit.bytes)?;
        file.sync_all()?;
        Ok(stage)
    }

    fn dir(&self) -> io::Result<&Directory> {
        self.directory
            .as_ref()
            .ok_or_else(|| invalid("expected a staging directory"))
    }

    pub(super) fn install(&mut self, edit: &Edit, observed: &Observed) -> io::Result<()> {
        let path = &self.parent.path;
        if Some(&Directory::open(path)?.identity()?) != observed.parent.as_ref() {
            return Err(invalid(format!("{:?} changed after planning", edit.path)));
        }
        let new = OsStr::new("new");
        if edit.kind == EditKind::Create {
            return self.dir()?.place(new, &self.parent, &self.name);
        }

        // Move whatever is actually there before checking it. Leave it recoverable if restore loses a race.
        // Any exchange error leaves both files in place, so the two-step move can still try.
        let exchanged = self.parent.exchange(&self.name, self.dir()?, new).is_ok();
        let retained = if exchanged { "new" } else { "previous" };
        let held = OsStr::new(retained);
        if !exchanged {
            self.parent.move_to(&self.name, self.dir()?, held)?;
        }
        self.retained = Some(retained);
        let result = (|| {
            step("moved")?;
            let file = self.dir()?.read(held)?;
            let identity = Handle::from_file(file.try_clone()?)?;
            let input: Input = super::file_input(file);
            if Some(&identity) != observed.file.as_ref() || input != observed.input {
                return Err(invalid(format!("{:?} changed after planning", edit.path)));
            }
            if exchanged {
                return Ok(());
            }
            self.dir()?.place(new, &self.parent, &self.name)
        })();
        if let Err(error) = &result
            && let Err(restore) = self.restore(held, exchanged, edit)
        {
            return Err(invalid(format!(
                "{error}; cannot restore {:?}: {restore}; the other version is in {}",
                edit.path,
                self.dir()?.path.join(held).display()
            )));
        }
        self.retained = None;
        result
    }

    /// Put the held file back at the target. An error means `held` is a file nobody else has.
    fn restore(&self, held: &OsStr, exchanged: bool, edit: &Edit) -> io::Result<()> {
        let directory = self.dir()?;
        if exchanged && self.parent.exchange(&self.name, directory, held).is_ok() {
            // Another program may have saved over the new file before it came back out.
            let input = super::file_input(directory.read(held)?);
            if input != Input::Present(edit.bytes.clone()) {
                return Err(invalid("the file changed again during the write"));
            }
            return Ok(());
        }
        // Not exchanged, or the target is gone: only an empty name may be filled.
        directory.place(held, &self.parent, &self.name)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(directory) = self.directory.take() {
            if self.retained != Some("new") {
                let _ = directory.remove(OsStr::new("new"), false);
            }
            if self.retained.is_some() {
                return;
            }
            let _ = directory.remove(OsStr::new("previous"), false);
            let _ = directory.remove(OsStr::new("destination"), false);
        }
        let _ = self.parent.remove(&self.temporary, true);
    }
}
