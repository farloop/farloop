//! Where Farloop keeps its few files. Everything sits in one directory that only the
//! current user can enter, which is what protects the daemon's socket.
//!
//! On Windows the daemon is reached through a named pipe, not a file, and `socket` holds
//! the pipe's name. The directory and its files get an access rule that names the user's
//! account and nobody else (see `sddl`), which is what mode `0700` and `0600` mean there.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Paths {
    pub directory: PathBuf,
    /// Where the daemon answers: a socket file, or on Windows the name of a pipe.
    pub socket: PathBuf,
    pub config: PathBuf,
    pub log: PathBuf,
    /// This computer's long-term key.
    pub identity: PathBuf,
    /// The paired phone's key and the mailboxes shared with it.
    pub pairing: PathBuf,
    /// The names and public keys of the machines this computer introduced to the phone.
    pub remotes: PathBuf,
}

impl Paths {
    /// `FARLOOP_HOME` if set, else the platform's place for application state.
    pub fn for_user() -> io::Result<Self> {
        Self::in_directory(Self::directory_for_user()?)
    }

    /// The directory `for_user` uses. Nothing is made or checked.
    pub fn directory_for_user() -> io::Result<PathBuf> {
        match std::env::var_os("FARLOOP_HOME") {
            Some(home) => Ok(PathBuf::from(home)),
            None => os::default_directory(),
        }
    }

    pub fn in_directory(directory: PathBuf) -> io::Result<Self> {
        os::private_directory(&directory)?;
        Ok(Self::named(directory))
    }

    /// The same names without making or checking the directory. For a program that must
    /// be quick and only looks: the daemon is the one that makes the directory.
    pub fn locate() -> io::Result<Self> {
        Self::directory_for_user().map(Self::named)
    }

    fn named(directory: PathBuf) -> Self {
        Self {
            socket: os::endpoint(&directory),
            config: directory.join("config.json"),
            log: directory.join("farloop.log"),
            identity: directory.join("identity.json"),
            pairing: directory.join("pairing.json"),
            remotes: directory.join("remotes.json"),
            directory,
        }
    }
}

/// Opens a file for writing from its start, readable by this user only. Keys and the
/// pairing are stored this way.
pub fn create_private(path: &Path) -> io::Result<File> {
    os::create_private(path)
}

/// Opens a file for adding lines at its end, readable by this user only.
pub fn append_private(path: &Path) -> io::Result<File> {
    os::append_private(path)
}

#[cfg(unix)]
mod os {
    use std::fs::{self, File, OpenOptions};
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::{Path, PathBuf};

    pub fn private_directory(directory: &Path) -> io::Result<()> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
        let metadata = fs::metadata(directory)?;
        if metadata.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} belongs to another user", directory.display())));
        }
        if metadata.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }

    pub fn endpoint(directory: &Path) -> PathBuf {
        directory.join("daemon.sock")
    }

    pub fn default_directory() -> io::Result<PathBuf> {
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
        if cfg!(target_os = "macos") {
            return Ok(home.join("Library/Application Support/Farloop"));
        }
        Ok(match std::env::var_os("XDG_STATE_HOME") {
            Some(state) => PathBuf::from(state).join("farloop"),
            None => home.join(".local/state/farloop"),
        })
    }

    pub fn create_private(path: &Path) -> io::Result<File> {
        OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(path)
    }

    pub fn append_private(path: &Path) -> io::Result<File> {
        OpenOptions::new().create(true).append(true).mode(0o600).open(path)
    }
}

#[cfg(windows)]
mod os {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::GENERIC_WRITE;
    use windows_sys::Win32::Storage::FileSystem::{FILE_GENERIC_WRITE, FILE_WRITE_DATA, WRITE_DAC};
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

    use crate::win::{security, text_at};

    pub fn private_directory(directory: &Path) -> io::Result<()> {
        security::private_directory(directory)
    }

    /// The daemon's pipe is named after the account and the directory. The directory is
    /// taken in the one spelling Windows itself gives it, so that every program that
    /// names the same directory finds the same pipe.
    pub fn endpoint(directory: &Path) -> PathBuf {
        let spelled = directory.canonicalize().unwrap_or_else(|_| directory.to_path_buf());
        // With no account there is no daemon to reach, and this name leads nowhere.
        let sid = security::user_sid().unwrap_or("S-1-0-0");
        PathBuf::from(crate::local::pipe_name(sid, &spelled.to_string_lossy()))
    }

    /// `%LOCALAPPDATA%\Farloop\Data`, asked from Windows and not from the environment,
    /// which whoever started this program could have changed. The app's installer puts
    /// the programs in `%LOCALAPPDATA%\Farloop`; the keys and settings get a folder of
    /// their own inside it, with their own access rule, so that an update or an uninstall
    /// of the programs never touches them by accident.
    pub fn default_directory() -> io::Result<PathBuf> {
        let mut path = null_mut();
        // SAFETY: the folder's identifier is a constant, and `path` is writable.
        let status = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut path) };
        // SAFETY: on success `path` is zero-ended text. Windows asks for it to be freed
        // whether the call succeeded or not.
        let folder = unsafe {
            let folder = (status >= 0).then(|| text_at(path));
            CoTaskMemFree(path.cast());
            folder
        };
        match folder.filter(|folder| !folder.is_empty()).map(PathBuf::from).or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from)) {
            Some(folder) => Ok(folder.join("Farloop").join("Data")),
            None => Err(io::Error::new(io::ErrorKind::NotFound, "Windows did not say where this account keeps its local data")),
        }
    }

    /// The directory's rule already covers what is made in it. Each file gets the rule
    /// of its own as well, so that it stays private if the directory's rule is changed.
    fn private(mut options: OpenOptions, access: u32, path: &Path) -> io::Result<File> {
        let file = options.create(true).access_mode(access | WRITE_DAC).open(path)?;
        security::private_file(&file)?;
        Ok(file)
    }

    pub fn create_private(path: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.write(true).truncate(true);
        private(options, GENERIC_WRITE, path)
    }

    pub fn append_private(path: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.append(true);
        // What `append` alone asks for: every right to write but the right to overwrite.
        private(options, FILE_GENERIC_WRITE & !FILE_WRITE_DATA, path)
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use std::io::Write;

    use super::*;
    use crate::win::security;

    fn scratch(name: &str) -> PathBuf {
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).unwrap();
        std::env::temp_dir().join(format!("fl-{name}-{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()))
    }

    #[test]
    fn the_directory_and_its_files_admit_one_account() {
        let me = security::user_sid().unwrap();
        // Parents are made on the way, as on the other systems.
        let directory = scratch("new").join("inner");
        let paths = Paths::in_directory(directory.clone()).unwrap();
        assert!(security::directory_is_private(&directory).unwrap());
        assert_eq!(security::who_may_open(&directory).unwrap(), (vec![me.to_owned()], false));
        // Asked again, it is found as it should be.
        Paths::in_directory(directory.clone()).unwrap();

        create_private(&paths.identity).unwrap().write_all(b"first and long").unwrap();
        assert_eq!(security::who_may_open(&paths.identity).unwrap(), (vec![me.to_owned()], false));
        create_private(&paths.identity).unwrap().write_all(b"second").unwrap();
        assert_eq!(std::fs::read(&paths.identity).unwrap(), b"second", "written from the start");

        append_private(&paths.log).unwrap().write_all(b"one\n").unwrap();
        append_private(&paths.log).unwrap().write_all(b"two\n").unwrap();
        assert_eq!(std::fs::read(&paths.log).unwrap(), b"one\ntwo\n");
        assert_eq!(security::who_may_open(&paths.log).unwrap(), (vec![me.to_owned()], false));

        // A file made the ordinary way inside the directory is covered by the directory's rule.
        std::fs::write(&paths.config, "{}").unwrap();
        assert_eq!(security::who_may_open(&paths.config).unwrap().0, [me]);
        let _ = std::fs::remove_dir_all(directory.parent().unwrap());
    }

    #[test]
    fn a_directory_with_a_looser_rule_is_corrected_and_its_files_with_it() {
        let me = security::user_sid().unwrap();
        let directory = scratch("loose");
        // Made the ordinary way, it takes the rule of the folder above, which lets in
        // more than this account (the system and the administrators, at least).
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("config.json"), "{}").unwrap();
        assert!(!security::directory_is_private(&directory).unwrap());

        let paths = Paths::in_directory(directory.clone()).unwrap();
        assert!(security::directory_is_private(&directory).unwrap());
        assert_eq!(security::who_may_open(&directory).unwrap(), (vec![me.to_owned()], false));
        assert_eq!(security::who_may_open(&paths.config).unwrap().0, [me], "what was already inside follows");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_where_the_directory_should_be_is_refused() {
        let file = scratch("file");
        std::fs::write(&file, "not a folder").unwrap();
        assert!(Paths::in_directory(file.clone()).is_err());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn the_same_directory_gives_the_same_pipe_however_it_is_spelled() {
        let directory = scratch("Spelled");
        let paths = Paths::in_directory(directory.clone()).unwrap();
        let shouted = PathBuf::from(directory.to_string_lossy().to_uppercase());
        let dotted = directory.join(".").join("..").join(directory.file_name().unwrap());
        assert_eq!(Paths::in_directory(shouted).unwrap().socket, paths.socket);
        assert_eq!(Paths::in_directory(dotted).unwrap().socket, paths.socket);
        assert_ne!(Paths::in_directory(scratch("Other")).unwrap().socket, paths.socket);
        // Without the variable, the directory is the account's own: `Farloop\Data` in its
        // local data, beside the folder the installer puts the programs in.
        assert!(os::default_directory().unwrap().ends_with(Path::new("Farloop").join("Data")));
        let _ = std::fs::remove_dir_all(&directory);
    }
}
