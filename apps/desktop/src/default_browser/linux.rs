//! Linux: the handler for web links is a desktop entry, `farloop.desktop`, whose command
//! is `farloop open %u`. A package installs it in `/usr/share/applications`. Where
//! there is no package (an AppImage, a build from source), it is written into the
//! person's own `applications` folder the first time it is needed.
//!
//! The default is set with `xdg-settings`, which knows each desktop's own way. Where
//! that tool is missing or refuses, `xdg-mime` sets the two schemes, and as a last
//! resort `mimeapps.list` is written by hand.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::Browser;

pub const AVAILABLE: bool = true;

/// The handler's name, as `xdg-settings` wants it.
const HANDLER: &str = "farloop.desktop";
/// The one handler file, shared with the packages.
const HANDLER_FILE: &str = include_str!("../../../../packaging/linux/farloop.desktop");
const SCHEMES: [&str; 2] = ["x-scheme-handler/http", "x-scheme-handler/https"];

pub fn is_registered() -> bool {
    find(HANDLER).is_some_and(|path| works(&path))
}

pub fn is_default() -> bool {
    current().as_deref() == Some(HANDLER)
}

pub fn make_default() -> Result<(), String> {
    register()?;
    set(HANDLER)
}

pub fn give_back(browser: &str) -> Result<(), String> {
    if find(browser).is_none() {
        return Err(format!("{browser} is not installed any more."));
    }
    set(browser)
}

pub fn list_browsers() -> Vec<Browser> {
    let mut seen = BTreeSet::new();
    let mut browsers = Vec::new();
    for directory in application_directories() {
        let mut files = Vec::new();
        collect(&directory, &directory, &mut files);
        for (id, path) in files {
            // An entry in an earlier folder hides one of the same name further on.
            if !seen.insert(id.clone()) || id == HANDLER {
                continue;
            }
            let Some(entry) = Entry::read(&path) else { continue };
            if entry.hidden || !SCHEMES.iter().any(|scheme| entry.mime_types.iter().any(|kind| kind == scheme)) {
                continue;
            }
            browsers.push(Browser { id, name: entry.name });
        }
    }
    browsers.sort_by_key(|browser| browser.name.to_lowercase());
    browsers
}

pub fn current() -> Option<String> {
    let asked = output("xdg-settings", &["get", "default-web-browser"]).or_else(|| output("xdg-mime", &["query", "default", SCHEMES[1]]));
    asked.or_else(|| from_mimeapps(SCHEMES[1]))
}

// MARK: Setting the default

fn set(id: &str) -> Result<(), String> {
    let now = || current().as_deref() == Some(id);
    run("xdg-settings", &["set", "default-web-browser", id]);
    if !now() {
        run("xdg-mime", &["default", id, SCHEMES[0], SCHEMES[1]]);
    }
    if !now() {
        write_mimeapps(id).map_err(|error| format!("The default browser could not be changed: {error}."))?;
    }
    if now() { Ok(()) } else { Err("The system did not take the change. Set the default browser in your desktop's settings.".to_owned()) }
}

/// `~/.config/mimeapps.list`, where the choice is kept when no tool is there to write it.
fn mimeapps() -> Option<PathBuf> {
    let config =
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute()).or_else(|| Some(home()?.join(".config")))?;
    Some(config.join("mimeapps.list"))
}

fn from_mimeapps(scheme: &str) -> Option<String> {
    let text = fs::read_to_string(mimeapps()?).ok()?;
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Default Applications]";
        } else if inside
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == scheme
        {
            return value.split(';').map(str::trim).find(|id| !id.is_empty()).map(str::to_owned);
        }
    }
    None
}

fn write_mimeapps(id: &str) -> std::io::Result<()> {
    let path = mimeapps().ok_or_else(|| std::io::Error::other("no home directory"))?;
    let text = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    let (mut inside, mut found) = (false, false);
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == "[Default Applications]";
            found |= inside;
        } else if inside && SCHEMES.iter().any(|scheme| trimmed.split_once('=').is_some_and(|(key, _)| key.trim() == *scheme)) {
            continue;
        }
        lines.push(line.to_owned());
        if inside && trimmed.starts_with('[') {
            lines.extend(SCHEMES.iter().map(|scheme| format!("{scheme}={id}")));
        }
    }
    if !found {
        lines.push("[Default Applications]".to_owned());
        lines.extend(SCHEMES.iter().map(|scheme| format!("{scheme}={id}")));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, lines.join("\n") + "\n")
}

// MARK: The handler's desktop entry

/// Makes sure a handler entry exists whose command can be run.
fn register() -> Result<(), String> {
    if is_registered() {
        return Ok(());
    }
    let command = handler_command().ok_or("The farloop command was not found beside the app.")?;
    let directory = user_applications().ok_or("There is no home directory to write the link handler into.")?;
    let entry: String =
        HANDLER_FILE.lines().map(|line| if line.starts_with("Exec=") { format!("Exec={command} open %u\n") } else { format!("{line}\n") }).collect();
    fs::create_dir_all(&directory)
        .and_then(|()| fs::write(directory.join(HANDLER), entry))
        .map_err(|error| format!("The link handler could not be written: {error}."))?;
    // Some desktops read a cache of these entries.
    run("update-desktop-database", &[&directory.to_string_lossy()]);
    Ok(())
}

/// What the handler runs. From an AppImage it is the AppImage itself, which passes
/// `open` on to the command inside it: the path inside changes at every start.
fn handler_command() -> Option<String> {
    if let Some(image) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|path| path.is_file()) {
        return Some(quoted(&image));
    }
    if crate::command_line::on_path().is_some() {
        return Some("farloop".to_owned());
    }
    crate::daemon::command_path().filter(|path| path.is_absolute()).map(|path| quoted(&path))
}

/// A path as one word of an `Exec` line. It is left bare when it can be: older copies
/// of `xdg-open` do not understand a quoted program.
fn quoted(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !text.is_empty() && text.chars().all(|character| character.is_ascii_alphanumeric() || "/._-+@:,".contains(character)) {
        return text.into_owned();
    }
    let mut word = String::from("\"");
    for character in path.to_string_lossy().chars() {
        if matches!(character, '"' | '`' | '$' | '\\') {
            word.push('\\');
        }
        word.push(character);
    }
    word.push('"');
    word
}

/// Whether the program an entry starts is there.
fn works(entry: &Path) -> bool {
    let Some(entry) = Entry::read(entry) else { return false };
    let Some(program) = first_word(&entry.exec) else { return false };
    if program.contains('/') { Path::new(&program).is_file() } else { program_on_path(&program) }
}

fn first_word(exec: &str) -> Option<String> {
    let exec = exec.trim();
    if let Some(rest) = exec.strip_prefix('"') {
        let mut word = String::new();
        let mut characters = rest.chars();
        while let Some(character) = characters.next() {
            match character {
                '"' => return Some(word),
                '\\' => word.push(characters.next()?),
                other => word.push(other),
            }
        }
        return None;
    }
    exec.split_whitespace().next().map(str::to_owned)
}

fn program_on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|directory| directory.join(name).is_file()))
}

// MARK: Desktop entries

struct Entry {
    name: String,
    exec: String,
    mime_types: Vec<String>,
    hidden: bool,
}

impl Entry {
    /// Reads the `[Desktop Entry]` group of a file.
    fn read(path: &Path) -> Option<Self> {
        let text = fs::read_to_string(path).ok()?;
        let mut entry = Entry { name: String::new(), exec: String::new(), mime_types: Vec::new(), hidden: false };
        let mut inside = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                inside = line == "[Desktop Entry]";
                continue;
            }
            let Some((key, value)) = line.split_once('=').filter(|_| inside) else { continue };
            let value = value.trim();
            match key.trim() {
                "Name" => entry.name = value.to_owned(),
                "Exec" => entry.exec = value.to_owned(),
                "MimeType" => entry.mime_types = value.split(';').map(str::trim).filter(|kind| !kind.is_empty()).map(str::to_owned).collect(),
                "Hidden" => entry.hidden = value == "true",
                _ => {}
            }
        }
        (!entry.name.is_empty() && !entry.exec.is_empty()).then_some(entry)
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|path| path.is_absolute())
}

fn user_applications() -> Option<PathBuf> {
    let data =
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute()).or_else(|| Some(home()?.join(".local/share")))?;
    Some(data.join("applications"))
}

/// Every `applications` folder, the person's own first.
fn application_directories() -> Vec<PathBuf> {
    let system = std::env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    user_applications()
        .into_iter()
        .chain(system.split(':').filter(|directory| directory.starts_with('/')).map(|directory| Path::new(directory).join("applications")))
        .collect()
}

fn find(id: &str) -> Option<PathBuf> {
    application_directories().into_iter().map(|directory| directory.join(id)).find(|path| path.is_file())
}

/// The desktop entries under a folder, each with its id: the path below the folder, with
/// `-` for `/`.
fn collect(root: &Path, directory: &Path, into: &mut Vec<(String, PathBuf)>) {
    let Ok(listing) = fs::read_dir(directory) else { return };
    for item in listing.flatten() {
        let path = item.path();
        if path.is_dir() {
            if into.len() < 4096 {
                collect(root, &path, into);
            }
        } else if path.extension().is_some_and(|extension| extension == "desktop")
            && let Ok(below) = path.strip_prefix(root)
        {
            into.push((below.to_string_lossy().replace('/', "-"), path));
        }
    }
}

// MARK: Running the system's tools

fn run(program: &str, arguments: &[&str]) -> bool {
    Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// What a tool printed, when it ran and printed something.
fn output(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_of_an_exec_line_is_found() {
        assert_eq!(first_word("farloop open %u").as_deref(), Some("farloop"));
        assert_eq!(first_word(r#""/home/sam/My Apps/Farloop.AppImage" open %u"#).as_deref(), Some("/home/sam/My Apps/Farloop.AppImage"));
        assert_eq!(first_word(r#""/odd/pa\"th" open %u"#).as_deref(), Some(r#"/odd/pa"th"#));
        assert_eq!(first_word(""), None);
    }

    #[test]
    fn a_path_is_quoted_for_an_exec_line() {
        assert_eq!(quoted(Path::new("/home/sam/My Apps/Farloop.AppImage")), r#""/home/sam/My Apps/Farloop.AppImage""#);
        assert_eq!(quoted(Path::new("/home/sam/Apps/farloop-v0.1.0-linux-x86_64.AppImage")), "/home/sam/Apps/farloop-v0.1.0-linux-x86_64.AppImage");
        assert_eq!(quoted(Path::new("/odd/$HOME`x`")), r#""/odd/\$HOME\`x\`""#);
    }

    #[test]
    fn the_handler_file_is_a_browser_entry_that_runs_the_command() {
        let directory = std::env::temp_dir().join(format!("farloop-entry-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join(HANDLER);
        fs::write(&file, HANDLER_FILE).unwrap();
        let entry = Entry::read(&file).unwrap();
        assert_eq!(entry.name, "Farloop");
        assert_eq!(entry.exec, "farloop open %u");
        assert!(SCHEMES.iter().all(|scheme| entry.mime_types.iter().any(|kind| kind == scheme)));
        assert!(!entry.hidden);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn desktop_entries_are_named_by_their_path() {
        let root = std::env::temp_dir().join(format!("farloop-entries-{}", std::process::id()));
        fs::create_dir_all(root.join("kde")).unwrap();
        fs::write(root.join("firefox.desktop"), "[Desktop Entry]\nName=Firefox\nExec=firefox %u\n").unwrap();
        fs::write(root.join("kde/konqueror.desktop"), "[Desktop Entry]\nName=Konqueror\nExec=konqueror\n").unwrap();
        fs::write(root.join("notes.txt"), "not an entry").unwrap();
        let mut found = Vec::new();
        collect(&root, &root, &mut found);
        let mut ids: Vec<String> = found.into_iter().map(|(id, _)| id).collect();
        ids.sort();
        assert_eq!(ids, ["firefox.desktop", "kde-konqueror.desktop"]);
        fs::remove_dir_all(&root).unwrap();
    }
}
