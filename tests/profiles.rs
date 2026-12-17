//! REQ-PROF: the profile store (docs/requirements/profiles.md). Tests are
//! named after the acceptance criteria they prove.
//!
//! This file covers AC-PROF-002.1, 002.2, 004.1 to 004.6 and 005.1.

mod common;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use common::temp;
use light_accretor::Error;
use light_accretor::profile::model::Profile;
use light_accretor::profile::store::{Store, Unreadable};

const EXAMPLE: &str = r#"version = 1
name = "Blog"

[[output]]
name = "thumb"
format = "avif"
fit = "long-edge"
long-edge = 1024
folder = "web/thumbs"

[[output]]
name = "full"
format = "jpeg"
"#;

fn names(store: &Store) -> Vec<String> {
    store.list().iter().map(|p| p.name.clone()).collect()
}

fn output_names(p: &Profile) -> Vec<&str> {
    p.outputs.iter().map(|o| o.name.as_str()).collect()
}

/// What a new store on the same folder lists, with every profile.
fn reload(folder: &Path) -> Vec<Profile> {
    let (store, unreadable) = Store::open(folder);
    assert!(unreadable.is_empty(), "{unreadable:?}");
    store.list().into_iter().cloned().collect()
}

fn same_on_disk(store: &Store, folder: &Path) {
    let on_disk = reload(folder);
    let in_store: Vec<Profile> = store.list().into_iter().cloned().collect();
    assert_eq!(on_disk, in_store);
}

fn toml_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .expect("the folder")
        .map(|e| e.expect("an entry").path())
        .collect();
    files.sort();
    files
}

#[test]
fn ac_prof_002_1_a_name_is_trimmed_and_unique_ignoring_case() {
    let dir = temp();
    let (mut store, _) = Store::open(dir.path());
    assert_eq!(store.create("  Blog  ").unwrap().name, "Blog");
    for again in ["blog", "BLOG", " Blog "] {
        match store.create(again) {
            Err(Error::Name(m)) => assert!(m.contains("a profile with that name exists"), "{m}"),
            other => panic!("{again:?}: {:?}", other.map(|p| p.name.clone())),
        }
    }
    assert_eq!(names(&store), ["Blog"]);
    assert_eq!(toml_files(dir.path()).len(), 1);
}

#[test]
fn ac_prof_002_2_an_empty_and_a_too_long_name_are_errors() {
    let dir = temp();
    let (mut store, _) = Store::open(dir.path());
    assert!(matches!(store.create(""), Err(Error::Name(_))));
    assert!(matches!(store.create("   "), Err(Error::Name(_))));
    assert!(matches!(
        store.create(&"a".repeat(101)),
        Err(Error::Name(_))
    ));
    assert!(store.list().is_empty());
    assert!(toml_files(dir.path()).is_empty());
    store.create(&"a".repeat(100)).unwrap();
    store.create("Web").unwrap();
    assert!(matches!(store.rename("Web", ""), Err(Error::Name(_))));
    assert!(matches!(
        store.rename("Web", &"b".repeat(101)),
        Err(Error::Name(_))
    ));
    assert!(matches!(store.rename("Web", "AAAA"), Ok(())));
    assert!(matches!(
        store.rename("aaaa", &"A".repeat(100)),
        Err(Error::Name(_))
    ));
    assert!(store.get("web").is_none());
    assert!(store.get("aaaa").is_some());
}

#[test]
fn ac_prof_004_1_every_change_is_saved_in_order() {
    let dir = temp();
    let folder = dir.path().join("profiles");
    let (mut store, _) = Store::open(&folder);

    // AC-PROF-003.1: a new profile, two new outputs.
    store.create("Blog").unwrap();
    same_on_disk(&store, &folder);
    for _ in 0..2 {
        store
            .update("Blog", |p| {
                p.add_output();
                Ok(())
            })
            .unwrap();
        same_on_disk(&store, &folder);
    }
    assert_eq!(
        output_names(store.get("Blog").unwrap()),
        ["output", "output-2", "output-3"]
    );

    // AC-PROF-003.2: duplicating twice.
    assert_eq!(store.duplicate("Blog").unwrap().name, "Blog copy");
    same_on_disk(&store, &folder);
    assert_eq!(store.duplicate("blog").unwrap().name, "Blog copy 2");
    same_on_disk(&store, &folder);
    assert_eq!(store.duplicate("Blog copy").unwrap().name, "Blog copy copy");
    assert_eq!(
        names(&store),
        ["Blog", "Blog copy", "Blog copy 2", "Blog copy copy"]
    );
    assert_eq!(
        store.get("Blog copy 2").unwrap().outputs,
        store.get("Blog").unwrap().outputs
    );
    assert_eq!(toml_files(&folder).len(), 4);
    same_on_disk(&store, &folder);

    // AC-PROF-003.3: settings, a duplicated output and a move.
    store
        .update("Blog", |p| {
            p.rename_output(0, "thumb")?;
            // Set out of the file's key order on purpose.
            p.set(0, "format", "avif");
            p.set(0, "folder", "web/thumbs");
            p.set(0, "quality", "40");
            p.set(0, "lossless", "false");
            p.set(0, "knee", "0.5");
            p.set(0, "dpi", "abc");
            p.duplicate_output(0);
            Ok(())
        })
        .unwrap();
    same_on_disk(&store, &folder);
    store
        .update("Blog", |p| {
            let last = p.outputs.len() - 1;
            p.move_output(last, 0);
            Ok(())
        })
        .unwrap();
    same_on_disk(&store, &folder);
    assert_eq!(
        output_names(store.get("Blog").unwrap()),
        ["output-3", "thumb", "thumb-copy", "output-2"]
    );
    store
        .update("Blog", |p| {
            p.remove_output(0)?;
            p.unset(0, "quality");
            Ok(())
        })
        .unwrap();
    same_on_disk(&store, &folder);
    store.rename("Blog copy", "Zed").unwrap();
    same_on_disk(&store, &folder);
    assert_eq!(
        names(&store),
        ["Blog", "Blog copy 2", "Blog copy copy", "Zed"]
    );
    store.delete("zed").unwrap();
    same_on_disk(&store, &folder);
    assert_eq!(toml_files(&folder).len(), 3);
}

#[test]
fn ac_prof_004_1_a_failed_change_leaves_the_profile_as_it_was() {
    let dir = temp();
    let (mut store, _) = Store::open(dir.path());
    store.create("Blog").unwrap();
    store.create("Web").unwrap();
    let before = store.get("Blog").unwrap().clone();
    let bytes = std::fs::read(toml_files(dir.path())[0].clone()).unwrap();

    let failed = store.update("Blog", |p| {
        p.add_output();
        Err(Error::Profile("no".to_string()))
    });
    assert!(failed.is_err());
    let renamed = store.update("Blog", |p| {
        p.add_output();
        p.name = "WEB".to_string();
        Ok(())
    });
    assert!(matches!(renamed, Err(Error::Name(_))));
    let bad_key = store.update("Blog", |p| {
        p.outputs[0]
            .pairs
            .push(("qualty".to_string(), "5".to_string()));
        Ok(())
    });
    assert!(matches!(bad_key, Err(Error::Profile(_))));
    assert!(matches!(
        store.update("Nope", |_| Ok(())),
        Err(Error::Profile(_))
    ));
    assert_eq!(store.get("Blog").unwrap(), &before);
    assert_eq!(reload(dir.path()).len(), 2);
    assert_eq!(
        std::fs::read(toml_files(dir.path())[0].clone()).unwrap(),
        bytes
    );
}

#[test]
fn ac_prof_004_2_the_file_has_only_the_keys_that_are_set() {
    let dir = temp();
    let (mut store, _) = Store::open(dir.path());
    store.create("Blog").unwrap();
    store
        .update("Blog", |p| {
            p.rename_output(0, "thumb")?;
            p.set(0, "format", "avif");
            p.set(0, "fit", "long-edge");
            p.set(0, "long-edge", "1024");
            p.set(0, "folder", "web/thumbs");
            p.add_output();
            p.rename_output(1, "full")?;
            Ok(())
        })
        .unwrap();

    let files = toml_files(dir.path());
    assert_eq!(files.len(), 1, "no .part leftover: {files:?}");
    let name = files[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.len() == "3f2a9c1e.toml".len()
            && name.ends_with(".toml")
            && name[..8].chars().all(|c| c.is_ascii_hexdigit()),
        "{name}"
    );
    let text = std::fs::read_to_string(&files[0]).unwrap();
    let written: toml::Table = toml::from_str(&text).unwrap();
    let expected: toml::Table = toml::from_str(EXAMPLE).unwrap();
    assert_eq!(written, expected);
    // Numbers are numbers, not text.
    assert_eq!(
        written["output"][0]["long-edge"],
        toml::Value::Integer(1024)
    );
    assert!(text.contains("long-edge = 1024\n"), "{text}");
    // No key but the ones shown.
    let keys = |t: &toml::Table| t.keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&written), ["name", "output", "version"]);
    let outputs = written["output"].as_array().unwrap();
    assert_eq!(
        keys(outputs[0].as_table().unwrap()),
        ["fit", "folder", "format", "long-edge", "name"]
    );
    assert_eq!(keys(outputs[1].as_table().unwrap()), ["format", "name"]);

    // The example itself reads as it is.
    let (store, unreadable) = Store::open(dir.path());
    assert!(unreadable.is_empty());
    assert_eq!(store.get("Blog").unwrap().outputs.len(), 2);
}

#[test]
fn ac_prof_004_3_an_unreadable_file_is_reported_and_left_alone() {
    let dir = temp();
    let files = [
        ("11111111.toml", EXAMPLE.to_string()),
        ("22222222.toml", "this is = not [ toml".to_string()),
        (
            "33333333.toml",
            EXAMPLE
                .replace("name = \"Blog\"", "name = \"Typo\"")
                .replace("format = \"jpeg\"", "format = \"jpeg\"\nqualty = 5"),
        ),
        (
            "44444444.toml",
            EXAMPLE
                .replace("version = 1", "version = 2")
                .replace("name = \"Blog\"", "name = \"Future\""),
        ),
        // A second "Blog": the later file is the unreadable one.
        ("55555555.toml", EXAMPLE.replace("Blog", "BLOG")),
    ];
    for (name, text) in &files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    std::fs::write(dir.path().join("66666666.toml.part"), "junk").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "junk").unwrap();

    let (mut store, unreadable) = Store::open(dir.path());
    assert_eq!(names(&store), ["Blog"]);
    let paths: Vec<&Path> = unreadable.iter().map(|u| u.path.as_path()).collect();
    let expected: Vec<PathBuf> = ["22222222", "33333333", "44444444", "55555555"]
        .iter()
        .map(|id| dir.path().join(format!("{id}.toml")))
        .collect();
    assert_eq!(
        paths,
        expected.iter().map(|p| p.as_path()).collect::<Vec<_>>()
    );
    let reason = |i: usize| unreadable[i].reason.as_str();
    assert!(reason(1).contains("qualty"), "{}", reason(1));
    assert!(reason(2).contains("version 2"), "{}", reason(2));
    assert!(reason(3).contains("exists already"), "{}", reason(3));
    assert!(!reason(0).is_empty());
    let Unreadable { path, .. } = &unreadable[0];
    assert!(path.ends_with("22222222.toml"));

    // Changes to the profile, and a new one, leave the files alone.
    store
        .update("Blog", |p| {
            p.add_output();
            Ok(())
        })
        .unwrap();
    store.create("Another").unwrap();
    store.delete("Another").unwrap();
    for (name, text) in files.iter().skip(1) {
        assert_eq!(
            std::fs::read(dir.path().join(name)).unwrap(),
            text.as_bytes(),
            "{name}"
        );
    }
    // Five profile files, the `.part` file and the notes: nothing was added
    // or removed by the change and the deleted profile's file is gone.
    assert_eq!(toml_files(dir.path()).len(), 7);
    let (_, again) = Store::open(dir.path());
    assert_eq!(again.len(), 4);
}

#[test]
fn ac_prof_004_4_an_invalid_value_is_read_as_an_invalid_output() {
    let dir = temp();
    let text = EXAMPLE.replace("format = \"jpeg\"", "format = \"jpeg\"\nquality = 0");
    std::fs::write(dir.path().join("aaaaaaaa.toml"), text).unwrap();
    let (store, unreadable) = Store::open(dir.path());
    assert!(unreadable.is_empty(), "{unreadable:?}");
    let blog = store.get("blog").expect("listed");
    let problems = blog.problems();
    assert_eq!(problems.len(), 1);
    assert!(matches!(
        &problems[0],
        Error::Setting { output, key, .. } if output == "full" && key == "quality"
    ));

    // A change keeps the invalid value, and it reads back the same.
    let mut store = store;
    store
        .update("Blog", |p| {
            p.add_output();
            p.set(2, "dpi", "many");
            Ok(())
        })
        .unwrap();
    let again = reload(dir.path());
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].problems().len(), 2);
    assert_eq!(&again[0], store.get("Blog").unwrap());
}

#[test]
fn ac_prof_004_5_renaming_keeps_the_files_name() {
    let dir = temp();
    let (mut store, _) = Store::open(dir.path());
    store.create("Blog").unwrap();
    let before = toml_files(dir.path());
    store.rename("Blog", "Web").unwrap();
    assert_eq!(toml_files(dir.path()), before);
    assert_eq!(names(&store), ["Web"]);
    let (again, _) = Store::open(dir.path());
    assert_eq!(names(&again), ["Web"]);
    // Only the letter case.
    store.rename("web", "WEB").unwrap();
    assert_eq!(names(&store), ["WEB"]);
    assert_eq!(toml_files(dir.path()), before);
}

fn fake(vars: &[(&'static str, OsString)]) -> impl Fn(&str) -> Option<OsString> + use<> {
    let vars = vars.to_vec();
    move |name| {
        vars.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    }
}

#[cfg(windows)]
#[test]
fn ac_prof_004_6_the_default_folder_on_windows() {
    let env = fake(&[("APPDATA", OsString::from(r"C:\Users\x\AppData\Roaming"))]);
    assert_eq!(
        Store::default_folder_from(env).unwrap(),
        PathBuf::from(r"C:\Users\x\AppData\Roaming")
            .join("Light Accretor")
            .join("profiles")
    );
    assert!(Store::default_folder_from(fake(&[])).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn ac_prof_004_6_the_default_folder_on_linux() {
    let dir = temp();
    let env = fake(&[
        ("XDG_CONFIG_HOME", dir.path().into()),
        ("HOME", OsString::from("/home/x")),
    ]);
    assert_eq!(
        Store::default_folder_from(env).unwrap(),
        dir.path().join("light-accretor/profiles")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn ac_prof_004_6_the_default_folder_falls_back_to_home() {
    for env in [
        fake(&[("HOME", OsString::from("/home/x"))]),
        fake(&[
            ("XDG_CONFIG_HOME", OsString::new()),
            ("HOME", OsString::from("/home/x")),
        ]),
    ] {
        assert_eq!(
            Store::default_folder_from(env).unwrap(),
            PathBuf::from("/home/x/.config/light-accretor/profiles")
        );
    }
    assert!(Store::default_folder_from(fake(&[])).is_err());
}

#[test]
fn ac_prof_004_6_the_default_folder_reads_the_environment() {
    match (
        Store::default_folder(),
        Store::default_folder_from(|name| std::env::var_os(name)),
    ) {
        (Ok(a), Ok(b)) => assert_eq!(a, b),
        (Err(_), Err(_)) => {}
        (a, b) => panic!("{a:?} and {b:?} differ"),
    }
}

#[test]
fn ac_prof_005_1_a_folder_that_doesnt_exist_holds_no_profiles() {
    let dir = temp();
    let folder = dir.path().join("not").join("there");
    let (store, unreadable) = Store::open(&folder);
    assert!(store.list().is_empty());
    assert!(unreadable.is_empty());
    assert!(!folder.exists());
    assert!(!dir.path().join("not").exists());

    // The folder is made when the first profile is saved.
    let (mut store, _) = Store::open(&folder);
    store.create("Blog").unwrap();
    assert!(folder.is_dir());
}

// ---------------------------------------------------------------- review of #16

fn file_names(folder: &Path) -> Vec<String> {
    toml_files(folder)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn ac_prof_002_1_a_name_with_spaces_around_it_finds_the_profile() {
    let dir = temp();
    let (mut store, _) = Store::open(dir.path());
    store.create("Blog").unwrap();
    assert_eq!(store.get(" blog ").unwrap().name, "Blog");
    store
        .update(" Blog ", |p| {
            p.add_output();
            Ok(())
        })
        .unwrap();
    assert_eq!(store.duplicate(" Blog ").unwrap().name, "Blog copy");
    store.rename(" Blog copy ", "Web").unwrap();
    store.delete(" Web ").unwrap();
    assert_eq!(names(&store), ["Blog"]);
    same_on_disk(&store, dir.path());
}

#[test]
fn ac_prof_004_1_a_profile_created_with_its_outputs_is_saved_once() {
    let dir = temp();
    let (mut store, _) = Store::open(dir.path());
    let mut outputs = Profile::new("x").unwrap().outputs;
    outputs[0].name = "thumb".to_string();
    outputs[0]
        .pairs
        .push(("quality".to_string(), "80".to_string()));
    let made = store.create_with(" Blog ", outputs.clone()).unwrap();
    assert_eq!(made.name, "Blog");
    assert_eq!(made.outputs, outputs);
    same_on_disk(&store, dir.path());

    // Outputs the file can't hold, and a name that exists: nothing is
    // kept or written.
    assert!(matches!(
        store.create_with("Web", Vec::new()),
        Err(Error::Profile(_))
    ));
    let mut bad = outputs.clone();
    bad[0].pairs.push(("qualty".to_string(), "5".to_string()));
    assert!(store.create_with("Web", bad).is_err());
    assert!(matches!(
        store.create_with("BLOG", outputs),
        Err(Error::Name(_))
    ));
    assert_eq!(names(&store), ["Blog"]);
    assert_eq!(toml_files(dir.path()).len(), 1);
}

#[test]
fn ac_prof_004_5_a_file_keeps_its_exact_name_when_changed_and_is_deleted() {
    let dir = temp();
    let text = light_accretor::profile::store::to_toml(&Profile::new("Blog").unwrap());
    std::fs::write(dir.path().join("ABCD1234.TOML"), text).unwrap();
    let (mut store, unreadable) = Store::open(dir.path());
    assert!(unreadable.is_empty(), "{unreadable:?}");
    store
        .update("Blog", |p| {
            p.add_output();
            Ok(())
        })
        .unwrap();
    assert_eq!(file_names(dir.path()), ["ABCD1234.TOML"]);
    assert_eq!(output_names(&reload(dir.path())[0]), ["output", "output-2"]);
    store.delete("Blog").unwrap();
    assert!(file_names(dir.path()).is_empty());
}

#[test]
fn ac_prof_002_2_the_100th_copy_of_a_long_name_still_fits() {
    let dir = temp();
    let (mut store, _) = Store::open(dir.path());
    let long = "a".repeat(100);
    store.create(&long).unwrap();
    for _ in 0..100 {
        let copy = store.duplicate(&long).unwrap();
        assert!(copy.name.chars().count() <= 100, "{}", copy.name);
    }
    assert_eq!(store.list().len(), 101);
}
