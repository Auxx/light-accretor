//! The profile store: one TOML file per profile in the configuration folder,
//! written at every change (REQ-PROF-004, REQ-PROF-005).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::model::{Profile, ProfileOutput, copy_name};
use crate::settings::KEYS;
use crate::{Error, Result};

/// The newest file format version this app reads (REQ-PROF-004).
const VERSION: i64 = 1;

/// Keys written as TOML integers, when the value is a whole number
/// (REQ-PROF-004: the file reads like the CLI's settings file).
const INTEGER_KEYS: &[&str] = &[
    "quality",
    "effort",
    "bit-depth",
    "width",
    "height",
    "long-edge",
    "percent",
    "dpi",
];
/// Keys written as TOML booleans, when the value is `true` or `false`.
const BOOLEAN_KEYS: &[&str] = &["srgb-profile", "lossless"];

/// A profile file that can't be read: it is left out of the store and never
/// written to or deleted (REQ-PROF-004).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub path: PathBuf,
    pub reason: String,
}

/// The profiles in one folder, each remembered with the path of its file
/// as it was read, so that a hand-named file (`Blog.TOML`) is written and
/// deleted under its own name.
pub struct Store {
    folder: PathBuf,
    profiles: Vec<(PathBuf, Profile)>,
}

impl Store {
    /// REQ-PROF-004: `%APPDATA%\Light Accretor\profiles` on Windows,
    /// `$XDG_CONFIG_HOME/light-accretor/profiles` or
    /// `~/.config/light-accretor/profiles` elsewhere.
    pub fn default_folder() -> Result<PathBuf> {
        Store::default_folder_from(|name| std::env::var_os(name))
    }

    /// `default_folder` with the environment as a parameter, so that a test
    /// needn't change the process's own (AC-PROF-004.6).
    pub fn default_folder_from(env: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf> {
        let set = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        if cfg!(windows) {
            let appdata = set("APPDATA").ok_or_else(|| {
                Error::Profile("can't find the profiles folder: APPDATA isn't set".to_string())
            })?;
            return Ok(appdata.join("Light Accretor").join("profiles"));
        }
        let config = match set("XDG_CONFIG_HOME") {
            Some(dir) => dir,
            None => set("HOME")
                .map(|home| home.join(".config"))
                .ok_or_else(|| {
                    Error::Profile(
                        "can't find the profiles folder: neither XDG_CONFIG_HOME nor HOME is set"
                            .to_string(),
                    )
                })?,
        };
        Ok(config.join("light-accretor").join("profiles"))
    }

    /// Reads every profile in `folder` (REQ-PROF-004). A folder that doesn't
    /// exist holds none, reports nothing and isn't created (REQ-PROF-005).
    /// A file that can't be read is reported and left alone.
    pub fn open(folder: &Path) -> (Store, Vec<Unreadable>) {
        let mut store = Store {
            folder: folder.to_path_buf(),
            profiles: Vec::new(),
        };
        let mut unreadable = Vec::new();
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (store, unreadable),
            Err(e) => {
                unreadable.push(Unreadable {
                    path: folder.to_path_buf(),
                    reason: e.to_string(),
                });
                return (store, unreadable);
            }
        };
        // Only `*.toml` files; the `.part` leftovers of a crash are ignored.
        // The files are read by file name, so that the result doesn't depend
        // on the order the system lists them in.
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("toml"))
                    && p.is_file()
            })
            .collect();
        files.sort();
        for path in files {
            let read = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|text| parse(&text));
            match read {
                // My call: of two files with the same profile name, the
                // first by file name is kept and the later one is unreadable.
                Ok(profile) => match store.clash(&profile.name, None) {
                    Some(other) => unreadable.push(Unreadable {
                        path,
                        reason: format!(
                            "a profile with the name {:?} exists already, ignoring letter case",
                            other.name
                        ),
                    }),
                    None => store.profiles.push((path, profile)),
                },
                Err(reason) => unreadable.push(Unreadable { path, reason }),
            }
        }
        (store, unreadable)
    }

    /// The profiles by name, ignoring letter case (REQ-PROF-004).
    pub fn list(&self) -> Vec<&Profile> {
        let mut list: Vec<&Profile> = self.profiles.iter().map(|(_, p)| p).collect();
        list.sort_by_key(|p| (p.name.to_lowercase(), p.name.clone()));
        list
    }

    /// The profile with this name, ignoring letter case.
    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.find(name).map(|i| &self.profiles[i].1)
    }

    /// A new profile with one output (REQ-PROF-002, REQ-PROF-003), saved.
    pub fn create(&mut self, name: &str) -> Result<&Profile> {
        let profile = Profile::new(name)?;
        self.check_unique(&profile.name, None)?;
        self.add(profile)
    }

    /// A new profile with these outputs, saved in one write, so that a
    /// failure leaves no profile behind (REQ-PROF-004).
    pub fn create_with(&mut self, name: &str, outputs: Vec<ProfileOutput>) -> Result<&Profile> {
        let mut profile = Profile::new(name)?;
        profile.outputs = outputs;
        self.check_unique(&profile.name, None)?;
        check_storable(&profile)?;
        sort_pairs(&mut profile);
        self.add(profile)
    }

    /// Changes a profile with `f` and saves it (REQ-PROF-004). When `f`
    /// fails, the result breaks a rule or the file can't be written, the
    /// profile stays as it was. Setting keys are kept in the order of
    /// `settings::KEYS`, so that the file and the store agree.
    pub fn update(&mut self, name: &str, f: impl FnOnce(&mut Profile) -> Result<()>) -> Result<()> {
        let i = self.find_or_err(name)?;
        let mut profile = self.profiles[i].1.clone();
        f(&mut profile)?;
        profile.name = Profile::check_name(&profile.name)?;
        self.check_unique(&profile.name, Some(i))?;
        check_storable(&profile)?;
        sort_pairs(&mut profile);
        self.save(&self.profiles[i].0, &profile)?;
        self.profiles[i].1 = profile;
        Ok(())
    }

    /// Renames a profile (REQ-PROF-002); its file keeps its name
    /// (REQ-PROF-004).
    pub fn rename(&mut self, name: &str, new_name: &str) -> Result<()> {
        self.update(name, |p| {
            p.name = new_name.to_string();
            Ok(())
        })
    }

    /// A copy of a profile with every output, named `<name> copy`,
    /// `<name> copy 2`… (REQ-PROF-003), in a file of its own.
    pub fn duplicate(&mut self, name: &str) -> Result<&Profile> {
        let i = self.find_or_err(name)?;
        let mut copy = self.profiles[i].1.clone();
        let candidate = copy_name(&copy.name, " copy", ' ', 100, |name| {
            self.clash(name, None).is_some()
        });
        copy.name = Profile::check_name(&candidate)?;
        self.add(copy)
    }

    /// Deletes a profile and its file (REQ-PROF-003).
    pub fn delete(&mut self, name: &str) -> Result<()> {
        let i = self.find_or_err(name)?;
        let path = self.profiles[i].0.clone();
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(&path, e)),
        }
        self.profiles.remove(i);
        Ok(())
    }

    fn path(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.toml"))
    }

    /// The profile named `name`, ignoring spaces at both ends and letter
    /// case, as the names are kept (REQ-PROF-002).
    fn find(&self, name: &str) -> Option<usize> {
        let name = name.trim().to_lowercase();
        self.profiles
            .iter()
            .position(|(_, p)| p.name.to_lowercase() == name)
    }

    fn find_or_err(&self, name: &str) -> Result<usize> {
        self.find(name)
            .ok_or_else(|| Error::Profile(format!("no profile named {name:?}")))
    }

    /// The profile whose name equals `name` ignoring letter case, other than
    /// the one at `except`.
    fn clash(&self, name: &str, except: Option<usize>) -> Option<&Profile> {
        let name = name.trim().to_lowercase();
        self.profiles
            .iter()
            .enumerate()
            .find(|(i, (_, p))| Some(*i) != except && p.name.to_lowercase() == name)
            .map(|(_, (_, p))| p)
    }

    /// REQ-PROF-002: no two profiles have names that differ only in letter
    /// case.
    fn check_unique(&self, name: &str, except: Option<usize>) -> Result<()> {
        match self.clash(name, except) {
            Some(other) => Err(Error::Name(format!(
                "{name:?}: a profile with that name exists ({:?}); names that differ only in \
                 letter case are the same",
                other.name
            ))),
            None => Ok(()),
        }
    }

    /// Saves a new profile under a new file identifier and keeps it.
    fn add(&mut self, profile: Profile) -> Result<&Profile> {
        let path = self.path(&self.new_id());
        self.save(&path, &profile)?;
        self.profiles.push((path, profile));
        match self.profiles.last() {
            Some((_, p)) => Ok(p),
            None => Err(Error::Profile("the profile wasn't kept".to_string())),
        }
    }

    /// REQ-PROF-004: eight hex digits from the system time and the process
    /// ID, that no file in the folder (readable or not) has.
    fn new_id(&self) -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut seed = (nanos as u32).wrapping_mul(0x9E37_79B1) ^ std::process::id();
        loop {
            let id = format!("{seed:08x}");
            let path = self.path(&id);
            if !path.exists() && !self.profiles.iter().any(|(p, _)| *p == path) {
                return id;
            }
            seed = seed.wrapping_add(1);
        }
    }

    /// Writes a profile's file, creating the folder first (REQ-PROF-004).
    fn save(&self, path: &Path, profile: &Profile) -> Result<()> {
        std::fs::create_dir_all(&self.folder).map_err(|e| io_error(&self.folder, e))?;
        crate::process::write_atomically(path, to_toml(profile).as_bytes())
    }
}

/// Keeps each output's keys in the order of `settings::KEYS`, so that the
/// file and the store agree.
fn sort_pairs(profile: &mut Profile) {
    for output in &mut profile.outputs {
        output
            .pairs
            .sort_by_key(|(k, _)| KEYS.iter().position(|key| key == k));
    }
}

fn io_error(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.display().to_string(),
        source,
    }
}

/// A profile the file format can hold: at least one output, only known keys,
/// each at most once, and no `name` among them. Anything else would make the
/// file unreadable (REQ-PROF-004), so it is refused before it is written.
fn check_storable(profile: &Profile) -> Result<()> {
    if profile.outputs.is_empty() {
        return Err(Error::Profile(
            "a profile needs at least one output".to_string(),
        ));
    }
    for output in &profile.outputs {
        for (i, (key, _)) in output.pairs.iter().enumerate() {
            if key == "name" || !KEYS.contains(&key.as_str()) {
                return Err(Error::Profile(format!(
                    "output {:?}: {key:?} isn't a setting",
                    output.name
                )));
            }
            if output.pairs[..i].iter().any(|(k, _)| k == key) {
                return Err(Error::Profile(format!(
                    "output {:?}: {key:?} is set twice",
                    output.name
                )));
            }
        }
    }
    Ok(())
}

/// The text of a profile's file (REQ-PROF-004): only the settings that are
/// set. Numbers and booleans are written as such when the value is exactly
/// one; any other value, an invalid one too, is written as text so that it
/// reads back the same.
pub fn to_toml(profile: &Profile) -> String {
    let text = |s: &str| toml::Value::String(s.to_string()).to_string();
    let mut out = format!("version = {VERSION}\nname = {}\n", text(&profile.name));
    for output in &profile.outputs {
        out.push_str(&format!("\n[[output]]\nname = {}\n", text(&output.name)));
        for (key, value) in &output.pairs {
            let is_integer = INTEGER_KEYS.contains(&key.as_str())
                && value.parse::<i64>().is_ok_and(|n| n.to_string() == *value);
            let is_boolean =
                BOOLEAN_KEYS.contains(&key.as_str()) && (value == "true" || value == "false");
            let written = if is_integer || is_boolean {
                value.clone()
            } else if key == "knee"
                && value
                    .parse::<f64>()
                    .is_ok_and(|f| f.is_finite() && f.to_string() == *value)
            {
                // Display of a float has no ".0", which TOML needs.
                value
                    .parse::<f64>()
                    .map(|f| toml::Value::Float(f).to_string())
                    .unwrap_or_else(|_| text(value))
            } else {
                text(value)
            };
            out.push_str(&format!("{key} = {written}\n"));
        }
    }
    out
}

/// Reads a profile file's text; `Err` is the reason it is unreadable
/// (REQ-PROF-004). Invalid values are fine here: `Profile::problems`
/// reports them.
fn parse(text: &str) -> std::result::Result<Profile, String> {
    let doc: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
    if let Some(key) = doc
        .keys()
        .find(|k| !["version", "name", "output"].contains(&k.as_str()))
    {
        return Err(format!("unknown key {key:?}"));
    }
    match doc.get("version") {
        Some(toml::Value::Integer(v)) if (1..=VERSION).contains(v) => {}
        Some(toml::Value::Integer(v)) if *v > VERSION => {
            return Err(format!(
                "version {v} is newer than this app reads (version {VERSION})"
            ));
        }
        Some(other) => return Err(format!("version = {other}: not a version")),
        None => return Err("no version".to_string()),
    }
    let name = match doc.get("name") {
        Some(toml::Value::String(s)) => Profile::check_name(s).map_err(|e| e.to_string())?,
        Some(other) => return Err(format!("name = {other}: not a name")),
        None => return Err("no name".to_string()),
    };
    let Some(toml::Value::Array(list)) = doc.get("output") else {
        return Err("no [[output]] tables".to_string());
    };
    if list.is_empty() {
        return Err("no [[output]] tables".to_string());
    }
    let mut outputs = Vec::new();
    for (i, item) in list.iter().enumerate() {
        let table = item
            .as_table()
            .ok_or_else(|| format!("output {} isn't a table", i + 1))?;
        let mut output_name = None;
        let mut pairs = Vec::new();
        // The table is read in key order, which the file's order isn't:
        // the pairs go in the order of `KEYS`, the order the store writes.
        for key in KEYS {
            let Some(v) = table.get(*key) else { continue };
            let v = match v {
                toml::Value::String(s) => s.clone(),
                toml::Value::Integer(n) => n.to_string(),
                toml::Value::Float(f) => f.to_string(),
                toml::Value::Boolean(b) => b.to_string(),
                other => {
                    return Err(format!(
                        "output {}: {key} = {other}: not a plain value",
                        i + 1
                    ));
                }
            };
            if *key == "name" {
                output_name = Some(v);
            } else {
                pairs.push((key.to_string(), v));
            }
        }
        if let Some(key) = table.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(format!("output {}: unknown key {key:?}", i + 1));
        }
        let name = output_name.ok_or_else(|| format!("output {} has no name", i + 1))?;
        outputs.push(ProfileOutput { name, pairs });
    }
    Ok(Profile { name, outputs })
}
