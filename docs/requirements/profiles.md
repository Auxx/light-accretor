# Profiles

> Status: **Approved** (owner, 2026-12-17)

This file covers **profiles**: named, saved sets of **outputs** (vision goal
3), what an output holds, how profiles and outputs are created and changed,
and how they are stored. It is MVP area 5,
[Profiles](../product/mvp.md#5-profiles-req-prof). Running a profile on a
batch, and the naming and folder settings of an output, are
[REQ-BATCH](batches.md). The controls that show and edit profiles are
REQ-UI (MVP step 5); this file says what those controls do to a profile,
and step 4 drives it from the CLI ([REQ-CLI-006](cli.md#req-cli-006-profile)).

Points marked _(My call.)_ come from the MVP with that mark or were decided
while writing this file. No criterion here needs an HDR display.

## REQ-PROF-001: A profile and its outputs

A **profile** has a **name** and an ordered list of **outputs**. There are
no special kinds of profile (vision goal 3).

An **output** has a **name** and these settings, each with the defaults,
ranges and errors of its own requirement:

| Settings | Requirement |
| --- | --- |
| Format, colour primaries, sRGB profile, background, quality, lossless, bit depth, effort | REQ-FMT-005 to 008 |
| Fit, width, height, long edge, percentage, anchor | REQ-SIZE-001, 003 |
| HDR handling, knee | REQ-HDR-001, 003 |
| Metadata, DPI | REQ-META-001, 006 |
| File name pattern, folder | REQ-BATCH-002, 003 |

A setting the user hasn't set has its **default**, and keeps following the
default: an output whose quality was never set has quality 60 as AVIF and
90 as JPEG (REQ-FMT-008). _(My call.)_

The order of the outputs is the order in which a run writes them
(REQ-BATCH-005) and the order the UI lists them in.

**Acceptance criteria**

- **AC-PROF-001.1** A profile with one output in which only the format is
  set to AVIF writes the same result for S7 as `convert` with
  `--set format=avif` (REQ-CLI-003).
- **AC-PROF-001.2** An output with the format set to AVIF and the quality
  unset, changed to JPEG, encodes with quality 90.

## REQ-PROF-002: Names

**Profile names.** A profile's name is 1–100 characters after removing
spaces at both ends, which the core does. Two profiles can't have names that
differ only in letter case. _(My call.)_

**Output names.** An output's name is 1–50 characters after the same
trimming, unique within its profile, ignoring letter case. Since it can be
part of a result's file name (`{output}`, REQ-BATCH-002), it may not contain
the characters `< > : " / \ | ? *` or control characters, may not end with
a dot, and may not be a name Windows reserves (`CON`, `PRN`, `AUX`, `NUL`,
`COM1`–`COM9`, `LPT1`–`LPT9`, with or without an extension). These rules
apply on Linux too, so that a profile works the same on both platforms
(vision goal 6). _(My call.)_

A name that breaks a rule is an error that names the rule, and the profile
is left as it was. The CLI's `name` key (REQ-CLI-002) follows the output
name rules.

**Acceptance criteria**

- **AC-PROF-002.1** Creating a profile named `  Blog  ` stores the name
  `Blog`; creating another named `blog` is an error saying that a profile
  with that name exists.
- **AC-PROF-002.2** An empty profile name and one of 101 characters are
  each an error.
- **AC-PROF-002.3** Output names `a/b`, `thumb.`, `NUL`, `nul.txt`, an empty
  name and one of 51 characters are each an error that names the rule, on
  both runners; `Thumb` next to an output named `thumb` is an error.

## REQ-PROF-003: Changing profiles

The user can **create**, **rename**, **duplicate** and **delete** a profile,
and, within a profile, **add**, **edit**, **duplicate**, **move** and
**remove** an output. (Owner decision for duplicate, 2026-12-15; _my call_
for moving.)

- A new profile has one output, named `output`, with the format set to
  JPEG, the most common, and every other setting at its default. _(My call:
  a profile with no outputs can't run, so the user starts from something
  that can. Owner decision for JPEG, 2026-12-17.)_
- A new output is added at the end, named `output`, or `output-2`,
  `output-3` and so on when that name is taken, with the format set to JPEG
  and every other setting at its default.
- **Duplicating** a profile makes a new one with a copy of every output, named
  `<name> copy`, or `<name> copy 2`, `<name> copy 3` and so on. Duplicating
  an output puts the copy right after it, named `<name>-copy`,
  `<name>-copy-2` and so on (a name with no spaces, since it may be part
  of a file name). _(My call.)_
- **Moving** an output puts it at a given position in the list.
- A profile's last output can't be removed. _(My call.)_
- **Changing an output's format** keeps every setting the new format also
  has, when its value is valid for that format. A setting the new format
  doesn't have, or whose value it doesn't allow (HDR handling `pq` on a
  JPEG, a bit depth of 10 on a PNG, an effort of 9 on a WebP), goes back to
  being unset, so it has the new format's default. _(My call.)_
- Deleting a profile removes it from storage; the UI asks first (REQ-UI).

An output can be stored while it is **incomplete or invalid**: a fill with
no height yet, for example, since the UI changes one setting at a time. The
core reports each problem with the output and the setting it concerns, with
the same errors as REQ-CLI-002, and the profile can't run until they are
fixed (REQ-BATCH-004). _(My call.)_

**Acceptance criteria**

- **AC-PROF-003.1** A new profile has one output named `output` whose
  only set setting is the format, JPEG, and which can run; adding two
  outputs gives `output-2` and `output-3`, in that order, set the same way.
- **AC-PROF-003.2** Duplicating `Blog` twice gives `Blog copy` and
  `Blog copy 2`, each with outputs equal to `Blog`'s; changing an output of
  the copy doesn't change `Blog`.
- **AC-PROF-003.3** Duplicating the output `thumb` puts `thumb-copy` right
  after it; moving the last of three outputs to the first position gives
  the order 3, 1, 2.
- **AC-PROF-003.4** Removing the only output of a profile is an error, and
  the output stays.
- **AC-PROF-003.5** An output with format PNG, bit depth 16, HDR handling
  `pq` and quality unset, changed to JPEG, has bit depth and HDR handling
  unset (so 8 and gain map JPEG); changed to AVIF instead, it keeps `pq`
  and has bit depth unset.
- **AC-PROF-003.6** An output with fit `fill`, width 500 and no height is
  stored, and the core reports it as invalid naming the output and
  `height`; setting the height makes it valid.

## REQ-PROF-004: Saving and storage

Every change is **saved as it is made**; there is no separate "save" step.
_(My call, from the MVP.)_ Each profile is one file, written to a temporary
file and renamed (as results are, REQ-BATCH-006), so a crash never leaves a
half-written profile.

**Where.** Profiles are stored in the app's per-user configuration folder,
in a `profiles` folder:

| Platform | Folder |
| --- | --- |
| Windows (NSIS) | `%APPDATA%\Light Accretor\profiles` |
| Windows (MSIX) | the same path, which Windows redirects into the package's own storage |
| Linux (AppImage) | `$XDG_CONFIG_HOME/light-accretor/profiles`, `~/.config/light-accretor/profiles` when it isn't set |
| Linux (Flatpak) | the same path inside the sandbox, `~/.var/app/org.hexmode.LightAccretor/config/light-accretor/profiles` |

The folder is created when the first profile is saved. Because of the
MSIX's and the Flatpak's own storage, profiles aren't shared between the
two packages of one platform. _(My call.)_

**Format.** A profile file is TOML, readable and editable by hand, with the
same keys as the CLI's settings file (REQ-CLI-002) plus a version and the
profile's name. Only the settings the user set are written; an unset
setting is left out:

```toml
version = 1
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
```

The file's name is a random identifier given when the profile is created
(`3f2a9c1e.toml`); renaming the profile doesn't rename the file.
_(My call.)_

**Reading.** All profiles are read at start, and listed by name, ignoring
letter case. A file that can't be read (not TOML, an unknown key, two
profiles with the same name, a `version` newer than the app knows) is
**reported** with its path and the reason, left out of the list, and never
overwritten or deleted, so that nothing is lost when the user fixes it or
returns to a newer version. Values that are only invalid (a quality of 0)
are read as an invalid output (REQ-PROF-003), not as an unreadable file.
_(My call.)_

**Upgrades.** A newer version of the app reads every profile file an older
version wrote. When the format changes, `version` goes up and the newer
version converts the file when it next saves it. There is no support for
going back to an older version. _(My call.)_

The core takes the configuration folder as a parameter, so tests and the
CLI's `--profiles` option (REQ-CLI-006) use their own.

**Acceptance criteria**

- **AC-PROF-004.1** After each change of AC-PROF-003.1 to 003.3, a new
  store reading the same folder gives the same profiles and outputs, in the
  same order.
- **AC-PROF-004.2** The file written for the example above, with only those
  settings set, contains exactly the keys shown.
- **AC-PROF-004.3** A folder holding the example, a file that isn't TOML, a
  file with the key `qualty`, and a file with `version = 2` lists only
  `Blog` and reports the other three with their paths and reasons; the three
  files are unchanged afterwards.
- **AC-PROF-004.4** A profile file with `quality = 0` is listed, and its
  output is reported as invalid naming `quality`.
- **AC-PROF-004.5** Renaming `Blog` to `Web` keeps the file's name.
- **AC-PROF-004.6** On Windows the default folder is
  `%APPDATA%\Light Accretor\profiles`; on Linux, with `XDG_CONFIG_HOME`
  set to a temporary folder, it is that folder's `light-accretor/profiles`.

## REQ-PROF-005: First start

On first start there are no profiles. The main window leads the user to
create one (REQ-UI). There are no built-in example profiles (MVP, out of
scope). _(My call, from the MVP.)_

**Acceptance criteria**

- **AC-PROF-005.1** A store on a folder that doesn't exist lists no profiles
  and reports nothing, and doesn't create the folder.

## Open questions

- **Two instances of the app** editing the same profile: the last save
  wins. Not blocking; a lock or a reload when the file changes can come
  later.
- **Undo** for deleting a profile: none in the MVP, the UI asks first.
  Moving the file to a `deleted` folder instead would be cheap. Not
  blocking.
