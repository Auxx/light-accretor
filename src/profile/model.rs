//! The profile model: a name and an ordered list of outputs, each a name and
//! the settings the user has set (REQ-PROF-001, REQ-PROF-002, REQ-PROF-003).

use crate::settings::{self, Format, Output};
use crate::{Error, Result};

/// The first of `<base><copy>`, `<base><copy><sep>2`… for which `taken` is
/// false. My call: when a name would pass `max` characters (REQ-PROF-002),
/// the base is shortened by just enough for its own suffix to fit.
pub(crate) fn copy_name(
    base: &str,
    copy: &str,
    sep: char,
    max: usize,
    taken: impl Fn(&str) -> bool,
) -> String {
    let mut n = 1;
    loop {
        let suffix = if n == 1 {
            copy.to_string()
        } else {
            format!("{copy}{sep}{n}")
        };
        let room = max.saturating_sub(suffix.chars().count());
        let name: String = base.chars().take(room).chain(suffix.chars()).collect();
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

/// One output of a profile: its name and the settings that are set. A key
/// that isn't in `pairs` is unset and keeps following its default
/// (REQ-PROF-001).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileOutput {
    pub name: String,
    /// The set keys, one pair per key, never `name`.
    pub pairs: Vec<(String, String)>,
}

impl ProfileOutput {
    /// A new output: the format set to JPEG, the most common, so that it
    /// can run, and every other setting unset (REQ-PROF-003, owner decision
    /// 2026-12-17).
    fn new(name: &str) -> ProfileOutput {
        ProfileOutput {
            name: name.to_string(),
            pairs: vec![("format".to_string(), Format::Jpeg.key().to_string())],
        }
    }
}

/// A named list of outputs; the order is the order a run writes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub outputs: Vec<ProfileOutput>,
}

impl Profile {
    /// REQ-PROF-002: a profile's name is 1–100 characters after removing
    /// spaces at both ends. Returns the trimmed name; `Err` names the rule.
    /// (That no two profiles differ only in letter case is the store's.)
    pub fn check_name(name: &str) -> Result<String> {
        let name = name.trim();
        if !(1..=100).contains(&name.chars().count()) {
            return Err(Error::Name(format!(
                "{name:?}: a profile name must be 1–100 characters"
            )));
        }
        Ok(name.to_string())
    }

    /// A profile with one output, `output`, with the format set to JPEG and
    /// every other setting at its default (REQ-PROF-003).
    pub fn new(name: &str) -> Result<Profile> {
        Ok(Profile {
            name: Profile::check_name(name)?,
            outputs: vec![ProfileOutput::new("output")],
        })
    }

    /// Whether an output has this name, ignoring letter case (REQ-PROF-002),
    /// skipping the output at `except`.
    fn taken(&self, name: &str, except: Option<usize>) -> bool {
        self.outputs
            .iter()
            .enumerate()
            .any(|(j, o)| Some(j) != except && o.name.to_lowercase() == name.to_lowercase())
    }

    /// The first of `base`, `base-2`, `base-3`… that no output has.
    fn free_name(&self, base: &str) -> String {
        let mut name = base.to_string();
        let mut n = 2;
        while self.taken(&name, None) {
            name = format!("{base}-{n}");
            n += 1;
        }
        name
    }

    /// Adds an output at the end, named `output`, `output-2`…, with the
    /// format set to JPEG (REQ-PROF-003), and returns its index.
    pub fn add_output(&mut self) -> usize {
        let name = self.free_name("output");
        self.outputs.push(ProfileOutput::new(&name));
        self.outputs.len() - 1
    }

    /// Puts a copy of output `i` right after it, named `<name>-copy`,
    /// `<name>-copy-2`… (REQ-PROF-003), and returns its index. Panics when
    /// `i` is out of range, like `Vec`'s indexing.
    pub fn duplicate_output(&mut self, i: usize) -> usize {
        let mut copy = self.outputs[i].clone();
        copy.name = copy_name(&copy.name, "-copy", '-', 50, |name| self.taken(name, None));
        self.outputs.insert(i + 1, copy);
        i + 1
    }

    /// Moves output `from` to position `to` (REQ-PROF-003). Panics when
    /// either is out of range.
    pub fn move_output(&mut self, from: usize, to: usize) {
        let output = self.outputs.remove(from);
        self.outputs.insert(to, output);
    }

    /// Removes output `i`; the last output can't be removed (REQ-PROF-003).
    /// Panics when `i` is out of range.
    pub fn remove_output(&mut self, i: usize) -> Result<()> {
        if self.outputs.len() == 1 {
            return Err(Error::Profile(
                "a profile needs at least one output".to_string(),
            ));
        }
        self.outputs.remove(i);
        Ok(())
    }

    /// Renames output `i` (REQ-PROF-002): the name is trimmed, follows the
    /// output name rules and is unique in the profile, ignoring letter case.
    /// On an error the profile is as it was. Panics when `i` is out of range.
    pub fn rename_output(&mut self, i: usize, name: &str) -> Result<()> {
        assert!(i < self.outputs.len(), "no output {i}");
        let name = name.trim();
        settings::check_output_name(name)?;
        if let Some(other) = self
            .outputs
            .iter()
            .enumerate()
            .find(|(j, o)| *j != i && o.name.to_lowercase() == name.to_lowercase())
            .map(|(_, o)| o.name.clone())
        {
            return Err(Error::Name(format!(
                "{name:?}: an output named {other:?} exists"
            )));
        }
        self.outputs[i].name = name.to_string();
        Ok(())
    }

    /// Sets a setting of output `i`, replacing its value in place or adding
    /// the key. It never validates: an invalid value is stored and reported
    /// by `problems` (REQ-PROF-003). The key `name` does nothing; use
    /// `rename_output`. Setting a known format drops the settings the new
    /// format doesn't allow. Panics when `i` is out of range.
    pub fn set(&mut self, i: usize, key: &str, value: &str) {
        if key == "name" {
            return;
        }
        let output = &mut self.outputs[i];
        match output.pairs.iter_mut().find(|(k, _)| k == key) {
            Some(pair) => pair.1 = value.to_string(),
            None => output.pairs.push((key.to_string(), value.to_string())),
        }
        if key == "format" {
            Profile::keep_what_the_format_allows(output);
        }
    }

    /// Makes a setting of output `i` unset again, so that it follows its
    /// default. The key `name` does nothing. Panics when `i` is out of range.
    pub fn unset(&mut self, i: usize, key: &str) {
        if key != "name" {
            self.outputs[i].pairs.retain(|(k, _)| k != key);
        }
    }

    /// REQ-PROF-003: changing the format keeps every setting the new format
    /// also has, when its value is valid for it. The others go back to being
    /// unset, so they have the new format's default.
    fn keep_what_the_format_allows(output: &mut ProfileOutput) {
        let Some((_, value)) = output.pairs.iter().find(|(k, _)| k == "format") else {
            return;
        };
        // The format's parser is private to the settings; an output with
        // only a format resolves to it when the format is known.
        let Ok(format) = Output::from_pairs("output", &[("format".to_string(), value.clone())])
            .map(|o| o.format)
        else {
            return; // Not a known format: stored, and `problems` reports it.
        };
        let format_pair = ("format".to_string(), value.clone());
        let name = output.name.clone();
        output.pairs.retain(|pair| {
            let key = pair.0.as_str();
            // A setting the format doesn't have at all (REQ-FMT-008), which
            // `Output::problems` ignores.
            let has = match key {
                "quality" => format.has_quality(),
                "lossless" => format.has_lossless(),
                "effort" => format.effort_range().is_some(),
                _ => true,
            };
            if key == "format" {
                return true;
            }
            has && !Output::problems(&name, &[format_pair.clone(), pair.clone()])
                .iter()
                .any(|e| matches!(e, Error::Setting { key: k, .. } if k == key))
        });
    }

    /// Every problem of the profile, each naming the output and the setting;
    /// empty means the profile can run (REQ-PROF-003). A name that equals an
    /// earlier output's, ignoring letter case, is one too (a file edited by
    /// hand can have it; REQ-PROF-002).
    pub fn problems(&self) -> Vec<Error> {
        let mut problems = Vec::new();
        for (i, o) in self.outputs.iter().enumerate() {
            problems.extend(Output::problems(&o.name, &o.pairs));
            if self.outputs[..i]
                .iter()
                .any(|e| e.name.to_lowercase() == o.name.to_lowercase())
            {
                problems.push(Error::setting(
                    &o.name,
                    "name",
                    "another output has this name, ignoring letter case",
                ));
            }
        }
        problems
    }

    /// The outputs resolved for a run, or the first problem.
    pub fn outputs(&self) -> Result<Vec<Output>> {
        if let Some(e) = self.problems().into_iter().next() {
            return Err(e);
        }
        self.outputs
            .iter()
            .map(|o| Output::from_pairs(&o.name, &o.pairs))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::HdrHandling;

    fn names(p: &Profile) -> Vec<&str> {
        p.outputs.iter().map(|o| o.name.as_str()).collect()
    }

    fn get<'a>(p: &'a Profile, i: usize, key: &str) -> Option<&'a str> {
        p.outputs[i]
            .pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn profile_name_rules() {
        assert_eq!(Profile::new("  Blog  ").unwrap().name, "Blog");
        assert!(matches!(Profile::new("  "), Err(Error::Name(_))));
        assert!(matches!(Profile::new(""), Err(Error::Name(_))));
        assert!(matches!(
            Profile::new(&"a".repeat(101)),
            Err(Error::Name(_))
        ));
        assert!(Profile::new(&"a".repeat(100)).is_ok());
        assert_eq!(Profile::check_name(" x ").unwrap(), "x");
    }

    #[test]
    fn ac_prof_001_2_unset_quality_follows_the_format() {
        let mut p = Profile::new("Blog").unwrap();
        p.set(0, "format", "avif");
        assert_eq!(p.outputs().unwrap()[0].quality(), 60);
        p.set(0, "format", "jpeg");
        assert_eq!(p.outputs().unwrap()[0].quality(), 90);
    }

    #[test]
    fn ac_prof_003_1_new_profile_and_new_outputs() {
        let mut p = Profile::new("Blog").unwrap();
        assert_eq!(names(&p), ["output"]);
        let jpeg = vec![("format".to_string(), "jpeg".to_string())];
        assert_eq!(p.outputs[0].pairs, jpeg);
        assert!(p.problems().is_empty());
        assert_eq!(p.add_output(), 1);
        assert_eq!(p.add_output(), 2);
        assert_eq!(names(&p), ["output", "output-2", "output-3"]);
        assert!(p.outputs.iter().all(|o| o.pairs == jpeg));
        assert!(p.outputs().is_ok());
    }

    #[test]
    fn ac_prof_003_2_a_clone_has_equal_outputs_and_is_independent() {
        let mut blog = Profile::new("Blog").unwrap();
        blog.set(0, "format", "png");
        let mut copy = blog.clone();
        assert_eq!(copy.outputs, blog.outputs);
        copy.set(0, "format", "jpeg");
        assert_eq!(get(&blog, 0, "format"), Some("png"));
        assert_ne!(copy.outputs, blog.outputs);
    }

    #[test]
    fn ac_prof_002_3_the_100th_copy_of_a_long_output_name_still_fits() {
        let mut p = Profile::new("Blog").unwrap();
        p.rename_output(0, &"a".repeat(50)).unwrap();
        for _ in 0..100 {
            let i = p.duplicate_output(0);
            let name = &p.outputs[i].name;
            assert!(name.chars().count() <= 50, "{name}");
        }
        assert_eq!(p.outputs.len(), 101);
        assert!(p.problems().is_empty(), "{:?}", p.problems());
    }

    #[test]
    fn ac_prof_003_3_duplicate_and_move_outputs() {
        let mut p = Profile::new("Blog").unwrap();
        p.rename_output(0, "thumb").unwrap();
        p.set(0, "format", "png");
        p.add_output();
        assert_eq!(p.duplicate_output(0), 1);
        assert_eq!(names(&p), ["thumb", "thumb-copy", "output"]);
        assert_eq!(p.outputs[1].pairs, p.outputs[0].pairs);
        assert_eq!(p.duplicate_output(0), 1);
        assert_eq!(names(&p)[1], "thumb-copy-2");

        let mut q = Profile::new("Q").unwrap();
        q.rename_output(0, "1").unwrap();
        q.add_output();
        q.rename_output(1, "2").unwrap();
        q.add_output();
        q.rename_output(2, "3").unwrap();
        q.move_output(2, 0);
        assert_eq!(names(&q), ["3", "1", "2"]);
    }

    #[test]
    fn ac_prof_003_4_the_last_output_stays() {
        let mut p = Profile::new("Blog").unwrap();
        assert!(matches!(p.remove_output(0), Err(Error::Profile(_))));
        assert_eq!(names(&p), ["output"]);
        p.add_output();
        p.remove_output(0).unwrap();
        assert_eq!(names(&p), ["output-2"]);
    }

    #[test]
    fn ac_prof_003_5_changing_the_format_drops_what_it_doesnt_allow() {
        let mut p = Profile::new("Blog").unwrap();
        p.set(0, "format", "png");
        p.set(0, "bit-depth", "16");
        p.set(0, "hdr", "pq");
        assert!(p.problems().is_empty());

        let mut jpeg = p.clone();
        jpeg.set(0, "format", "jpeg");
        assert_eq!(get(&jpeg, 0, "bit-depth"), None);
        assert_eq!(get(&jpeg, 0, "hdr"), None);
        assert_eq!(get(&jpeg, 0, "format"), Some("jpeg"));
        let o = &jpeg.outputs().unwrap()[0];
        assert_eq!(o.hdr_handling(), HdrHandling::GainMap);

        let mut avif = p.clone();
        avif.set(0, "format", "avif");
        assert_eq!(get(&avif, 0, "hdr"), Some("pq"));
        assert_eq!(get(&avif, 0, "bit-depth"), None);
        assert!(avif.problems().is_empty());

        // A setting the new format doesn't have at all goes too.
        let mut q = Profile::new("Q").unwrap();
        q.set(0, "format", "jpeg");
        q.set(0, "quality", "80");
        q.set(0, "format", "png");
        assert_eq!(get(&q, 0, "quality"), None);
        q.set(0, "format", "avif");
        q.set(0, "effort", "9");
        q.set(0, "format", "webp");
        assert_eq!(get(&q, 0, "effort"), None);
        // A value both formats allow stays.
        q.set(0, "format", "jpeg");
        q.set(0, "quality", "80");
        q.set(0, "format", "avif");
        assert_eq!(get(&q, 0, "quality"), Some("80"));
    }

    #[test]
    fn ac_prof_003_6_an_incomplete_output_is_stored_and_reported() {
        let mut p = Profile::new("Blog").unwrap();
        p.set(0, "format", "jpeg");
        p.set(0, "fit", "fill");
        p.set(0, "width", "500");
        let problems = p.problems();
        assert_eq!(problems.len(), 1);
        assert!(matches!(
            &problems[0],
            Error::Setting { output, key, .. } if output == "output" && key == "height"
        ));
        assert!(p.outputs().is_err());
        p.set(0, "height", "300");
        assert!(p.problems().is_empty());
        assert_eq!(p.outputs().unwrap().len(), 1);
    }

    #[test]
    fn ac_prof_002_3_output_names_unique_in_profile() {
        let mut p = Profile::new("Blog").unwrap();
        p.rename_output(0, "thumb").unwrap();
        p.add_output();
        let before = p.clone();
        assert!(matches!(p.rename_output(1, "Thumb"), Err(Error::Name(_))));
        assert_eq!(p, before);
        assert!(matches!(p.rename_output(1, ""), Err(Error::Name(_))));
        assert_eq!(p, before);
        p.rename_output(0, "Thumb").unwrap();
        assert_eq!(names(&p)[0], "Thumb");
        p.rename_output(1, "  big ").unwrap();
        assert_eq!(names(&p)[1], "big");
    }
}
